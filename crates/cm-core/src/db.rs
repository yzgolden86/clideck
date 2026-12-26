//! SQLite schema, CRUD, ordering, and transactions (M1).

use std::{
    collections::{HashMap, HashSet},
    fs,
    path::Path,
    time::Duration,
};

use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

use crate::{
    CoreError, Result,
    model::{Group, PathMode, Project, timestamp},
    settings::AppPaths,
};

const GROUP_COLUMNS: &str =
    "id,name,parent_id,sort_order,icon,color,bound_path,collapsed,created_at";
const PROJECT_COLUMNS: &str = "id,name,path,path_mode,group_id,sort_order,cli_tool,cli_args,startup_cmd,shell,env_vars,icon,color,pinned,created_at,updated_at,use_herdr,linked_dirs,mount_linked_dirs";
const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS groups (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    parent_id TEXT REFERENCES groups(id) ON DELETE CASCADE,
    sort_order INTEGER NOT NULL DEFAULT 0,
    icon TEXT NOT NULL DEFAULT '',
    color TEXT NOT NULL DEFAULT '',
    bound_path TEXT NOT NULL DEFAULT '',
    collapsed INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS projects (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    path TEXT NOT NULL DEFAULT '',
    path_mode TEXT NOT NULL DEFAULT 'custom',
    group_id TEXT REFERENCES groups(id) ON DELETE SET NULL,
    sort_order INTEGER NOT NULL DEFAULT 0,
    cli_tool TEXT NOT NULL DEFAULT '',
    cli_args TEXT NOT NULL DEFAULT '',
    startup_cmd TEXT NOT NULL DEFAULT '',
    shell TEXT NOT NULL DEFAULT '',
    env_vars TEXT NOT NULL DEFAULT '{}',
    icon TEXT NOT NULL DEFAULT '',
    color TEXT NOT NULL DEFAULT '',
    pinned INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    use_herdr INTEGER NOT NULL DEFAULT 0,
    linked_dirs TEXT NOT NULL DEFAULT '[]',
    mount_linked_dirs INTEGER NOT NULL DEFAULT 0
);";

pub struct Database {
    pub(crate) connection: Connection,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Snapshot {
    #[serde(default = "snapshot_version")]
    pub version: u32,
    pub groups: Vec<Group>,
    pub projects: Vec<Project>,
}

fn snapshot_version() -> u32 {
    1
}

impl Database {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        if let Some(directory) = path
            .parent()
            .filter(|directory| !directory.as_os_str().is_empty())
        {
            fs::create_dir_all(directory)?;
        }
        Self::initialize(Connection::open(path)?)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::initialize(Connection::open_in_memory()?)
    }

    pub fn open_data_dir(override_dir: Option<&Path>) -> Result<Self> {
        Self::open(AppPaths::resolve(override_dir)?.database_path())
    }

    fn initialize(mut connection: Connection) -> Result<Self> {
        connection.busy_timeout(Duration::from_secs(5))?;
        connection.pragma_update(None, "foreign_keys", "ON")?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        transaction.execute_batch(SCHEMA)?;
        ensure_project_columns(&transaction)?;
        transaction.commit()?;
        Ok(Self { connection })
    }

    pub fn list_groups(&self) -> Result<Vec<Group>> {
        read_groups(&self.connection)
    }

    pub fn get_group(&self, id: &str) -> Result<Option<Group>> {
        fetch_group(&self.connection, id)
    }

    pub fn create_group(&mut self, group: &Group) -> Result<()> {
        validate_group(group)?;
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        validate_parent(&transaction, &group.id, group.parent_id.as_deref())?;
        insert_group(&transaction, group)?;
        transaction.commit()?;
        Ok(())
    }

    pub fn update_group(&mut self, group: &Group) -> Result<()> {
        validate_group(group)?;
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require_group(&transaction, &group.id)?;
        validate_parent(&transaction, &group.id, group.parent_id.as_deref())?;
        transaction.execute(
            "UPDATE groups SET name=?2,parent_id=?3,sort_order=?4,icon=?5,color=?6,bound_path=?7,collapsed=?8,created_at=?9 WHERE id=?1",
            params![group.id,group.name,group.parent_id,group.sort_order,group.icon,group.color,group.bound_path,group.collapsed,group.created_at],
        )?;
        transaction.commit()?;
        Ok(())
    }

    pub fn set_group_collapsed(&mut self, id: &str, collapsed: bool) -> Result<()> {
        let changed = self.connection.execute(
            "UPDATE groups SET collapsed=?2 WHERE id=?1",
            params![id, collapsed],
        )?;
        require_changed(changed, "group", id)
    }

    pub fn delete_group(&mut self, id: &str) -> Result<()> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let group = require_group(&transaction, id)?;
        transaction.execute(
            "UPDATE projects SET group_id=?2,updated_at=?3 WHERE group_id=?1",
            params![id, group.parent_id, timestamp()],
        )?;
        transaction.execute(
            "UPDATE groups SET parent_id=?2 WHERE parent_id=?1",
            params![id, group.parent_id],
        )?;
        transaction.execute("DELETE FROM groups WHERE id=?1", [id])?;
        transaction.commit()?;
        Ok(())
    }

    pub fn list_projects(&self) -> Result<Vec<Project>> {
        read_projects(&self.connection)
    }

    pub fn get_project(&self, id: &str) -> Result<Option<Project>> {
        fetch_project(&self.connection, id)
    }

    pub fn create_project(&mut self, project: &Project) -> Result<()> {
        validate_project(project)?;
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if let Some(group_id) = project.group_id.as_deref() {
            require_group(&transaction, group_id)?;
        }
        insert_project(&transaction, project)?;
        transaction.commit()?;
        Ok(())
    }

    pub fn update_project(&mut self, project: &Project) -> Result<()> {
        validate_project(project)?;
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require_project(&transaction, &project.id)?;
        if let Some(group_id) = project.group_id.as_deref() {
            require_group(&transaction, group_id)?;
        }
        let linked_dirs_json = serde_json::to_string(&project.linked_dirs)
            .map_err(|e| CoreError::InvalidInput(e.to_string()))?;
        transaction.execute(
            "UPDATE projects SET name=?2,path=?3,path_mode=?4,group_id=?5,sort_order=?6,cli_tool=?7,cli_args=?8,startup_cmd=?9,shell=?10,env_vars=?11,icon=?12,color=?13,pinned=?14,created_at=?15,updated_at=?16,use_herdr=?17,linked_dirs=?18,mount_linked_dirs=?19 WHERE id=?1",
            params![project.id,project.name,project.path,path_mode_name(project.path_mode),project.group_id,project.sort_order,project.cli_tool,project.cli_args,project.startup_cmd,project.shell,project.env_vars,project.icon,project.color,project.pinned,project.created_at,project.updated_at,project.use_herdr,linked_dirs_json,project.mount_linked_dirs],
        )?;
        transaction.commit()?;
        Ok(())
    }

    pub fn delete_project(&mut self, id: &str) -> Result<()> {
        let changed = self
            .connection
            .execute("DELETE FROM projects WHERE id=?1", [id])?;
        require_changed(changed, "project", id)
    }

    pub fn clone_project(&mut self, id: &str) -> Result<Project> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut project = require_project(&transaction, id)?;
        let last_order: Option<i64> = transaction.query_row(
            "SELECT MAX(sort_order) FROM (SELECT sort_order FROM groups WHERE parent_id IS ?1 UNION ALL SELECT sort_order FROM projects WHERE group_id IS ?1)",
            [&project.group_id], |row| row.get(0),
        )?;
        project.sort_order = match last_order {
            Some(order) => order.checked_add(1).ok_or_else(|| {
                CoreError::InvalidInput("sibling sort order exceeds i64 range".into())
            })?,
            None => 0,
        };
        project.id = uuid::Uuid::new_v4().to_string();
        project.name = format!("{} (copy)", project.name);
        project.created_at = timestamp();
        project.updated_at = project.created_at.clone();
        insert_project(&transaction, &project)?;
        transaction.commit()?;
        Ok(project)
    }

    pub fn set_project_pinned(&mut self, id: &str, pinned: bool) -> Result<()> {
        let changed = self.connection.execute(
            "UPDATE projects SET pinned=?2,updated_at=?3 WHERE id=?1",
            params![id, pinned, timestamp()],
        )?;
        require_changed(changed, "project", id)
    }

    pub fn reorder_siblings(
        &mut self,
        parent_id: Option<&str>,
        group_ids: &[String],
        project_ids: &[String],
    ) -> Result<()> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if let Some(parent_id) = parent_id {
            require_group(&transaction, parent_id)?;
        }
        let actual_groups: HashSet<String> = read_groups(&transaction)?
            .into_iter()
            .filter(|group| group.parent_id.as_deref() == parent_id)
            .map(|group| group.id)
            .collect();
        let actual_projects: HashSet<String> = read_projects(&transaction)?
            .into_iter()
            .filter(|project| project.group_id.as_deref() == parent_id)
            .map(|project| project.id)
            .collect();
        if group_ids.len() != actual_groups.len()
            || project_ids.len() != actual_projects.len()
            || group_ids.iter().cloned().collect::<HashSet<_>>() != actual_groups
            || project_ids.iter().cloned().collect::<HashSet<_>>() != actual_projects
        {
            return Err(CoreError::InvalidInput(
                "reorder must contain every sibling exactly once and no records from other parents"
                    .into(),
            ));
        }
        for (order, id) in group_ids.iter().enumerate() {
            transaction.execute(
                "UPDATE groups SET sort_order=?2 WHERE id=?1",
                params![id, order as i64],
            )?;
        }
        for (order, id) in project_ids.iter().enumerate() {
            transaction.execute(
                "UPDATE projects SET sort_order=?2 WHERE id=?1",
                params![id, (group_ids.len() + order) as i64],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    pub fn move_project(
        &mut self,
        id: &str,
        target_group_id: Option<&str>,
        new_sort_order: i64,
    ) -> Result<()> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require_project(&transaction, id)?;
        if let Some(group_id) = target_group_id {
            require_group(&transaction, group_id)?;
        }
        transaction.execute(
            "UPDATE projects SET group_id=?2,sort_order=?3,updated_at=?4 WHERE id=?1",
            params![id, target_group_id, new_sort_order, timestamp()],
        )?;
        transaction.commit()?;
        Ok(())
    }

    pub fn move_group(&mut self, id: &str, target_parent_id: Option<&str>) -> Result<()> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require_group(&transaction, id)?;
        validate_parent(&transaction, id, target_parent_id)?;
        transaction.execute(
            "UPDATE groups SET parent_id=?2 WHERE id=?1",
            params![id, target_parent_id],
        )?;
        transaction.commit()?;
        Ok(())
    }
    pub fn export_json(&self) -> Result<String> {
        let transaction = self.connection.unchecked_transaction()?;
        let snapshot = Snapshot {
            version: 1,
            groups: read_groups(&transaction)?,
            projects: read_projects(&transaction)?,
        };
        let json = serde_json::to_string_pretty(&snapshot)?;
        transaction.commit()?;
        Ok(json)
    }

    pub fn export_json_to_file(&self, path: &Path) -> Result<()> {
        let json = self.export_json()?;
        crate::atomic_file::write_atomic(path, json.as_bytes(), "database-export")?;
        Ok(())
    }

    pub fn import_json(&mut self, json: &str) -> Result<()> {
        let snapshot: Snapshot = serde_json::from_str(json)?;
        validate_snapshot(&snapshot)?;
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        transaction.execute("DELETE FROM projects", [])?;
        transaction.execute("DELETE FROM groups", [])?;
        insert_groups_in_order(&transaction, &snapshot.groups)?;
        for project in &snapshot.projects {
            insert_project(&transaction, project)?;
        }
        transaction.commit()?;
        Ok(())
    }
}

