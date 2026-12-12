use std::{fs, path::Path};

use cm_core::{
    db::Database,
    import_v1::import_v1,
    model::{Group, PathMode, Project},
};
use rusqlite::{Connection, params};

fn early_database(path: &Path) {
    let source = Connection::open(path).unwrap();
    source.execute_batch("
        CREATE TABLE groups (id TEXT PRIMARY KEY, name TEXT NOT NULL, parent_id TEXT, sort_order INTEGER DEFAULT 0, created_at TEXT);
        CREATE TABLE projects (id TEXT PRIMARY KEY, name TEXT NOT NULL, path TEXT, group_id TEXT, sort_order INTEGER DEFAULT 0, cli_tool TEXT, startup_cmd TEXT, env_vars TEXT, created_at TEXT, updated_at TEXT);
        INSERT INTO groups VALUES ('child','Child','root',4,'2020-01-01T00:00:00Z');
        INSERT INTO groups VALUES ('root','Root',NULL,2,'2020-01-01T00:00:00Z');
        INSERT INTO projects VALUES ('one','One','C:/one','child',1,'claude','', '{}','2020-01-01T00:00:00Z','2020-01-02T00:00:00Z');
        INSERT INTO projects VALUES ('two','Two','D:/two',NULL,0,NULL,NULL,NULL,NULL,NULL);
    ").unwrap();
}

fn modern_database(path: &Path) {
    let source = Connection::open(path).unwrap();
    source.execute_batch("
        CREATE TABLE groups (id TEXT PRIMARY KEY, name TEXT NOT NULL, parent_id TEXT, sort_order INTEGER DEFAULT 0, icon TEXT, color TEXT, bound_path TEXT, collapsed INTEGER, created_at TEXT);
        CREATE TABLE projects (id TEXT PRIMARY KEY, name TEXT NOT NULL, path TEXT, path_mode TEXT, group_id TEXT, sort_order INTEGER DEFAULT 0, cli_tool TEXT, cli_args TEXT, startup_cmd TEXT, shell TEXT, env_vars TEXT, icon TEXT, color TEXT, pinned INTEGER, created_at TEXT, updated_at TEXT, environment_type TEXT, ssh_host_id TEXT, remote_path TEXT, provider_overrides TEXT);
        INSERT INTO groups VALUES ('team','团队',NULL,3,'folder','#112233','D:/inherited',1,'2025-01-01T00:00:00Z');
        INSERT INTO projects VALUES ('local','本地','D:/custom','inherit','team',7,'codex','--help','','pwsh','{\"LANG\":\"中文\"}','terminal','#abcdef',1,'2025-01-01T00:00:00Z','2025-01-02T00:00:00Z','local',NULL,'','{}');
        INSERT INTO projects VALUES ('remote','Remote','/srv/app','custom','team',8,'claude','','','', '{}','','',0,'','','ssh','host','/srv/app','{}');
        INSERT INTO projects VALUES ('wsl','WSL','C:/wsl','custom',NULL,0,'','','','wsl','{}','','',0,'','','wsl',NULL,'','{}');
    ").unwrap();
}

#[test]
fn early_schema_imports_missing_columns_with_defaults_and_is_idempotent() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("early.db");
    early_database(&path);
    let original = fs::read(&path).unwrap();
    let mut database = Database::open_in_memory().unwrap();
    let report = import_v1(&mut database, &path).unwrap();
    assert_eq!(report.imported_groups, 2);
    assert_eq!(report.imported_projects, 2);
    assert_eq!(report.skipped_existing, 0);
    assert_eq!(report.skipped_ssh_projects, 0);
    let entry = database.get_project("one").unwrap().unwrap();
    assert_eq!(entry.group_id.as_deref(), Some("child"));
    assert_eq!(entry.cli_tool, "claude");
    assert_eq!(entry.cli_args, "");
    assert_eq!(entry.path_mode, PathMode::Custom);
    assert_eq!(entry.created_at, "2020-01-01T00:00:00Z");
    assert_eq!(database.get_project("two").unwrap().unwrap().env_vars, "{}");
    assert_eq!(database.get_group("root").unwrap().unwrap().bound_path, "");
    let repeat = import_v1(&mut database, &path).unwrap();
    assert_eq!(repeat.imported_groups, 0);
    assert_eq!(repeat.imported_projects, 0);
    assert_eq!(repeat.skipped_existing, 4);
    assert_eq!(database.list_projects().unwrap().len(), 2);
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
}

#[test]
fn full_schema_preserves_launch_fields_and_skips_only_ssh_projects() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("modern.db");
    modern_database(&path);
    let original = fs::read(&path).unwrap();
    let mut database = Database::open_in_memory().unwrap();
    let report = import_v1(&mut database, &path).unwrap();
    assert_eq!(
        (
            report.imported_groups,
            report.imported_projects,
            report.skipped_ssh_projects
        ),
        (1, 2, 1)
    );
    let entry = database.get_project("local").unwrap().unwrap();
    assert_eq!(entry.path_mode, PathMode::Inherit);
    assert_eq!(entry.cli_args, "--help");
    assert_eq!(entry.shell, "pwsh");
    assert_eq!(entry.icon, "terminal");
    assert_eq!(entry.color, "#abcdef");
    assert_eq!(
        entry
            .parse_env_vars()
            .unwrap()
            .get("LANG")
            .map(String::as_str),
        Some("中文")
    );
    assert!(entry.pinned);
    assert!(database.get_project("remote").unwrap().is_none());
    assert_eq!(database.get_project("wsl").unwrap().unwrap().shell, "wsl");
    assert!(database.get_group("team").unwrap().unwrap().collapsed);
    let repeat = import_v1(&mut database, &path).unwrap();
    assert_eq!(repeat.skipped_existing, 3);
    assert_eq!(repeat.skipped_ssh_projects, 1);
    assert_eq!(fs::read(&path).unwrap(), original);
}

