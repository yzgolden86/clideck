use std::{
    collections::{BTreeMap, HashSet},
    fs,
};

use cm_core::{
    health::check_paths_exist,
    model::{
        Group, PathMode, Project, ProjectFilter, TreeNode, build_project_tree,
        resolve_effective_path,
    },
    presets::find_preset,
};

fn group(id: &str, parent: Option<&str>) -> Group {
    Group {
        id: id.into(),
        name: id.into(),
        parent_id: parent.map(str::to_owned),
        ..Group::default()
    }
}

fn project(id: &str, parent: Option<&str>) -> Project {
    Project {
        id: id.into(),
        name: id.into(),
        group_id: parent.map(str::to_owned),
        ..Project::default()
    }
}

fn visible_project_ids(nodes: &[TreeNode]) -> Vec<String> {
    let mut identifiers = Vec::new();
    for node in nodes {
        match node {
            TreeNode::Project { project } => identifiers.push(project.id.clone()),
            TreeNode::Group { children, .. } => identifiers.extend(visible_project_ids(children)),
        }
    }
    identifiers
}

#[test]
fn new_records_have_independent_ids_and_utc_creation_times() {
    let first = Group::new("Tools");
    let second = Group::new("Tools");
    let entry = Project::new("Compiler", "C:/code");
    assert_ne!(first.id, second.id);
    assert!(uuid::Uuid::parse_str(&first.id).is_ok());
    assert!(uuid::Uuid::parse_str(&entry.id).is_ok());
    assert!(chrono::DateTime::parse_from_rfc3339(&first.created_at).is_ok());
    assert!(chrono::DateTime::parse_from_rfc3339(&entry.created_at).is_ok());
    assert_eq!(entry.created_at, entry.updated_at);
    assert_eq!(entry.env_vars, "{}");
}

#[test]
fn environment_json_preserves_string_values_and_stable_key_order() {
    let entry = Project {
        env_vars: r#"{"Z":"中文 value","A":"quoted \"value\""}"#.into(),
        ..Project::default()
    };
    assert_eq!(
        entry.parse_env_vars().unwrap(),
        BTreeMap::from([
            ("A".into(), "quoted \"value\"".into()),
            ("Z".into(), "中文 value".into()),
        ])
    );
}

#[test]
fn blank_environment_and_empty_object_are_allowed() {
    for source in ["", "  ", "{}"] {
        let entry = Project {
            env_vars: source.into(),
            ..Project::default()
        };
        assert!(entry.parse_env_vars().unwrap().is_empty());
    }
}

#[test]
fn invalid_environment_shapes_do_not_reach_process_launch() {
    for source in [
        "[]",
        "null",
        "true",
        "42",
        r#"{"A":3}"#,
        r#"{"A":{}}"#,
        "{broken}",
    ] {
        let entry = Project {
            env_vars: source.into(),
            ..Project::default()
        };
        assert!(entry.parse_env_vars().is_err(), "accepted {source}");
    }
}

#[test]
fn startup_override_wins_and_cli_arguments_are_preserved() {
    let mut entry = Project {
        cli_tool: "claude".into(),
        cli_args: " --dangerously-skip-permissions --name \"a b\" ".into(),
        ..Project::default()
    };
    assert_eq!(
        entry.build_effective_startup_cmd().as_deref(),
        Some("claude --dangerously-skip-permissions --name \"a b\"")
    );
    entry.startup_cmd = "  custom --run  ".into();
    assert_eq!(
        entry.build_effective_startup_cmd().as_deref(),
        Some("custom --run")
    );
    entry.startup_cmd = " ".into();
    entry.cli_tool.clear();
    assert_eq!(entry.build_effective_startup_cmd(), None);
}

