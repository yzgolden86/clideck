use cm_core::{
    db::{Database, Snapshot},
    model::{Group, PathMode, Project},
};

fn group(id: &str, parent: Option<&str>) -> Group {
    let mut group = Group::new(id);
    group.id = id.into();
    group.parent_id = parent.map(str::to_owned);
    group
}

fn project(id: &str, parent: Option<&str>) -> Project {
    let mut project = Project::new(id, "C:/code");
    project.id = id.into();
    project.group_id = parent.map(str::to_owned);
    project
}

#[test]
fn group_and_project_crud_round_trip_all_fields() {
    let mut database = Database::open_in_memory().unwrap();
    let mut parent = group("root", None);
    parent.icon = "folder".into();
    parent.color = "#123456".into();
    parent.bound_path = "D:/继承路径".into();
    parent.collapsed = true;
    parent.sort_order = 7;
    database.create_group(&parent).unwrap();
    assert_eq!(database.get_group("root").unwrap(), Some(parent.clone()));

    let mut entry = project("entry", Some("root"));
    entry.path_mode = PathMode::Inherit;
    entry.cli_tool = "codex".into();
    entry.cli_args = "--name \"a b\"".into();
    entry.startup_cmd = "custom --run".into();
    entry.shell = "pwsh".into();
    entry.env_vars = r#"{"TEST":"中文"}"#.into();
    entry.icon = "terminal".into();
    entry.color = "#abcdef".into();
    entry.pinned = true;
    entry.use_herdr = true;
    entry.sort_order = -4;
    database.create_project(&entry).unwrap();
    assert_eq!(database.get_project("entry").unwrap(), Some(entry.clone()));

    parent.name = "Changed root".into();
    parent.collapsed = false;
    database.update_group(&parent).unwrap();
    entry.name = "Changed project".into();
    entry.cli_args = "--help".into();
    entry.use_herdr = false;
    database.update_project(&entry).unwrap();
    assert_eq!(database.list_groups().unwrap(), [parent]);
    assert_eq!(database.list_projects().unwrap(), [entry]);
    database.delete_project("entry").unwrap();
    database.delete_group("root").unwrap();
    assert!(database.list_projects().unwrap().is_empty());
    assert!(database.list_groups().unwrap().is_empty());
}

#[test]
fn portable_database_creates_parent_directories_and_survives_reopen() {
    let directory = tempfile::tempdir().unwrap();
    let portable = directory.path().join("portable/data");
    {
        let mut database = Database::open_data_dir(Some(&portable)).unwrap();
        database.create_group(&group("saved", None)).unwrap();
        database
            .create_project(&project("saved-project", Some("saved")))
            .unwrap();
    }
    assert!(portable.join("clideck.db").is_file());
    let database = Database::open_data_dir(Some(&portable)).unwrap();
    assert_eq!(database.list_groups().unwrap().len(), 1);
    assert_eq!(database.list_projects().unwrap()[0].id, "saved-project");
}

#[test]
fn list_order_uses_unicode_lowercase_names_after_sort_order() {
    let mut database = Database::open_in_memory().unwrap();
    for name in ["ÄZ", "äa"] {
        database.create_group(&group(name, None)).unwrap();
        database.create_project(&project(name, None)).unwrap();
    }
    let group_names: Vec<String> = database
        .list_groups()
        .unwrap()
        .into_iter()
        .map(|group| group.name)
        .collect();
    let project_names: Vec<String> = database
        .list_projects()
        .unwrap()
        .into_iter()
        .map(|project| project.name)
        .collect();
    assert_eq!(group_names, ["äa", "ÄZ"]);
    assert_eq!(project_names, ["äa", "ÄZ"]);
}

#[test]
fn duplicate_ids_and_invalid_references_never_overwrite_records() {
    let mut database = Database::open_in_memory().unwrap();
    let parent = group("root", None);
    database.create_group(&parent).unwrap();
    let mut duplicate = parent.clone();
    duplicate.name = "overwrite".into();
    assert!(database.create_group(&duplicate).is_err());
    assert!(
        database
            .create_group(&group("orphan", Some("missing")))
            .is_err()
    );
    assert!(
        database
            .create_project(&project("orphan", Some("missing")))
            .is_err()
    );
    assert_eq!(database.list_groups().unwrap(), [parent]);
    assert!(database.list_projects().unwrap().is_empty());
}

