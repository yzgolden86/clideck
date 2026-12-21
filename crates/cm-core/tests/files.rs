use std::{fs, path::Path};

use cm_core::{
    git_head::read_git_branch,
    settings::{AppPaths, AppSettings, OpenMode},
};

fn write_head(directory: &Path, contents: &str) {
    fs::create_dir_all(directory.join(".git")).unwrap();
    fs::write(directory.join(".git/HEAD"), contents).unwrap();
}

#[test]
fn normal_and_slash_branches_preserve_the_full_branch_name() {
    let directory = tempfile::tempdir().unwrap();
    for (contents, expected) in [
        ("ref: refs/heads/main\n", "main"),
        ("ref: refs/heads/feature/中文-ui\r\n", "feature/中文-ui"),
    ] {
        write_head(directory.path(), contents);
        assert_eq!(read_git_branch(directory.path()).as_deref(), Some(expected));
    }
}

#[test]
fn detached_sha1_and_sha256_heads_return_seven_hex_characters() {
    let directory = tempfile::tempdir().unwrap();
    for contents in [
        "abcdef0123456789abcdef0123456789abcdef01\n",
        "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789\n",
    ] {
        write_head(directory.path(), contents);
        assert_eq!(
            read_git_branch(directory.path()).as_deref(),
            Some("abcdef0")
        );
    }
}

#[test]
fn relative_worktree_gitdir_files_are_resolved_from_the_dotgit_parent() {
    let directory = tempfile::tempdir().unwrap();
    let worktree = directory.path().join("work tree");
    let metadata = directory.path().join("metadata/worktrees/client");
    fs::create_dir_all(&worktree).unwrap();
    fs::create_dir_all(&metadata).unwrap();
    fs::write(metadata.join("HEAD"), "ref: refs/heads/worktree/topic\n").unwrap();
    fs::write(
        worktree.join(".git"),
        "gitdir: ../metadata/worktrees/client\r\n",
    )
    .unwrap();
    assert_eq!(
        read_git_branch(&worktree).as_deref(),
        Some("worktree/topic")
    );
}

#[test]
fn absolute_gitdir_files_support_submodule_style_layouts() {
    let directory = tempfile::tempdir().unwrap();
    let project = directory.path().join("project");
    let metadata = directory.path().join("metadata");
    fs::create_dir_all(&project).unwrap();
    fs::create_dir_all(&metadata).unwrap();
    fs::write(metadata.join("HEAD"), "ref: refs/heads/submodule\n").unwrap();
    fs::write(
        project.join(".git"),
        format!("gitdir: {}\n", metadata.display()),
    )
    .unwrap();
    assert_eq!(read_git_branch(&project).as_deref(), Some("submodule"));
}

#[test]
fn ancestor_search_checks_at_most_five_directories_including_the_start() {
    let directory = tempfile::tempdir().unwrap();
    write_head(directory.path(), "ref: refs/heads/root\n");
    let fourth_child = directory.path().join("one/two/three/four");
    let fifth_child = fourth_child.join("five");
    fs::create_dir_all(&fifth_child).unwrap();
    assert_eq!(read_git_branch(&fourth_child).as_deref(), Some("root"));
    assert_eq!(read_git_branch(&fifth_child), None);
}

#[test]
fn broken_nested_repositories_do_not_display_a_parent_repository_branch() {
    let directory = tempfile::tempdir().unwrap();
    write_head(directory.path(), "ref: refs/heads/outer\n");
    let nested = directory.path().join("nested");
    write_head(&nested, "broken");
    assert_eq!(read_git_branch(&nested), None);
}

#[test]
fn invalid_or_unbounded_head_contents_are_rejected() {
    let directory = tempfile::tempdir().unwrap();
    for contents in [
        "",
        "ref: refs/heads/",
        "ref: refs/tags/v1",
        "not-a-commit",
        "1234567",
        "ref: refs/heads/a\nref: refs/heads/b",
    ] {
        write_head(directory.path(), contents);
        assert_eq!(read_git_branch(directory.path()), None, "{contents}");
    }
    write_head(
        directory.path(),
        &format!("ref: refs/heads/{}", "a".repeat(9000)),
    );
    assert_eq!(read_git_branch(directory.path()), None);
}

#[test]
fn malformed_or_missing_gitdir_targets_return_none() {
    let directory = tempfile::tempdir().unwrap();
    for contents in ["gitdir: ", "gitdir: missing", "other: metadata"] {
        fs::write(directory.path().join(".git"), contents).unwrap();
        assert_eq!(read_git_branch(directory.path()), None);
    }
    assert_eq!(read_git_branch(&directory.path().join("missing")), None);
}