#[test]
fn codex_launches_automatically_include_no_daemon_without_duplicating() {
    let mut entry = Project {
        cli_tool: "codex".into(),
        ..Project::default()
    };
    assert_eq!(
        entry.build_effective_startup_cmd().as_deref(),
        Some("codex --no-daemon")
    );

    entry.cli_args = "resume 01a25163-d062-7c50-95c1-94733472640e".into();
    assert_eq!(
        entry.build_effective_startup_cmd().as_deref(),
        Some("codex --no-daemon resume 01a25163-d062-7c50-95c1-94733472640e")
    );

    entry.cli_args = "--no-daemon resume 01a25163".into();
    assert_eq!(
        entry.build_effective_startup_cmd().as_deref(),
        Some("codex --no-daemon resume 01a25163")
    );

    entry.cli_args.clear();
    entry.startup_cmd = r#""C:\Tools\codex.cmd" resume --last"#.into();
    assert_eq!(
        entry.build_effective_startup_cmd().as_deref(),
        Some(r#""C:\Tools\codex.cmd" --no-daemon resume --last"#)
    );

    entry.startup_cmd = "codex app-server daemon status".into();
    assert_eq!(
        entry.build_effective_startup_cmd().as_deref(),
        Some("codex app-server daemon status")
    );

    entry.startup_cmd = "codex --remote ws://127.0.0.1:8080".into();
    assert_eq!(
        entry.build_effective_startup_cmd().as_deref(),
        Some("codex --remote ws://127.0.0.1:8080")
    );
}

#[test]
fn custom_paths_bypass_group_bindings() {
    let mut parent = group("root", None);
    parent.bound_path = "C:/inherited".into();
    let entry = Project {
        path: "D:/custom".into(),
        group_id: Some(parent.id.clone()),
        ..Project::default()
    };
    assert_eq!(resolve_effective_path(&entry, &[parent]), "D:/custom");
}

#[test]
fn inherited_paths_select_the_nearest_bound_ancestor() {
    let mut root = group("root", None);
    root.bound_path = "C:/root".into();
    let mut child = group("child", Some("root"));
    let leaf = group("leaf", Some("child"));
    let entry = Project {
        path_mode: PathMode::Inherit,
        path: "D:/fallback".into(),
        group_id: Some("leaf".into()),
        ..Project::default()
    };
    assert_eq!(
        resolve_effective_path(&entry, &[root.clone(), child.clone(), leaf.clone()]),
        "C:/root"
    );
    child.bound_path = "D:/nearest".into();
    assert_eq!(
        resolve_effective_path(&entry, &[root, child, leaf]),
        "D:/nearest"
    );
}

#[test]
fn missing_or_cyclic_ancestors_fall_back_without_hanging() {
    let entry = Project {
        path_mode: PathMode::Inherit,
        path: "D:/fallback".into(),
        group_id: Some("first".into()),
        ..Project::default()
    };
    assert_eq!(resolve_effective_path(&entry, &[]), "D:/fallback");
    assert_eq!(
        resolve_effective_path(
            &entry,
            &[
                group("first", Some("second")),
                group("second", Some("first"))
            ]
        ),
        "D:/fallback"
    );
}

#[test]
fn tree_keeps_ancestors_and_counts_only_visible_projects() {
    let groups = [
        group("root", None),
        group("child", Some("root")),
        group("empty", None),
    ];
    let projects = [
        project("Wanted", Some("child")),
        project("other", Some("root")),
    ];
    let nodes = build_project_tree(
        &groups,
        &projects,
        "wanted",
        ProjectFilter::All,
        &HashSet::new(),
    );
    assert_eq!(visible_project_ids(&nodes), ["Wanted"]);
    assert_eq!(nodes.len(), 1);
    let TreeNode::Group {
        group,
        children,
        project_count,
    } = &nodes[0]
    else {
        panic!("ancestor group missing")
    };
    assert_eq!(group.id, "root");
    assert_eq!(*project_count, 1);
    assert!(matches!(
        &children[0],
        TreeNode::Group {
            project_count: 1,
            ..
        }
    ));
}

#[test]
fn tree_matches_cli_effective_path_and_ancestor_group_case_insensitively() {
    let mut parent = group("root", None);
    parent.name = "开发 TEAM".into();
    parent.bound_path = "C:/Workspace/Ångström".into();
    let mut entry = project("service", Some("root"));
    entry.cli_tool = "CoDeX".into();
    entry.path_mode = PathMode::Inherit;
    for query in ["codex", "WORKSPACE", "ångström", "team", "开发", "SERVICE"] {
        assert_eq!(
            visible_project_ids(&build_project_tree(
                &[parent.clone()],
                &[entry.clone()],
                query,
                ProjectFilter::All,
                &HashSet::new()
            )),
            ["service"],
            "query {query}"
        );
    }
}

#[test]
fn group_search_includes_descendants_but_still_respects_pinned_filter() {
    let groups = [group("Team", None), group("child", Some("Team"))];
    let mut pinned = project("pin", Some("child"));
    pinned.pinned = true;
    let entries = [pinned, project("unpin", Some("child"))];
    let nodes = build_project_tree(
        &groups,
        &entries,
        "TEAM",
        ProjectFilter::Pinned,
        &HashSet::new(),
    );
    assert_eq!(visible_project_ids(&nodes), ["pin"]);
}

#[test]
fn open_filter_does_not_treat_pinned_projects_as_running() {
    let groups = [group("root", None)];
    let mut pinned = project("pinned", Some("root"));
    pinned.pinned = true;
    let entries = [pinned, project("running", Some("root"))];
    let open = HashSet::from(["running".into()]);
    assert_eq!(
        visible_project_ids(&build_project_tree(
            &groups,
            &entries,
            "",
            ProjectFilter::Open,
            &open
        )),
        ["running"]
    );
    assert_eq!(
        visible_project_ids(&build_project_tree(
            &groups,
            &entries,
            "",
            ProjectFilter::Pinned,
            &open
        )),
        ["pinned"]
    );
}

#[test]
fn all_view_keeps_empty_groups_while_search_and_active_filters_hide_them() {
    let groups = [group("empty", None)];
    assert_eq!(
        build_project_tree(&groups, &[], "", ProjectFilter::All, &HashSet::new()).len(),
        1
    );
    assert!(
        build_project_tree(&groups, &[], "empty", ProjectFilter::All, &HashSet::new()).is_empty()
    );
    assert!(build_project_tree(&groups, &[], "", ProjectFilter::Open, &HashSet::new()).is_empty());
}

#[test]
fn mixed_siblings_sort_by_order_then_unicode_lowercase_name() {
    let mut parent = group("Zulu", None);
    parent.sort_order = 0;
    let mut first = project("beta", None);
    first.sort_order = -1;
    let mut last = project("alpha", None);
    last.sort_order = 0;
    let nodes = build_project_tree(
        &[parent],
        &[first, last],
        "",
        ProjectFilter::All,
        &HashSet::new(),
    );
    let names: Vec<&str> = nodes
        .iter()
        .map(|node| match node {
            TreeNode::Group { group, .. } => group.name.as_str(),
            TreeNode::Project { project } => project.name.as_str(),
        })
        .collect();
    assert_eq!(names, ["beta", "alpha", "Zulu"]);
}

#[test]
fn orphaned_projects_and_cyclic_groups_remain_reachable_once() {
    let groups = [
        group("first", Some("second")),
        group("second", Some("first")),
    ];
    let projects = [
        project("orphan", Some("missing")),
        project("cyclic", Some("second")),
    ];
    let mut identifiers = visible_project_ids(&build_project_tree(
        &groups,
        &projects,
        "",
        ProjectFilter::All,
        &HashSet::new(),
    ));
    identifiers.sort();
    assert_eq!(identifiers, ["cyclic", "orphan"]);
}

#[test]
fn model_serialization_preserves_path_mode_and_all_project_fields() {
    let mut entry = Project::new("终端", "C:/work");
    entry.path_mode = PathMode::Inherit;
    entry.pinned = true;
    let json = serde_json::to_string(&entry).unwrap();
    let decoded: Project = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded, entry);
    assert_eq!(
        serde_json::to_string(&PathMode::Inherit).unwrap(),
        "\"inherit\""
    );
    assert!(serde_json::from_str::<Project>(r#"{"name":"missing id"}"#).is_err());
}

#[test]
fn presets_resolve_all_requested_tools_without_external_assets() {
    for command in [
        "",
        "claude",
        "codex",
        "agy",
        "codebuddy",
        "hermes",
        "opencode",
        "kimi",
        "qwen",
        "pi",
        "copilot",
        "grok",
        "dsh-tui",
    ] {
        let preset = find_preset(command).unwrap_or_else(|| panic!("missing preset {command}"));
        assert_eq!(preset.command, command);
        assert!(!preset.label.is_empty());
        assert!(!preset.badge.is_empty());
    }
}

#[test]
fn preset_matching_accepts_windows_shims_paths_and_legacy_deepseek_id() {
    for command in [
        "codex.cmd",
        " CODEX.EXE ",
        "C:\\tools\\codex.cmd",
        "\"C:\\Program Files\\codex.cmd\" --help",
    ] {
        assert_eq!(
            find_preset(command).map(|preset| preset.id),
            Some("codex"),
            "{command}"
        );
    }
    assert_eq!(
        find_preset("deepseek-harness").map(|preset| preset.command),
        Some("dsh-tui")
    );
    for alias in ["codebuddy-code", "workbuddy", "workbuddy-code"] {
        assert_eq!(
            find_preset(alias).map(|preset| preset.id),
            Some("codebuddy")
        );
    }
    assert_eq!(
        find_preset("hermes-agent").map(|preset| preset.id),
        Some("hermes")
    );
    assert!(find_preset("gemini").is_none());
    assert!(find_preset("gemini-cli").is_none());
    assert!(find_preset("not-codex.cmd").is_none());
    assert!(find_preset("custom-tool").is_none());
}

#[test]
fn path_health_retains_input_order_and_rejects_empty_paths() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("配置.txt");
    fs::write(&file, "test").unwrap();
    let paths = [
        directory.path().to_string_lossy().into_owned(),
        "".into(),
        file.to_string_lossy().into_owned(),
        directory
            .path()
            .join("missing")
            .to_string_lossy()
            .into_owned(),
    ];
    assert_eq!(check_paths_exist(&paths), [true, false, true, false]);
}

#[test]
fn linked_dirs_append_add_dir_for_supported_clis_only() {
    let mut claude = Project::new("Paper", "E:/Dev/paper");
    claude.cli_tool = "claude".into();
    claude.linked_dirs = vec!["E:/Refs/data".into(), "E:/My Docs/notes".into()];
    assert_eq!(
        claude.build_effective_startup_cmd().as_deref(),
        Some("claude --add-dir 'E:/Refs/data' --add-dir 'E:/My Docs/notes'")
    );

    let mut codex = Project::new("Code", "E:/Dev/app");
    codex.cli_tool = "codex".into();
    codex.linked_dirs = vec!["E:/Shared".into()];
    assert_eq!(
        codex.build_effective_startup_cmd().as_deref(),
        Some("codex --no-daemon --sandbox workspace-write --add-dir 'E:/Shared'")
    );

    let mut codex_custom_sandbox = Project::new("CodeDanger", "E:/Dev/app");
    codex_custom_sandbox.cli_tool = "codex".into();
    codex_custom_sandbox.cli_args = "--sandbox danger-full-access".into();
    codex_custom_sandbox.linked_dirs = vec!["E:/Shared".into()];
    assert_eq!(
        codex_custom_sandbox.build_effective_startup_cmd().as_deref(),
        Some("codex --no-daemon --sandbox danger-full-access --add-dir 'E:/Shared'")
    );

    let mut workbuddy = Project::new("WB", "E:/Dev/app");
    workbuddy.cli_tool = "codebuddy".into();
    workbuddy.linked_dirs = vec!["E:/Shared".into()];
    assert_eq!(
        workbuddy.build_effective_startup_cmd().as_deref(),
        Some("codebuddy --add-dir 'E:/Shared'")
    );

    let mut opencode = Project::new("Open", "E:/Dev/app");
    opencode.cli_tool = "opencode".into();
    opencode.linked_dirs = vec!["E:/Shared".into()];
    assert_eq!(
        opencode.build_effective_startup_cmd().as_deref(),
        Some("opencode")
    );

    // Codex CLI 0.178+ rejects `--add-dir` during `resume` / `fork` because the
    // existing session already tracks its own workspace roots.
    let mut codex_resume = Project::new("CoralKG", "E:/Dev/research/coral kg");
    codex_resume.cli_tool = "codex".into();
    codex_resume.cli_args = "resume 01a2c26e-d085-7191-bdb0-9a0b02d168ad".into();
    codex_resume.linked_dirs = vec![
        "E:/Dev/research/coral".into(),
        "E:/Dev/research/bleaching".into(),
    ];
    assert_eq!(
        codex_resume.build_effective_startup_cmd().as_deref(),
        Some("codex --no-daemon resume 01a2c26e-d085-7191-bdb0-9a0b02d168ad")
    );

    let mut codex_fork_with_model = Project::new("CoralFork", "E:/Dev/research/coral kg");
    codex_fork_with_model.cli_tool = "codex".into();
    codex_fork_with_model.cli_args = "-m gpt-6.3-astra fork 01a2c26e-d085-7191-bdb0-9a0b02d168ad".into();
    codex_fork_with_model.linked_dirs = vec!["E:/Dev/research/coral".into()];
    assert_eq!(
        codex_fork_with_model.build_effective_startup_cmd().as_deref(),
        Some("codex --no-daemon -m gpt-6.3-astra fork 01a2c26e-d085-7191-bdb0-9a0b02d168ad")
    );

    // Claude Code `--resume` still accepts `--add-dir`.
    let mut claude_resume = Project::new("PaperResume", "E:/Dev/paper");
    claude_resume.cli_tool = "claude".into();
    claude_resume.cli_args = "--resume 1b36db5c-392c-4ce6-9904-9c37a5f0f5d4".into();
    claude_resume.linked_dirs = vec!["E:/Refs/data".into()];
    assert_eq!(
        claude_resume.build_effective_startup_cmd().as_deref(),
        Some("claude --resume 1b36db5c-392c-4ce6-9904-9c37a5f0f5d4 --add-dir 'E:/Refs/data'")
    );
}
