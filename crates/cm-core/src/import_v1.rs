//! Import groups and projects from the original CLI-Manager database (M1).

use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use rusqlite::{Connection, OpenFlags, TransactionBehavior};

use crate::{
    CoreError, Result,
    db::{
        Database, Snapshot, group_from_row, insert_groups_in_order, insert_project,
        project_from_row, read_groups, read_projects, validate_snapshot,
    },
    model::{Group, timestamp},
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ImportReport {
    pub imported_groups: usize,
    pub imported_projects: usize,
    pub skipped_existing: usize,
    pub skipped_ssh_projects: usize,
}

pub fn detect_legacy_databases() -> Vec<PathBuf> {
    let home = dirs::home_dir();
    let roaming = std::env::var_os("APPDATA").map(PathBuf::from);
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    paths_for_locations(home.as_deref(), roaming.as_deref(), local.as_deref())
        .into_iter()
        .filter(|path| path.is_file())
        .collect()
}

pub fn import_v1(database: &mut Database, source_path: impl AsRef<Path>) -> Result<ImportReport> {
    let source_path = source_path.as_ref();
    let canonical_source = fs::canonicalize(source_path)?;
    if let Some(target_path) = database.connection.path() {
        if fs::canonicalize(target_path).is_ok_and(|path| path == canonical_source) {
            return Err(CoreError::InvalidInput(
                "legacy source must differ from the target database".into(),
            ));
        }
    }
    let source = open_legacy(&canonical_source)?;
    let source_snapshot = source.unchecked_transaction()?;
    let group_columns = table_columns(&source_snapshot, "groups")?;
    let project_columns = table_columns(&source_snapshot, "projects")?;
    require_columns(&project_columns, "projects")?;
    if !group_columns.is_empty() {
        require_columns(&group_columns, "groups")?;
    }

    let target = database
        .connection
        .transaction_with_behavior(TransactionBehavior::Immediate)?;
    let existing_groups = read_groups(&target)?;
    let existing_projects = read_projects(&target)?;
    let existing_group_ids: HashSet<&str> = existing_groups
        .iter()
        .map(|group| group.id.as_str())
        .collect();
    let existing_project_ids: HashSet<&str> = existing_projects
        .iter()
        .map(|project| project.id.as_str())
        .collect();
    let mut report = ImportReport::default();
    let mut groups = Vec::new();
    if !group_columns.is_empty() {
        let expressions = [
            text_column(&group_columns, "id", "''"),
            text_column(&group_columns, "name", "''"),
            nullable_column(&group_columns, "parent_id"),
            integer_column(&group_columns, "sort_order"),
            text_column(&group_columns, "icon", "''"),
            text_column(&group_columns, "color", "''"),
            text_column(&group_columns, "bound_path", "''"),
            integer_column(&group_columns, "collapsed"),
            text_column(&group_columns, "created_at", "''"),
        ];
        let mut statement = source_snapshot.prepare(&format!(
            "SELECT {} FROM groups ORDER BY id",
            expressions.join(",")
        ))?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            if existing_group_ids.contains(id.as_str()) {
                report.skipped_existing += 1;
                continue;
            }
            groups.push(group_from_row(row)?);
        }
    }

    let available_group_ids: HashSet<String> = existing_groups
        .iter()
        .chain(groups.iter())
        .map(|group| group.id.clone())
        .collect();
    for group in &mut groups {
        if group
            .parent_id
            .as_ref()
            .is_some_and(|id| !available_group_ids.contains(id))
        {
            group.parent_id = None;
        }
    }
    let mut known_group_ids: HashSet<String> = existing_groups
        .iter()
        .chain(groups.iter())
        .map(|group| group.id.clone())
        .collect();
    let mut root_groups_by_name: HashMap<String, String> = existing_groups
        .iter()
        .chain(groups.iter())
        .filter(|group| group.parent_id.is_none())
        .map(|group| (group.name.trim().to_owned(), group.id.clone()))
        .collect();
    let expressions = [
        text_column(&project_columns, "id", "''"),
        text_column(&project_columns, "name", "''"),
        text_column(&project_columns, "path", "''"),
        text_column(&project_columns, "path_mode", "'custom'"),
        nullable_column(&project_columns, "group_id"),
        integer_column(&project_columns, "sort_order"),
        text_column(&project_columns, "cli_tool", "''"),
        text_column(&project_columns, "cli_args", "''"),
        text_column(&project_columns, "startup_cmd", "''"),
        text_column(&project_columns, "shell", "''"),
        text_column(&project_columns, "env_vars", "'{}'"),
        text_column(&project_columns, "icon", "''"),
        text_column(&project_columns, "color", "''"),
        integer_column(&project_columns, "pinned"),
        text_column(&project_columns, "created_at", "''"),
        text_column(&project_columns, "updated_at", "''"),
        integer_column(&project_columns, "use_herdr"),
        text_column(&project_columns, "linked_dirs", "'[]'"),
        integer_column(&project_columns, "mount_linked_dirs"),
        text_column(&project_columns, "environment_type", "'local'"),
        text_column(&project_columns, "group_name", "''"),
    ];
    let mut projects = Vec::new();
    {
        let mut statement = source_snapshot.prepare(&format!(
            "SELECT {} FROM projects ORDER BY id",
            expressions.join(",")
        ))?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let environment: String = row.get(19)?;
            if environment.trim().eq_ignore_ascii_case("ssh") {
                report.skipped_ssh_projects += 1;
                continue;
            }
            let id: String = row.get(0)?;
            if existing_project_ids.contains(id.as_str()) {
                report.skipped_existing += 1;
                continue;
            }
            let mut project = project_from_row(row)?;
            if project
                .group_id
                .as_ref()
                .is_none_or(|id| !known_group_ids.contains(id))
            {
                let group_name: String = row.get::<_, String>(20)?.trim().to_owned();
                project.group_id = if group_name.trim().is_empty() {
                    None
                } else if let Some(id) = root_groups_by_name.get(&group_name) {
                    Some(id.clone())
                } else {
                    let id = legacy_group_id(&group_name);
                    if known_group_ids.contains(&id) {
                        return Err(CoreError::InvalidInput(
                            "derived legacy group id conflicts with an existing group".into(),
                        ));
                    }
                    let group = Group {
                        id: id.clone(),
                        name: group_name.clone(),
                        created_at: timestamp(),
                        ..Group::default()
                    };
                    known_group_ids.insert(id.clone());
                    root_groups_by_name.insert(group_name, id.clone());
                    groups.push(group);
                    Some(id)
                };
            }
            projects.push(project);
        }
    }
    for group in &mut groups {
        if group.parent_id.as_ref().is_some_and(|id| !known_group_ids.contains(id)) {
            group.parent_id = None;
        }
    }
    let snapshot = Snapshot {
        version: 1,
        groups: existing_groups
            .iter()
            .chain(groups.iter())
            .cloned()
            .collect(),
        projects: existing_projects
            .iter()
            .chain(projects.iter())
            .cloned()
            .collect(),
    };
    validate_snapshot(&snapshot)?;
    insert_groups_in_order(&target, &groups)?;
    for project in &projects {
        insert_project(&target, project)?;
    }
    report.imported_groups = groups.len();
    report.imported_projects = projects.len();
    source_snapshot.commit()?;
    target.commit()?;
    Ok(report)
}