#[test]
fn conflicts_preserve_existing_records_and_import_new_children_under_them() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("early.db");
    early_database(&path);
    let mut database = Database::open_in_memory().unwrap();
    let mut existing_group = Group::new("Existing root");
    existing_group.id = "root".into();
    database.create_group(&existing_group).unwrap();
    let mut existing_project = Project::new("Existing project", "D:/existing");
    existing_project.id = "one".into();
    database.create_project(&existing_project).unwrap();
    let report = import_v1(&mut database, &path).unwrap();
    assert_eq!(
        (
            report.imported_groups,
            report.imported_projects,
            report.skipped_existing
        ),
        (1, 1, 2)
    );
    assert_eq!(database.get_group("root").unwrap(), Some(existing_group));
    assert_eq!(database.get_project("one").unwrap(), Some(existing_project));
    assert_eq!(
        database
            .get_group("child")
            .unwrap()
            .unwrap()
            .parent_id
            .as_deref(),
        Some("root")
    );
}

#[test]
fn earliest_group_name_only_schema_synthesizes_stable_groups() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("v0001.db");
    let source = Connection::open(&path).unwrap();
    source.execute_batch("
        CREATE TABLE projects (id TEXT PRIMARY KEY,name TEXT NOT NULL,path TEXT,group_name TEXT,created_at INTEGER,updated_at INTEGER);
        INSERT INTO projects VALUES ('one','One','C:/one','工具',12345,12346);
        INSERT INTO projects VALUES ('two','Two','C:/two','工具',12345,12346);
        INSERT INTO projects VALUES ('root','Root','C:/root','',12345,12346);
    ").unwrap();
    drop(source);
    let mut database = Database::open_in_memory().unwrap();
    let report = import_v1(&mut database, &path).unwrap();
    assert_eq!((report.imported_groups, report.imported_projects), (1, 3));
    let imported_group = &database.list_groups().unwrap()[0];
    assert_eq!(imported_group.name, "工具");
    assert_eq!(
        database
            .get_project("one")
            .unwrap()
            .unwrap()
            .group_id
            .as_ref(),
        Some(&imported_group.id)
    );
    assert_eq!(
        database
            .get_project("two")
            .unwrap()
            .unwrap()
            .group_id
            .as_ref(),
        Some(&imported_group.id)
    );
    assert_eq!(
        database.get_project("root").unwrap().unwrap().group_id,
        None
    );
    assert_eq!(
        database.get_project("one").unwrap().unwrap().created_at,
        "12345"
    );
    let repeat = import_v1(&mut database, &path).unwrap();
    assert_eq!(
        (
            repeat.imported_groups,
            repeat.imported_projects,
            repeat.skipped_existing
        ),
        (0, 0, 3)
    );
}