#[test]
fn invalid_names_ids_and_environment_shapes_are_rejected() {
    let mut database = Database::open_in_memory().unwrap();
    let mut bad_group = group("group", None);
    bad_group.name = " ".into();
    assert!(database.create_group(&bad_group).is_err());
    let mut bad_project = project("project", None);
    bad_project.env_vars = "[]".into();
    assert!(database.create_project(&bad_project).is_err());
    bad_project.env_vars = "{}".into();
    bad_project.id.clear();
    assert!(database.create_project(&bad_project).is_err());
    assert!(database.list_groups().unwrap().is_empty());
    assert!(database.list_projects().unwrap().is_empty());
}

#[test]
fn collapsed_and_pinned_updates_persist_without_changing_other_fields() {
    let mut database = Database::open_in_memory().unwrap();
    database.create_group(&group("root", None)).unwrap();
    database
        .create_project(&project("entry", Some("root")))
        .unwrap();
    database.set_group_collapsed("root", true).unwrap();
    database.set_project_pinned("entry", true).unwrap();
    assert!(database.get_group("root").unwrap().unwrap().collapsed);
    let entry = database.get_project("entry").unwrap().unwrap();
    assert!(entry.pinned);
    assert_eq!(entry.path, "C:/code");
    database.set_group_collapsed("root", false).unwrap();
    database.set_project_pinned("entry", false).unwrap();
    assert!(!database.get_group("root").unwrap().unwrap().collapsed);
    assert!(!database.get_project("entry").unwrap().unwrap().pinned);
}

#[test]
fn deleting_a_group_promotes_direct_projects_and_children_to_its_parent() {
    let mut database = Database::open_in_memory().unwrap();
    for entry in [
        group("root", None),
        group("deleted", Some("root")),
        group("child", Some("deleted")),
    ] {
        database.create_group(&entry).unwrap();
    }
    database
        .create_project(&project("direct", Some("deleted")))
        .unwrap();
    database
        .create_project(&project("descendant", Some("child")))
        .unwrap();
    database.delete_group("deleted").unwrap();
    assert_eq!(database.get_group("deleted").unwrap(), None);
    assert_eq!(
        database
            .get_group("child")
            .unwrap()
            .unwrap()
            .parent_id
            .as_deref(),
        Some("root")
    );
    assert_eq!(
        database
            .get_project("direct")
            .unwrap()
            .unwrap()
            .group_id
            .as_deref(),
        Some("root")
    );
    assert_eq!(
        database
            .get_project("descendant")
            .unwrap()
            .unwrap()
            .group_id
            .as_deref(),
        Some("child")
    );
    assert_eq!(database.list_projects().unwrap().len(), 2);
}

#[test]
fn deleting_a_root_preserves_its_descendants_at_the_workspace_root() {
    let mut database = Database::open_in_memory().unwrap();
    database.create_group(&group("root", None)).unwrap();
    database
        .create_group(&group("child", Some("root")))
        .unwrap();
    database
        .create_project(&project("direct", Some("root")))
        .unwrap();
    database
        .create_project(&project("descendant", Some("child")))
        .unwrap();
    database.delete_group("root").unwrap();
    assert_eq!(database.list_groups().unwrap().len(), 1);
    assert_eq!(
        database.get_group("child").unwrap().unwrap().parent_id,
        None
    );
    assert_eq!(
        database.get_project("direct").unwrap().unwrap().group_id,
        None
    );
    assert_eq!(database.list_projects().unwrap().len(), 2);
}

#[test]
fn move_group_rejects_self_descendant_and_missing_targets_atomically() {
    let mut database = Database::open_in_memory().unwrap();
    for entry in [
        group("root", None),
        group("child", Some("root")),
        group("leaf", Some("child")),
    ] {
        database.create_group(&entry).unwrap();
    }
    let before = database.export_json().unwrap();
    for target in ["root", "child", "leaf", "missing"] {
        assert!(database.move_group("root", Some(target)).is_err());
        assert_eq!(database.export_json().unwrap(), before);
    }
    database.move_group("leaf", None).unwrap();
    assert_eq!(database.get_group("leaf").unwrap().unwrap().parent_id, None);
}