impl Database {
    pub fn import_v1(&mut self, source_path: impl AsRef<Path>) -> Result<ImportReport> {
        import_v1(self, source_path)
    }
}

fn open_legacy(path: &Path) -> Result<Connection> {
    let connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    connection.busy_timeout(Duration::from_secs(5))?;
    connection.pragma_update(None, "query_only", "ON")?;
    Ok(connection)
}

fn paths_for_locations(
    home: Option<&Path>,
    roaming: Option<&Path>,
    local: Option<&Path>,
) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    // Respect CLI-Manager's customDataDir configured in data-root.json first.
    for directory in [local, roaming].into_iter().flatten() {
        let root_cfg = directory.join("com.cli-manager.app/data-root.json");
        if let Ok(raw) = fs::read_to_string(&root_cfg) {
            if let Ok(json) = serde_json::from_str::<serde_json::Value>(&raw) {
                if let Some(custom) = json
                    .get("customDataDir")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    let candidate = PathBuf::from(custom).join("cli-manager.db");
                    if !paths.contains(&candidate) {
                        paths.push(candidate);
                    }
                }
            }
        }
    }
    if let Some(directory) = home {
        let path = directory.join(".cli-manager/cli-manager.db");
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    for directory in [roaming, local].into_iter().flatten() {
        let path = directory.join("com.cli-manager.app/cli-manager.db");
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    paths
}

fn table_columns(connection: &Connection, table: &str) -> Result<HashSet<String>> {
    let mut statement = connection.prepare(&format!("PRAGMA table_info(\"{table}\")"))?;
    Ok(statement
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .map(|column| column.to_lowercase())
        .collect())
}

fn require_columns(columns: &HashSet<String>, table: &str) -> Result<()> {
    if !columns.contains("id") || !columns.contains("name") {
        return Err(CoreError::InvalidInput(format!(
            "legacy {table} table must contain id and name columns"
        )));
    }
    Ok(())
}

fn text_column(columns: &HashSet<String>, name: &str, default: &str) -> String {
    if columns.contains(name) {
        format!("COALESCE(CAST(\"{name}\" AS TEXT),{default})")
    } else {
        default.into()
    }
}

fn nullable_column(columns: &HashSet<String>, name: &str) -> String {
    if columns.contains(name) {
        format!("NULLIF(CAST(\"{name}\" AS TEXT),'')")
    } else {
        "NULL".into()
    }
}

fn integer_column(columns: &HashSet<String>, name: &str) -> String {
    if columns.contains(name) {
        format!("COALESCE(CAST(\"{name}\" AS INTEGER),0)")
    } else {
        "0".into()
    }
}

fn legacy_group_id(name: &str) -> String {
    let encoded: String = name
        .as_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("legacy-group-{encoded}")
}

#[cfg(test)]
mod tests {
    use super::{open_legacy, paths_for_locations};
    use rusqlite::Connection;

    #[test]
    fn legacy_connections_are_read_only_and_cannot_execute_writes() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("source.db");
        Connection::open(&path)
            .unwrap()
            .execute_batch("CREATE TABLE projects(id TEXT)")
            .unwrap();
        let source = open_legacy(&path).unwrap();
        assert!(source.is_readonly("main").unwrap());
        assert!(
            source
                .execute("INSERT INTO projects VALUES ('changed')", [])
                .is_err()
        );
    }

    #[test]
    fn legacy_discovery_covers_home_roaming_and_local_locations() {
        let directory = tempfile::tempdir().unwrap();
        let home = directory.path().join("home");
        let roaming = directory.path().join("roaming");
        let local = directory.path().join("local");
        assert_eq!(
            paths_for_locations(Some(&home), Some(&roaming), Some(&local)),
            [
                home.join(".cli-manager/cli-manager.db"),
                roaming.join("com.cli-manager.app/cli-manager.db"),
                local.join("com.cli-manager.app/cli-manager.db")
            ]
        );
        assert_eq!(
            paths_for_locations(None, Some(&roaming), Some(&roaming)).len(),
            1
        );

        let custom_dir = directory.path().join("custom-cli-manager");
        let cfg_dir = local.join("com.cli-manager.app");
        std::fs::create_dir_all(&cfg_dir).unwrap();
        std::fs::write(
            cfg_dir.join("data-root.json"),
            serde_json::json!({ "customDataDir": custom_dir }).to_string(),
        )
        .unwrap();
        let discovered = paths_for_locations(Some(&home), Some(&roaming), Some(&local));
        assert_eq!(discovered[0], custom_dir.join("cli-manager.db"));
    }

    #[test]
    fn runtime_sql_failure_rolls_back_groups_and_previously_inserted_projects() {
        use crate::{db::Database, model::Project};
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("source.db");
        let source = Connection::open(&path).unwrap();
        source.execute_batch("CREATE TABLE groups(id TEXT,name TEXT); CREATE TABLE projects(id TEXT,name TEXT,group_id TEXT); INSERT INTO groups VALUES ('root','Root'); INSERT INTO projects VALUES ('a','First','root'); INSERT INTO projects VALUES ('b','Blocked','root');").unwrap();
        drop(source);
        let mut database = Database::open_in_memory().unwrap();
        database
            .create_project(&Project::new("Saved", "C:/saved"))
            .unwrap();
        database.connection.execute_batch("CREATE TRIGGER reject_import BEFORE INSERT ON projects WHEN NEW.id='b' BEGIN SELECT RAISE(ABORT,'forced import failure'); END").unwrap();
        let before = database.export_json().unwrap();
        assert!(super::import_v1(&mut database, &path).is_err());
        assert_eq!(database.export_json().unwrap(), before);
    }
}