#[test]
fn missing_sources_are_not_created_and_unrelated_databases_are_rejected() {
    let directory = tempfile::tempdir().unwrap();
    let missing = directory.path().join("missing.db");
    let mut database = Database::open_in_memory().unwrap();
    assert!(import_v1(&mut database, &missing).is_err());
    assert!(!missing.exists());
    let unrelated = directory.path().join("other.db");
    Connection::open(&unrelated)
        .unwrap()
        .execute_batch("CREATE TABLE unrelated(id TEXT)")
        .unwrap();
    assert!(import_v1(&mut database, &unrelated).is_err());
    assert!(database.list_groups().unwrap().is_empty());
}

#[test]
fn malformed_legacy_records_roll_back_the_entire_import() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("invalid.db");
    early_database(&path);
    let source = Connection::open(&path).unwrap();
    source
        .execute("UPDATE projects SET env_vars=?1 WHERE id='two'", ["[]"])
        .unwrap();
    drop(source);
    let mut database = Database::open_in_memory().unwrap();
    database
        .create_project(&Project::new("Keep", "D:/keep"))
        .unwrap();
    let before = database.export_json().unwrap();
    assert!(import_v1(&mut database, &path).is_err());
    assert_eq!(database.export_json().unwrap(), before);
}

#[test]
fn cyclic_legacy_groups_fail_without_partial_target_writes() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("cycle.db");
    early_database(&path);
    let source = Connection::open(&path).unwrap();
    source
        .execute("UPDATE groups SET parent_id='child' WHERE id='root'", [])
        .unwrap();
    drop(source);
    let mut database = Database::open_in_memory().unwrap();
    assert!(import_v1(&mut database, &path).is_err());
    assert!(database.list_groups().unwrap().is_empty());
    assert!(database.list_projects().unwrap().is_empty());
}

#[test]
fn dangling_legacy_references_are_preserved_as_root_records() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("dangling.db");
    early_database(&path);
    let source = Connection::open(&path).unwrap();
    source
        .execute("UPDATE groups SET parent_id='missing' WHERE id='root'", [])
        .unwrap();
    source
        .execute("UPDATE projects SET group_id='missing' WHERE id='two'", [])
        .unwrap();
    drop(source);
    let mut database = Database::open_in_memory().unwrap();
    import_v1(&mut database, &path).unwrap();
    assert_eq!(database.get_group("root").unwrap().unwrap().parent_id, None);
    assert_eq!(database.get_project("two").unwrap().unwrap().group_id, None);
    assert_eq!(database.list_projects().unwrap().len(), 2);
}

#[test]
fn unsupported_path_modes_fail_instead_of_changing_launch_semantics() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("modern.db");
    modern_database(&path);
    let source = Connection::open(&path).unwrap();
    source
        .execute(
            "UPDATE projects SET path_mode=?1 WHERE id='local'",
            ["unknown"],
        )
        .unwrap();
    drop(source);
    let mut database = Database::open_in_memory().unwrap();
    assert!(import_v1(&mut database, &path).is_err());
    assert!(database.list_groups().unwrap().is_empty());
}

#[test]
fn import_rejects_the_target_database_as_its_own_source() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("target.db");
    let mut database = Database::open(&path).unwrap();
    assert!(import_v1(&mut database, &path).is_err());
}

#[test]
fn ssh_rows_are_skipped_before_parsing_unneeded_invalid_launch_fields() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("modern.db");
    modern_database(&path);
    let source = Connection::open(&path).unwrap();
    source
        .execute(
            "UPDATE projects SET path_mode=?1,env_vars=?2,environment_type=?3 WHERE id='remote'",
            params!["unsupported", "not json", "SSH"],
        )
        .unwrap();
    drop(source);
    let mut database = Database::open_in_memory().unwrap();
    let report = import_v1(&mut database, &path).unwrap();
    assert_eq!(
        (report.imported_projects, report.skipped_ssh_projects),
        (2, 1)
    );
}