#[test]
fn update_group_cannot_bypass_cycle_validation() {
    let mut database = Database::open_in_memory().unwrap();
    let parent = group("root", None);
    database.create_group(&parent).unwrap();
    database
        .create_group(&group("child", Some("root")))
        .unwrap();
    let mut updated = parent.clone();
    updated.parent_id = Some("child".into());
    assert!(database.update_group(&updated).is_err());
    assert_eq!(database.get_group("root").unwrap(), Some(parent));
}

#[test]
fn project_moves_can_cross_groups_or_return_to_root() {
    let mut database = Database::open_in_memory().unwrap();
    for entry in [group("first", None), group("second", None)] {
        database.create_group(&entry).unwrap();
    }
    database
        .create_project(&project("entry", Some("first")))
        .unwrap();
    database.move_project("entry", Some("second"), 9).unwrap();
    let moved = database.get_project("entry").unwrap().unwrap();
    assert_eq!(moved.group_id.as_deref(), Some("second"));
    assert_eq!(moved.sort_order, 9);
    assert!(database.move_project("entry", Some("missing"), 1).is_err());
    assert_eq!(database.get_project("entry").unwrap(), Some(moved));
    database.move_project("entry", None, -2).unwrap();
    assert_eq!(
        database.get_project("entry").unwrap().unwrap().group_id,
        None
    );
}

#[test]
fn reorder_assigns_a_complete_deterministic_sequence_within_the_requested_parent() {
    let mut database = Database::open_in_memory().unwrap();
    for entry in [group("a", None), group("b", None)] {
        database.create_group(&entry).unwrap();
    }
    for entry in [
        project("first", None),
        project("second", None),
        project("nested", Some("a")),
    ] {
        database.create_project(&entry).unwrap();
    }
    database
        .reorder_siblings(
            None,
            &["b".into(), "a".into()],
            &["second".into(), "first".into()],
        )
        .unwrap();
    assert_eq!(database.get_group("b").unwrap().unwrap().sort_order, 0);
    assert_eq!(database.get_group("a").unwrap().unwrap().sort_order, 1);
    assert_eq!(
        database.get_project("second").unwrap().unwrap().sort_order,
        2
    );
    assert_eq!(
        database.get_project("first").unwrap().unwrap().sort_order,
        3
    );
    assert_eq!(
        database.get_project("nested").unwrap().unwrap().sort_order,
        0
    );
}

#[test]
fn invalid_reorders_roll_back_duplicates_omissions_and_cross_parent_ids() {
    let mut database = Database::open_in_memory().unwrap();
    for entry in [group("a", None), group("b", None)] {
        database.create_group(&entry).unwrap();
    }
    for entry in [project("root", None), project("nested", Some("a"))] {
        database.create_project(&entry).unwrap();
    }
    let before = database.export_json().unwrap();
    for (groups, projects) in [
        (vec!["a".into(), "a".into()], vec!["root".into()]),
        (vec!["a".into()], vec!["root".into()]),
        (vec!["b".into(), "a".into()], vec!["nested".into()]),
    ] {
        assert!(database.reorder_siblings(None, &groups, &projects).is_err());
        assert_eq!(database.export_json().unwrap(), before);
    }
}

#[test]
fn cloning_allocates_new_identity_but_preserves_launch_configuration() {
    let mut database = Database::open_in_memory().unwrap();
    database.create_group(&group("root", None)).unwrap();
    let mut original = project("entry", Some("root"));
    original.cli_tool = "codex".into();
    original.cli_args = "--sandbox read-only".into();
    original.shell = "cmd".into();
    original.env_vars = r#"{"LANG":"zh_CN"}"#.into();
    original.pinned = true;
    original.path_mode = PathMode::Inherit;
    original.sort_order = 3;
    database.create_project(&original).unwrap();
    let cloned = database.clone_project("entry").unwrap();
    assert_ne!(cloned.id, "entry");
    assert!(uuid::Uuid::parse_str(&cloned.id).is_ok());
    assert_eq!(cloned.name, "entry (copy)");
    assert_eq!(cloned.cli_tool, "codex");
    assert_eq!(cloned.cli_args, "--sandbox read-only");
    assert_eq!(cloned.shell, "cmd");
    assert_eq!(cloned.env_vars, original.env_vars);
    assert_eq!(cloned.group_id, original.group_id);
    assert_eq!(cloned.path_mode, PathMode::Inherit);
    assert_eq!(cloned.sort_order, 4);
    assert!(cloned.pinned);
    assert_eq!(database.get_project("entry").unwrap(), Some(original));
    assert_eq!(database.get_project(&cloned.id).unwrap(), Some(cloned));
}