#[test]
fn missing_settings_load_defaults_without_creating_user_files() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("settings.toml");
    let settings = AppSettings::load(&path).unwrap();
    assert_eq!(settings.theme, "dark");
    assert_eq!(settings.language, "zh-CN");
    assert_eq!(settings.default_shell, "");
    assert_eq!(settings.default_open_mode, OpenMode::Embedded);
    assert_eq!(settings.external_terminal, "wt");
    assert_eq!(settings.terminal_font_family, "Cascadia Mono");
    assert_eq!(settings.terminal_font_size, 14.0);
    assert_eq!(settings.terminal_line_height, 1.28);
    assert_eq!(settings.ui_font_family, "Microsoft YaHei UI");
    assert_eq!(settings.sidebar_width, 260.0);
    assert!(settings.show_git_branch);
    assert!(settings.taskbar_flash_on_notify);
    assert_eq!(settings.terminal_history_mode, "session");
    assert_eq!(settings.click_move_cursor, "click");
    assert!(!path.exists());
}

#[test]
fn settings_round_trip_all_fields_and_replace_existing_files() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("nested/settings.toml");
    let mut settings = AppSettings {
        theme: "light".into(),
        language: "en".into(),
        palette: "emerald-mist".into(),
        default_shell: "pwsh".into(),
        default_open_mode: OpenMode::External,
        external_terminal: "powershell".into(),
        terminal_font_family: "Consolas".into(),
        terminal_font_size: 16.0,
        terminal_line_height: 1.38,
        terminal_cursor_style: "beam".into(),
        terminal_color_scheme: "tokyo-night".into(),
        bg_enabled: true,
        bg_image_path: "demo.png".into(),
        bg_fill_workspace: true,
        bg_opacity: 0.45,
        bg_darken: 0.55,
        bg_fit: "contain".into(),
        enable_agent_hooks: true,
        taskbar_flash_on_notify: false,
        copy_on_select: false,
        right_click_action: "smart".into(),
        click_move_cursor: "alt-click".into(),
        terminal_history_mode: "project".into(),
        close_action: "minimize".into(),
        ui_font_family: "Segoe UI".into(),
        sidebar_width: 300.0,
        right_drawer_width: 340.0,
        right_preview_width: 520.0,
        auto_restore_workspace: true,
        cli_preset_order: vec!["codex".into(), "claude".into()],
        show_git_branch: false,
        herdr_group_mode: "agent".into(),
    };
    settings.save(&path).unwrap();
    assert_eq!(AppSettings::load(&path).unwrap(), settings);
    settings.terminal_font_size = 17.5;
    settings.save(&path).unwrap();
    assert_eq!(AppSettings::load(&path).unwrap(), settings);
    assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
}

#[test]
fn partial_older_settings_receive_new_field_defaults() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("settings.toml");
    fs::write(&path, "theme = 'light'\nterminal_font_size = 15.0\n").unwrap();
    let settings = AppSettings::load(&path).unwrap();
    assert_eq!(settings.theme, "light");
    assert_eq!(settings.terminal_font_size, 15.0);
    assert_eq!(settings.sidebar_width, 260.0);
    assert_eq!(settings.default_open_mode, OpenMode::Embedded);
    assert!(settings.taskbar_flash_on_notify);
    assert_eq!(settings.terminal_history_mode, "session");
    assert_eq!(settings.click_move_cursor, "click");
    assert_eq!(settings.herdr_group_mode, "project");
}

#[test]
fn malformed_settings_are_reported_without_overwriting_the_file() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("settings.toml");
    for contents in [
        "theme = [",
        "theme = 'invalid'",
        "default_open_mode = 'unknown'",
        "terminal_font_size = -2.0",
        "sidebar_width = nan",
        "external_terminal = 'unknown'",
    ] {
        fs::write(&path, contents).unwrap();
        assert!(AppSettings::load(&path).is_err(), "{contents}");
        assert_eq!(fs::read_to_string(&path).unwrap(), contents);
    }
}

#[test]
fn invalid_setting_updates_preserve_the_last_good_file() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("settings.toml");
    AppSettings::default().save(&path).unwrap();
    let previous = fs::read(&path).unwrap();
    for size in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        let settings = AppSettings {
            terminal_font_size: size,
            ..AppSettings::default()
        };
        assert!(settings.save(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), previous);
    }
}

#[test]
fn failed_atomic_replacement_cleans_up_its_temporary_file() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("settings.toml");
    fs::create_dir(&path).unwrap();
    assert!(AppSettings::default().save(&path).is_err());
    assert!(path.is_dir());
    assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
}

#[test]
fn explicit_portable_directory_controls_database_and_settings_paths() {
    let directory = tempfile::tempdir().unwrap();
    let paths = AppPaths::resolve(Some(directory.path())).unwrap();
    assert_eq!(paths.data_dir, directory.path());
    assert_eq!(paths.database_path(), directory.path().join("clideck.db"));
    fs::write(directory.path().join("cli-manager-v2.db"), []).unwrap();
    assert_eq!(
        paths.database_path(),
        directory.path().join("cli-manager-v2.db")
    );
    assert_eq!(
        paths.settings_path(),
        directory.path().join("settings.toml")
    );
    assert!(AppPaths::resolve(Some(Path::new(""))).is_err());
}