pub(crate) fn read_groups(connection: &Connection) -> Result<Vec<Group>> {
    let mut statement = connection.prepare(&format!("SELECT {GROUP_COLUMNS} FROM groups"))?;
    let mut groups = statement
        .query_map([], group_from_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    groups.sort_by_cached_key(|group| {
        (
            group.sort_order,
            group.name.to_lowercase(),
            group.id.clone(),
        )
    });
    Ok(groups)
}

pub(crate) fn read_projects(connection: &Connection) -> Result<Vec<Project>> {
    let mut statement = connection.prepare(&format!("SELECT {PROJECT_COLUMNS} FROM projects"))?;
    let mut projects = statement
        .query_map([], project_from_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    projects.sort_by_cached_key(|project| {
        (
            project.sort_order,
            project.name.to_lowercase(),
            project.id.clone(),
        )
    });
    Ok(projects)
}

fn fetch_group(connection: &Connection, id: &str) -> Result<Option<Group>> {
    Ok(connection
        .query_row(
            &format!("SELECT {GROUP_COLUMNS} FROM groups WHERE id=?1"),
            [id],
            group_from_row,
        )
        .optional()?)
}

fn fetch_project(connection: &Connection, id: &str) -> Result<Option<Project>> {
    Ok(connection
        .query_row(
            &format!("SELECT {PROJECT_COLUMNS} FROM projects WHERE id=?1"),
            [id],
            project_from_row,
        )
        .optional()?)
}

fn require_group(connection: &Connection, id: &str) -> Result<Group> {
    fetch_group(connection, id)?.ok_or_else(|| CoreError::NotFound {
        entity: "group",
        id: id.into(),
    })
}

fn require_project(connection: &Connection, id: &str) -> Result<Project> {
    fetch_project(connection, id)?.ok_or_else(|| CoreError::NotFound {
        entity: "project",
        id: id.into(),
    })
}

fn require_changed(changed: usize, entity: &'static str, id: &str) -> Result<()> {
    if changed == 0 {
        Err(CoreError::NotFound {
            entity,
            id: id.into(),
        })
    } else {
        Ok(())
    }
}

fn validate_group(group: &Group) -> Result<()> {
    if group.id.trim().is_empty() || group.name.trim().is_empty() {
        return Err(CoreError::InvalidInput(
            "group id and name cannot be empty".into(),
        ));
    }
    Ok(())
}

fn validate_project(project: &Project) -> Result<()> {
    if project.id.trim().is_empty() || project.name.trim().is_empty() {
        return Err(CoreError::InvalidInput(
            "project id and name cannot be empty".into(),
        ));
    }
    project.parse_env_vars().map_err(CoreError::InvalidInput)?;
    Ok(())
}

fn validate_parent(connection: &Connection, id: &str, parent_id: Option<&str>) -> Result<()> {
    let mut current = parent_id.map(str::to_owned);
    let mut visited = HashSet::new();
    while let Some(parent) = current {
        if parent == id || !visited.insert(parent.clone()) {
            return Err(CoreError::InvalidInput(
                "a group cannot be its own ancestor or a descendant of itself".into(),
            ));
        }
        current = require_group(connection, &parent)?.parent_id;
    }
    Ok(())
}

pub(crate) fn validate_snapshot(snapshot: &Snapshot) -> Result<()> {
    if snapshot.version != 1 {
        return Err(CoreError::InvalidInput(format!(
            "unsupported snapshot version: {}",
            snapshot.version
        )));
    }
    let mut groups = HashMap::new();
    for group in &snapshot.groups {
        validate_group(group)?;
        if groups.insert(group.id.as_str(), group).is_some() {
            return Err(CoreError::InvalidInput(format!(
                "duplicate group id: {}",
                group.id
            )));
        }
    }
    for group in &snapshot.groups {
        let mut current_id = group.parent_id.as_deref();
        let mut visited = HashSet::from([group.id.as_str()]);
        while let Some(parent_id) = current_id {
            if !visited.insert(parent_id) {
                return Err(CoreError::InvalidInput(
                    "snapshot contains a group cycle".into(),
                ));
            }
            current_id = groups
                .get(parent_id)
                .ok_or_else(|| {
                    CoreError::InvalidInput(format!("missing parent group: {parent_id}"))
                })?
                .parent_id
                .as_deref();
        }
    }
    let mut project_ids = HashSet::new();
    for project in &snapshot.projects {
        validate_project(project)?;
        if !project_ids.insert(&project.id) {
            return Err(CoreError::InvalidInput(format!(
                "duplicate project id: {}",
                project.id
            )));
        }
        if let Some(group_id) = project.group_id.as_deref() {
            if !groups.contains_key(group_id) {
                return Err(CoreError::InvalidInput(format!(
                    "missing project group: {group_id}"
                )));
            }
        }
    }
    Ok(())
}

pub(crate) fn insert_groups_in_order(connection: &Connection, groups: &[Group]) -> Result<()> {
    let mut inserted: HashSet<String> = read_groups(connection)?
        .into_iter()
        .map(|group| group.id)
        .collect();
    let mut pending: Vec<&Group> = groups.iter().collect();
    while !pending.is_empty() {
        let mut deferred = Vec::new();
        let previous_count = pending.len();
        for group in pending {
            if group
                .parent_id
                .as_ref()
                .is_none_or(|parent| inserted.contains(parent))
            {
                insert_group(connection, group)?;
                inserted.insert(group.id.clone());
            } else {
                deferred.push(group);
            }
        }
        if deferred.len() == previous_count {
            return Err(CoreError::InvalidInput(
                "groups contain a cycle or a missing parent".into(),
            ));
        }
        pending = deferred;
    }
    Ok(())
}

fn insert_group(connection: &Connection, group: &Group) -> Result<()> {
    connection.execute(
        &format!("INSERT INTO groups ({GROUP_COLUMNS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)"),
        params![
            group.id,
            group.name,
            group.parent_id,
            group.sort_order,
            group.icon,
            group.color,
            group.bound_path,
            group.collapsed,
            group.created_at
        ],
    )?;
    Ok(())
}

pub(crate) fn insert_project(connection: &Connection, project: &Project) -> Result<()> {
    let linked_dirs_json = serde_json::to_string(&project.linked_dirs)
        .map_err(|e| CoreError::InvalidInput(e.to_string()))?;
    connection.execute(
        &format!("INSERT INTO projects ({PROJECT_COLUMNS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19)"),
        params![project.id,project.name,project.path,path_mode_name(project.path_mode),project.group_id,project.sort_order,project.cli_tool,project.cli_args,project.startup_cmd,project.shell,project.env_vars,project.icon,project.color,project.pinned,project.created_at,project.updated_at,project.use_herdr,linked_dirs_json,project.mount_linked_dirs],
    )?;
    Ok(())
}

fn ensure_project_columns(connection: &Connection) -> Result<()> {
    let mut statement = connection.prepare("PRAGMA table_info(projects)")?;
    let columns = statement
        .query_map([], |row| row.get::<_, String>(1))?
        .map(|result| result.map(|name| name.to_ascii_lowercase()))
        .collect::<rusqlite::Result<HashSet<_>>>()?;
    if !columns.contains("use_herdr") {
        connection.execute(
            "ALTER TABLE projects ADD COLUMN use_herdr INTEGER NOT NULL DEFAULT 0",
            [],
        )?;
    }
    if !columns.contains("linked_dirs") {
        connection.execute(
            "ALTER TABLE projects ADD COLUMN linked_dirs TEXT NOT NULL DEFAULT '[]'",
            [],
        )?;
    }
    if !columns.contains("mount_linked_dirs") {
        connection.execute(
            "ALTER TABLE projects ADD COLUMN mount_linked_dirs INTEGER NOT NULL DEFAULT 0",
            [],
        )?;
    }
    Ok(())
}

fn path_mode_name(mode: PathMode) -> &'static str {
    match mode {
        PathMode::Custom => "custom",
        PathMode::Inherit => "inherit",
    }
}

pub(crate) fn group_from_row(row: &Row<'_>) -> rusqlite::Result<Group> {
    Ok(Group {
        id: row.get(0)?,
        name: row.get(1)?,
        parent_id: row.get(2)?,
        sort_order: row.get(3)?,
        icon: row.get(4)?,
        color: row.get(5)?,
        bound_path: row.get(6)?,
        collapsed: row.get(7)?,
        created_at: row.get(8)?,
    })
}

pub(crate) fn project_from_row(row: &Row<'_>) -> rusqlite::Result<Project> {
    let mode: String = row.get(3)?;
    let path_mode = match mode.as_str() {
        "custom" => PathMode::Custom,
        "inherit" => PathMode::Inherit,
        _ => {
            return Err(rusqlite::Error::FromSqlConversionFailure(
                3,
                rusqlite::types::Type::Text,
                Box::new(CoreError::InvalidInput(format!(
                    "invalid stored path_mode: {mode}"
                ))),
            ));
        }
    };
    Ok(Project {
        id: row.get(0)?,
        name: row.get(1)?,
        path: row.get(2)?,
        path_mode,
        group_id: row.get(4)?,
        sort_order: row.get(5)?,
        cli_tool: row.get(6)?,
        cli_args: row.get(7)?,
        startup_cmd: row.get(8)?,
        shell: row.get(9)?,
        env_vars: row.get(10)?,
        icon: row.get(11)?,
        color: row.get(12)?,
        pinned: row.get(13)?,
        created_at: row.get(14)?,
        updated_at: row.get(15)?,
        use_herdr: row.get(16)?,
        linked_dirs: serde_json::from_str::<Vec<String>>(&row.get::<_, String>(17)?).map_err(
            |error| rusqlite::Error::FromSqlConversionFailure(
                17,
                rusqlite::types::Type::Text,
                Box::new(error),
            ),
        )?,
        mount_linked_dirs: row.get(18).unwrap_or(false),
    })
}

#[cfg(test)]
mod tests {
    use super::{Database, Snapshot};
    use crate::model::{Group, Project};

    #[test]
    fn schema_contains_only_the_two_core_tables() {
        let database = Database::open_in_memory().unwrap();
        let mut statement = database.connection.prepare("SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name").unwrap();
        let tables = statement
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        assert_eq!(tables, ["groups", "projects"]);
    }

    #[test]
    fn every_connection_enables_foreign_keys() {
        let database = Database::open_in_memory().unwrap();
        let enabled: i64 = database
            .connection
            .query_row("PRAGMA foreign_keys", [], |row| row.get(0))
            .unwrap();
        assert_eq!(enabled, 1);
    }

    #[test]
    fn disk_databases_use_write_ahead_logging() {
        let directory = tempfile::tempdir().unwrap();
        let database = Database::open(directory.path().join("database.db")).unwrap();
        let mode: String = database
            .connection
            .query_row("PRAGMA journal_mode", [], |row| row.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
    }

    #[test]
    fn failed_snapshot_insert_rolls_back_the_entire_destructive_restore() {
        let mut database = Database::open_in_memory().unwrap();
        let saved = Project::new("Saved", "C:/saved");
        database.create_project(&saved).unwrap();
        database.connection.execute_batch("CREATE TRIGGER reject_restore BEFORE INSERT ON projects WHEN NEW.id='blocked' BEGIN SELECT RAISE(ABORT,'forced insert failure'); END").unwrap();
        let before = database.export_json().unwrap();
        let parent = Group::new("New group");
        let first = Project::new("First", "D:/first");
        let mut blocked = Project::new("Blocked", "D:/blocked");
        blocked.id = "blocked".into();
        let snapshot = Snapshot {
            version: 1,
            groups: vec![parent],
            projects: vec![first, blocked],
        };
        assert!(
            database
                .import_json(&serde_json::to_string(&snapshot).unwrap())
                .is_err()
        );
        assert_eq!(database.export_json().unwrap(), before);
    }

    #[test]
    fn failed_group_delete_rolls_back_project_and_child_promotions() {
        let mut database = Database::open_in_memory().unwrap();
        let parent = Group::new("Parent");
        let mut child = Group::new("Child");
        child.parent_id = Some(parent.id.clone());
        let mut project = Project::new("Project", "C:/code");
        project.group_id = Some(parent.id.clone());
        database.create_group(&parent).unwrap();
        database.create_group(&child).unwrap();
        database.create_project(&project).unwrap();
        database.connection.execute_batch("CREATE TRIGGER reject_delete BEFORE DELETE ON groups BEGIN SELECT RAISE(ABORT,'forced delete failure'); END").unwrap();
        let before = database.export_json().unwrap();
        assert!(database.delete_group(&parent.id).is_err());
        assert_eq!(database.export_json().unwrap(), before);
    }

    #[test]
    fn failed_reorder_rolls_back_already_updated_group_positions() {
        let mut database = Database::open_in_memory().unwrap();
        let mut parent = Group::new("Parent");
        parent.sort_order = 5;
        let mut project = Project::new("Project", "C:/code");
        project.sort_order = 6;
        database.create_group(&parent).unwrap();
        database.create_project(&project).unwrap();
        database.connection.execute_batch("CREATE TRIGGER reject_order BEFORE UPDATE OF sort_order ON projects BEGIN SELECT RAISE(ABORT,'forced order failure'); END").unwrap();
        let before = database.export_json().unwrap();
        assert!(
            database
                .reorder_siblings(None, &[parent.id], &[project.id])
                .is_err()
        );
        assert_eq!(database.export_json().unwrap(), before);
    }

    #[test]
    fn legacy_database_without_use_herdr_migrates_safely() {
        let directory = tempfile::tempdir().unwrap();
        let db_path = directory.path().join("legacy.db");
        {
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE groups (
                    id TEXT PRIMARY KEY, name TEXT NOT NULL, parent_id TEXT,
                    sort_order INTEGER NOT NULL DEFAULT 0, icon TEXT NOT NULL DEFAULT '',
                    color TEXT NOT NULL DEFAULT '', bound_path TEXT NOT NULL DEFAULT '',
                    collapsed INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL
                );
                CREATE TABLE projects (
                    id TEXT PRIMARY KEY, name TEXT NOT NULL, path TEXT NOT NULL DEFAULT '',
                    path_mode TEXT NOT NULL DEFAULT 'custom', group_id TEXT,
                    sort_order INTEGER NOT NULL DEFAULT 0, cli_tool TEXT NOT NULL DEFAULT '',
                    cli_args TEXT NOT NULL DEFAULT '', startup_cmd TEXT NOT NULL DEFAULT '',
                    shell TEXT NOT NULL DEFAULT '', env_vars TEXT NOT NULL DEFAULT '{}',
                    icon TEXT NOT NULL DEFAULT '', color TEXT NOT NULL DEFAULT '',
                    pinned INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL,
                    updated_at TEXT NOT NULL
                );
                INSERT INTO projects (id, name, path, created_at, updated_at)
                VALUES ('p1', 'Legacy', 'C:/legacy', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');",
            )
            .unwrap();
        }
        let mut database = Database::open(&db_path).unwrap();
        let mut loaded = database.get_project("p1").unwrap().unwrap();
        assert!(!loaded.use_herdr);
        loaded.use_herdr = true;
        database.update_project(&loaded).unwrap();
        assert!(database.get_project("p1").unwrap().unwrap().use_herdr);
    }

    #[test]
    fn malformed_linked_directory_json_is_reported_and_export_is_atomic() {
        let directory = tempfile::tempdir().unwrap();
        let mut database = Database::open_in_memory().unwrap();
        let project = Project::new("demo", "C:/demo");
        database.create_project(&project).unwrap();
        let export = directory.path().join("nested/export.json");
        database.export_json_to_file(&export).unwrap();
        assert!(serde_json::from_str::<Snapshot>(&std::fs::read_to_string(&export).unwrap()).is_ok());
        database.connection.execute("UPDATE projects SET linked_dirs='not json' WHERE id=?1", [&project.id]).unwrap();
        assert!(database.get_project(&project.id).is_err());
        database.export_json_to_file(&export).unwrap_err();
    }

    #[test]
    fn project_migration_matches_existing_column_names_case_insensitively() {
        let connection = rusqlite::Connection::open_in_memory().unwrap();
        connection.execute_batch("CREATE TABLE projects (ID TEXT PRIMARY KEY, NAME TEXT, PATH TEXT, PATH_MODE TEXT, GROUP_ID TEXT, SORT_ORDER INTEGER, CLI_TOOL TEXT, CLI_ARGS TEXT, STARTUP_CMD TEXT, SHELL TEXT, ENV_VARS TEXT, ICON TEXT, COLOR TEXT, PINNED INTEGER, CREATED_AT TEXT, UPDATED_AT TEXT, USE_HERDR INTEGER, LINKED_DIRS TEXT, MOUNT_LINKED_DIRS INTEGER);").unwrap();
        super::ensure_project_columns(&connection).unwrap();
        let columns: i64 = connection.query_row("SELECT COUNT(*) FROM pragma_table_info('projects') WHERE lower(name)='linked_dirs'", [], |row| row.get(0)).unwrap();
        assert_eq!(columns, 1);
    }
}