#[test]
fn missing_mutation_targets_are_explicit_errors() {
    let mut database = Database::open_in_memory().unwrap();
    assert!(database.delete_group("missing").is_err());
    assert!(database.delete_project("missing").is_err());
    assert!(database.update_group(&group("missing", None)).is_err());
    assert!(database.update_project(&project("missing", None)).is_err());
    assert!(database.set_group_collapsed("missing", true).is_err());
    assert!(database.set_project_pinned("missing", true).is_err());
    assert!(database.clone_project("missing").is_err());
    assert!(database.move_group("missing", None).is_err());
    assert!(database.move_project("missing", None, 0).is_err());
    assert!(
        database
            .reorder_siblings(Some("missing"), &[], &[])
            .is_err()
    );
}

#[test]
fn snapshot_restore_replaces_data_and_accepts_children_before_parents() {
    let mut database = Database::open_in_memory().unwrap();
    database
        .create_project(&project("replace-me", None))
        .unwrap();
    let snapshot = Snapshot {
        version: 1,
        groups: vec![group("child", Some("root")), group("root", None)],
        projects: vec![project("restored", Some("child"))],
    };
    database
        .import_json(&serde_json::to_string(&snapshot).unwrap())
        .unwrap();
    assert_eq!(database.list_groups().unwrap().len(), 2);
    assert_eq!(database.get_project("replace-me").unwrap(), None);
    assert_eq!(
        database
            .get_project("restored")
            .unwrap()
            .unwrap()
            .group_id
            .as_deref(),
        Some("child")
    );
    let exported = database.export_json().unwrap();
    let mut restored = Database::open_in_memory().unwrap();
    restored.import_json(&exported).unwrap();
    assert_eq!(restored.export_json().unwrap(), exported);
}

#[test]
fn invalid_snapshots_leave_all_previous_data_intact() {
    let mut database = Database::open_in_memory().unwrap();
    database.create_group(&group("saved", None)).unwrap();
    database
        .create_project(&project("saved-project", Some("saved")))
        .unwrap();
    let before = database.export_json().unwrap();
    let mut invalid_environment = project("invalid", None);
    invalid_environment.env_vars = "[1]".into();
    let snapshots = [
        Snapshot {
            version: 2,
            groups: vec![],
            projects: vec![],
        },
        Snapshot {
            version: 1,
            groups: vec![group("a", Some("b")), group("b", Some("a"))],
            projects: vec![],
        },
        Snapshot {
            version: 1,
            groups: vec![group("duplicate", None), group("duplicate", None)],
            projects: vec![],
        },
        Snapshot {
            version: 1,
            groups: vec![],
            projects: vec![project("orphan", Some("missing"))],
        },
        Snapshot {
            version: 1,
            groups: vec![group("new", None)],
            projects: vec![invalid_environment],
        },
    ];
    for snapshot in snapshots {
        assert!(
            database
                .import_json(&serde_json::to_string(&snapshot).unwrap())
                .is_err()
        );
        assert_eq!(database.export_json().unwrap(), before);
    }
    for invalid in ["not-json", "{}", "[]"] {
        assert!(database.import_json(invalid).is_err());
        assert_eq!(database.export_json().unwrap(), before);
    }
}

#[test]
fn an_explicit_empty_snapshot_can_restore_an_empty_workspace() {
    let mut database = Database::open_in_memory().unwrap();
    database.create_group(&group("root", None)).unwrap();
    database
        .create_project(&project("entry", Some("root")))
        .unwrap();
    database
        .import_json(r#"{"version":1,"groups":[],"projects":[]}"#)
        .unwrap();
    assert!(database.list_groups().unwrap().is_empty());
    assert!(database.list_projects().unwrap().is_empty());
}
