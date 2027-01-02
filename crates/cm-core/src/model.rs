//! Domain models for groups, projects, settings, and the project tree (M1).

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PathMode {
    #[default]
    Custom,
    Inherit,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub parent_id: Option<String>,
    #[serde(default)]
    pub sort_order: i64,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub bound_path: String,
    #[serde(default)]
    pub collapsed: bool,
    #[serde(default)]
    pub created_at: String,
}

impl Group {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            name: name.into(),
            created_at: timestamp(),
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub path_mode: PathMode,
    #[serde(default)]
    pub group_id: Option<String>,
    #[serde(default)]
    pub sort_order: i64,
    #[serde(default)]
    pub cli_tool: String,
    #[serde(default)]
    pub cli_args: String,
    #[serde(default)]
    pub startup_cmd: String,
    #[serde(default)]
    pub shell: String,
    #[serde(default)]
    pub env_vars: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub use_herdr: bool,
    #[serde(default)]
    pub linked_dirs: Vec<String>,
    #[serde(default)]
    pub mount_linked_dirs: bool,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
}

impl Project {
    pub fn new(name: impl Into<String>, path: impl Into<String>) -> Self {
        let created_at = timestamp();
        Self {
            id: Uuid::new_v4().to_string(),
            name: name.into(),
            path: path.into(),
            env_vars: "{}".into(),
            updated_at: created_at.clone(),
            created_at,
            ..Self::default()
        }
    }

    pub fn parse_env_vars(&self) -> std::result::Result<BTreeMap<String, String>, String> {
        validate_linked_dirs(&self.linked_dirs)?;
        if self.env_vars.trim().is_empty() {
            return Ok(BTreeMap::new());
        }
        let values: serde_json::Value = serde_json::from_str(&self.env_vars).map_err(|error| {
            format!("environment variables must be a JSON object with string values: {error}")
        })?;
        let serde_json::Value::Object(values) = values else {
            return Err("environment variables must be a JSON object with string values".into());
        };
        let mut parsed = BTreeMap::new();
        let mut normalized = HashSet::new();
        for (key, value) in values {
            let Some(value) = value.as_str() else {
                return Err(format!("environment variable {key:?} must have a string value"));
            };
            if key.trim().is_empty() || key.contains(['=', '\0']) {
                return Err(format!("invalid environment variable name: {key:?}"));
            }
            #[cfg(windows)]
            let key_identity = key.to_ascii_lowercase();
            #[cfg(not(windows))]
            let key_identity = key.clone();
            if !normalized.insert(key_identity) {
                return Err(format!("duplicate environment variable name: {key:?}"));
            }
            parsed.insert(key, value.to_owned());
        }
        Ok(parsed)
    }

    pub fn build_effective_startup_cmd(&self) -> Option<String> {
        self.build_effective_startup_cmd_for_shell(&self.shell)
    }

    pub fn build_effective_startup_cmd_for_shell(&self, shell_key: &str) -> Option<String> {
        let override_command = self.startup_cmd.trim();
        let raw = if !override_command.is_empty() {
            override_command.to_owned()
        } else {
            let command = self.cli_tool.trim();
            if command.is_empty() {
                return None;
            }
            let arguments = self.cli_args.trim();
            if arguments.is_empty() {
                command.to_owned()
            } else {
                format!("{command} {arguments}")
            }
        };
        let with_codex = ensure_codex_no_daemon(raw);
        Some(append_add_dir_flags(with_codex, &self.linked_dirs, shell_key))
    }
}

fn validate_linked_dirs(linked_dirs: &[String]) -> std::result::Result<(), String> {
    if linked_dirs.iter().any(|path| path.chars().any(char::is_control)) {
        return Err("linked directory paths cannot contain control characters".into());
    }
    Ok(())
}

/// Automatically appends `--add-dir "<dir>"` for AI CLIs that natively support
/// additional workspace directories (Claude Code, Codex CLI, Antigravity CLI).
///
/// For Codex CLI, `--add-dir` requires at least `workspace-write` sandbox permissions;
/// when no explicit sandbox flag is provided by the user, we automatically add
/// `--sandbox workspace-write` so Codex accepts the linked directories without error.
fn append_add_dir_flags(cmd: String, linked_dirs: &[String], shell_key: &str) -> String {
    let valid_dirs: Vec<&str> = linked_dirs
        .iter()
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if valid_dirs.is_empty() {
        return cmd;
    }
    let trimmed = cmd.trim();
    if trimmed.is_empty() || contains_composite_operator(trimmed) {
        return cmd;
    }
    let head_unquoted = if let Some(after_quote) = trimmed.strip_prefix('"') {
        match after_quote.find('"') {
            Some(close_idx) => &after_quote[..close_idx],
            None => return cmd,
        }
    } else {
        match trimmed.find(char::is_whitespace) {
            Some(space_idx) => &trimmed[..space_idx],
            None => trimmed,
        }
    };
    let Some(preset) = crate::presets::find_preset(head_unquoted) else {
        return cmd;
    };
    if has_noninteractive_subcommand(trimmed, head_unquoted) {
        return cmd;
    }
    if !matches!(preset.id, "claude" | "codex" | "agy" | "codebuddy") {
        return cmd;
    }
    if preset.id == "codex" && has_codex_resume_or_fork_subcommand(trimmed) {
        return cmd;
    }
    let mut out = cmd;
    if preset.id == "codex" {
        let has_sandbox_flag = out.split_whitespace().any(|tok| {
            matches!(
                tok,
                "-s" | "--sandbox" | "--full-auto" | "--yolo" | "--dangerously-bypass-approvals-and-sandbox"
            ) || tok.starts_with("--sandbox=")
                || tok.starts_with("-s=")
        });
        if !has_sandbox_flag {
            out.push_str(" --sandbox workspace-write");
        }
    }
    let shell = shell_key.to_ascii_lowercase();
    for cleaned in valid_dirs {
        let argument = if shell.is_empty()
            || shell.contains("powershell")
            || shell == "pwsh"
            || shell.ends_with("pwsh.exe")
        {
            format!("'{}'", cleaned.replace('\'', "''"))
        } else if shell.contains("gitbash") || shell.ends_with("bash.exe") || shell == "bash" {
            format!("'{}'", cleaned.replace('\'', "'\\''"))
        } else if shell == "wsl" || shell.ends_with("wsl.exe") {
            let path = windows_path_to_wsl(cleaned).unwrap_or_else(|| cleaned.to_owned());
            format!("'{}'", path.replace('\'', "'\\''"))
        } else if shell == "cmd" || shell.ends_with("cmd.exe") {
            let Some(value) = escape_cmd_argument(cleaned) else { continue; };
            value
        } else {
            format!("\"{}\"", cleaned.replace('"', "\\\""))
        };
        out.push_str(" --add-dir ");
        out.push_str(&argument);
    }
    out
}

fn contains_composite_operator(command: &str) -> bool {
    ["&&", "||", ";", "|", ">", "<"]
        .iter()
        .any(|operator| command.contains(operator))
}

fn has_noninteractive_subcommand(command: &str, _executable: &str) -> bool {
    let rest = if let Some(quoted) = command.strip_prefix('"') {
        quoted.split_once('"').map_or("", |(_, rest)| rest.trim_start())
    } else {
        command
            .find(char::is_whitespace)
            .map_or("", |index| command[index..].trim_start())
    };
    let tokens: Vec<&str> = rest.split_whitespace().collect();
    if tokens.iter().any(|token| matches!(*token, "--help" | "-h" | "--version" | "-V")) {
        return true;
    }
    let Some(first) = tokens.iter().find(|token| !token.starts_with('-')) else { return false; };
    matches!(first.trim_matches(['\'', '"']).to_ascii_lowercase().as_str(), "login" | "doctor" | "mcp" | "help")
}

fn has_codex_resume_or_fork_subcommand(command: &str) -> bool {
    let rest = if let Some(quoted) = command.strip_prefix('"') {
        quoted.split_once('"').map_or("", |(_, rest)| rest.trim_start())
    } else {
        command
            .find(char::is_whitespace)
            .map_or("", |index| command[index..].trim_start())
    };
    let mut tokens = rest.split_whitespace().peekable();
    while let Some(token) = tokens.next() {
        if token == "--" {
            return false;
        }
        if matches!(
            token,
            "-c" | "--config"
                | "-m"
                | "--model"
                | "-p"
                | "--profile"
                | "-s"
                | "--sandbox"
                | "-C"
                | "--cd"
                | "-a"
                | "--ask-for-approval"
                | "--add-dir"
                | "--enable"
                | "--disable"
                | "--remote"
                | "--remote-auth-token-env"
                | "--local-provider"
                | "-i"
                | "--image"
        ) {
            let _ = tokens.next();
            continue;
        }
        if token.starts_with('-') {
            continue;
        }
        return matches!(token.to_ascii_lowercase().as_str(), "resume" | "fork");
    }
    false
}

fn escape_cmd_argument(value: &str) -> Option<String> {
    if value.contains(['"', '\r', '\n', '\0']) {
        return None;
    }
    let mut escaped = String::from("\"");
    for character in value.chars() {
        match character {
            '%' => escaped.push_str("%%"),
            '!' | '^' | '&' | '|' | '<' | '>' => {
                escaped.push('^');
                escaped.push(character);
            }
            other => escaped.push(other),
        }
    }
    escaped.push('"');
    Some(escaped)
}

/// Automatically inserts `--no-daemon` for interactive Codex CLI launches so updated
/// `config.toml` / Magpie model configurations take effect immediately without reusing
/// a stale shared background daemon.
pub fn ensure_codex_no_daemon(cmd: String) -> String {
    let trimmed = cmd.trim();
    if trimmed.is_empty() {
        return cmd;
    }
    let (head_end, head_unquoted) = if let Some(after_quote) = trimmed.strip_prefix('"') {
        match after_quote.find('"') {
            Some(close_idx) => (close_idx + 2, &after_quote[..close_idx]),
            None => return cmd,
        }
    } else {
        match trimmed.find(char::is_whitespace) {
            Some(space_idx) => (space_idx, &trimmed[..space_idx]),
            None => (trimmed.len(), trimmed),
        }
    };
    if !crate::presets::find_preset(head_unquoted).is_some_and(|p| p.id == "codex") {
        return cmd;
    }

    let head = &trimmed[..head_end];
    let rest = trimmed[head_end..].trim_start();
    if rest.is_empty() {
        return format!("{head} --no-daemon");
    }

    let tokens: Vec<&str> = rest.split_whitespace().collect();
    let mut first_subcommand: Option<&str> = None;
    let mut skip_value = false;
    for token in tokens {
        if skip_value {
            skip_value = false;
            continue;
        }
        if token.eq_ignore_ascii_case("--no-daemon")
            || token.eq_ignore_ascii_case("--remote")
            || token.starts_with("--remote=")
            || matches!(token, "-h" | "--help" | "-V" | "--version")
        {
            return cmd;
        }
        if matches!(token, "-m" | "--model" | "-p" | "--profile" | "-c" | "--config" | "-C" | "--cd" | "-s" | "--sandbox" | "-a") {
            skip_value = true;
            continue;
        }
        if first_subcommand.is_none() && !token.starts_with('-') {
            first_subcommand = Some(token);
        }
    }
    if let Some(sub) = first_subcommand {
        if matches!(
            sub.to_ascii_lowercase().as_str(),
            "app-server"
                | "remote-control"
                | "login"
                | "logout"
                | "update"
                | "doctor"
                | "mcp"
                | "plugin"
                | "completion"
                | "sandbox"
                | "debug"
                | "help"
                | "app"
                | "exec-server"
                | "features"
                | "archive"
                | "unarchive"
                | "delete"
                | "queue"
                | "migrate-rollouts"
                | "migrate-nfs-db"
        ) {
            return cmd;
        }
    }
    format!("{head} --no-daemon {rest}")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TreeNode {
    Group {
        group: Group,
        children: Vec<TreeNode>,
        project_count: usize,
    },
    Project {
        project: Project,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ProjectFilter {
    #[default]
    All,
    Open,
    Pinned,
}

pub fn now_timestamp() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

pub(crate) fn timestamp() -> String {
    now_timestamp()
}

fn windows_path_to_wsl(path: &str) -> Option<String> {
    let path = path.trim();
    let bytes = path.as_bytes();
    if bytes.len() < 3 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' {
        return None;
    }
    let rest = path[2..].replace('\\', "/");
    if !rest.starts_with('/') {
        return None;
    }
    let tail = rest.trim_start_matches('/');
    let drive = path[..1].to_ascii_lowercase();
    Some(if tail.is_empty() { format!("/mnt/{drive}") } else { format!("/mnt/{drive}/{tail}") })
}

pub fn resolve_effective_path(project: &Project, groups: &[Group]) -> String {
    if project.path_mode == PathMode::Inherit {
        let by_id: HashMap<&str, &Group> = groups
            .iter()
            .map(|group| (group.id.as_str(), group))
            .collect();
        let mut current_id = project.group_id.as_deref();
        let mut visited = HashSet::new();
        while let Some(group_id) = current_id {
            if !visited.insert(group_id) {
                break;
            }
            let Some(group) = by_id.get(group_id) else {
                break;
            };
            if !group.bound_path.trim().is_empty() {
                return group.bound_path.clone();
            }
            current_id = group.parent_id.as_deref();
        }
    }
    project.path.clone()
}

pub fn build_project_tree(
    groups: &[Group],
    projects: &[Project],
    search_query: &str,
    filter: ProjectFilter,
    open_project_ids: &HashSet<String>,
) -> Vec<TreeNode> {
    let query = search_query.trim().to_lowercase();
    let by_id: BTreeMap<String, &Group> = groups
        .iter()
        .map(|group| (group.id.clone(), group))
        .collect();
    let mut group_children: BTreeMap<Option<String>, Vec<String>> = BTreeMap::new();
    let mut project_children: HashMap<Option<String>, Vec<TreeNode>> = HashMap::new();

    for group in by_id.values() {
        let parent_id = group
            .parent_id
            .as_ref()
            .filter(|parent| by_id.contains_key(*parent))
            .cloned();
        group_children
            .entry(parent_id)
            .or_default()
            .push(group.id.clone());
    }

    for project in projects {
        let visible = match filter {
            ProjectFilter::All => true,
            ProjectFilter::Open => open_project_ids.contains(&project.id),
            ProjectFilter::Pinned => project.pinned,
        };
        if !visible || !matches_query(project, groups, &by_id, &query) {
            continue;
        }
        let parent_id = project
            .group_id
            .as_ref()
            .filter(|parent| by_id.contains_key(*parent))
            .cloned();
        project_children
            .entry(parent_id)
            .or_default()
            .push(TreeNode::Project {
                project: project.clone(),
            });
    }

    let hide_empty = !query.is_empty() || filter != ProjectFilter::All;
    let mut visited = HashSet::new();
    let mut roots = project_children.remove(&None).unwrap_or_default();
    let initial_roots = group_children.get(&None).cloned().unwrap_or_default();
    for group_id in initial_roots.iter().chain(by_id.keys()) {
        if let Some(node) = assemble_group(
            group_id,
            &by_id,
            &group_children,
            &mut project_children,
            &mut visited,
            hide_empty,
        ) {
            roots.push(node);
        }
    }
    sort_nodes(&mut roots);
    roots
}

fn matches_query(
    project: &Project,
    groups: &[Group],
    by_id: &BTreeMap<String, &Group>,
    query: &str,
) -> bool {
    if query.is_empty()
        || project.name.to_lowercase().contains(query)
        || project.cli_tool.to_lowercase().contains(query)
        || resolve_effective_path(project, groups)
            .to_lowercase()
            .contains(query)
    {
        return true;
    }
    let mut current_id = project.group_id.as_ref();
    let mut visited = HashSet::new();
    while let Some(group_id) = current_id {
        if !visited.insert(group_id) {
            break;
        }
        let Some(group) = by_id.get(group_id) else {
            break;
        };
        if group.name.to_lowercase().contains(query) {
            return true;
        }
        current_id = group.parent_id.as_ref();
    }
    false
}

fn assemble_group(
    group_id: &str,
    groups: &BTreeMap<String, &Group>,
    group_children: &BTreeMap<Option<String>, Vec<String>>,
    project_children: &mut HashMap<Option<String>, Vec<TreeNode>>,
    visited: &mut HashSet<String>,
    hide_empty: bool,
) -> Option<TreeNode> {
    if !visited.insert(group_id.to_owned()) {
        return None;
    }
    let group = groups.get(group_id)?;
    let key = Some(group_id.to_owned());
    let mut children = project_children.remove(&key).unwrap_or_default();
    if let Some(child_ids) = group_children.get(&key) {
        for child_id in child_ids {
            if let Some(node) = assemble_group(
                child_id,
                groups,
                group_children,
                project_children,
                visited,
                hide_empty,
            ) {
                children.push(node);
            }
        }
    }
    let project_count = children
        .iter()
        .map(|node| match node {
            TreeNode::Project { .. } => 1,
            TreeNode::Group { project_count, .. } => *project_count,
        })
        .sum();
    if hide_empty && project_count == 0 {
        return None;
    }
    sort_nodes(&mut children);
    Some(TreeNode::Group {
        group: (*group).clone(),
        children,
        project_count,
    })
}

fn sort_nodes(nodes: &mut [TreeNode]) {
    nodes.sort_by_cached_key(|node| match node {
        TreeNode::Group { group, .. } => (
            group.sort_order,
            group.name.to_lowercase(),
            group.id.clone(),
        ),
        TreeNode::Project { project } => (
            project.sort_order,
            project.name.to_lowercase(),
            project.id.clone(),
        ),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_env_names_and_linked_directory_controls() {
        let mut project = Project::new("demo", "C:/demo");
        project.env_vars = r#"{"":"value"}"#.into();
        assert!(project.parse_env_vars().is_err());
        project.env_vars = r#"{"BAD=KEY":"value"}"#.into();
        assert!(project.parse_env_vars().is_err());
        project.env_vars = "{}".into();
        project.linked_dirs = vec!["C:/bad\npath".into()];
        assert!(project.parse_env_vars().is_err());
    }

    #[test]
    fn appends_add_dir_with_shell_specific_quoting_and_wsl_conversion() {
        let mut project = Project::new("demo", "C:/demo");
        project.cli_tool = "claude".into();
        project.linked_dirs = vec![r"C:\work\a'b".into()];
        assert_eq!(
            project.build_effective_startup_cmd_for_shell("pwsh").unwrap(),
            "claude --add-dir 'C:\\work\\a''b'"
        );
        assert_eq!(
            project.build_effective_startup_cmd_for_shell("gitbash").unwrap(),
            "claude --add-dir 'C:\\work\\a'\\''b'"
        );
        assert_eq!(
            project.build_effective_startup_cmd_for_shell("wsl.exe").unwrap(),
            "claude --add-dir '/mnt/c/work/a'\\''b'"
        );
        project.linked_dirs = vec![r"C:\safe&name%!.".into()];
        assert_eq!(
            project.build_effective_startup_cmd_for_shell("cmd.exe").unwrap(),
            "claude --add-dir \"C:\\safe^&name%%^!.\""
        );
    }

    #[test]
    fn skips_noninteractive_and_compound_commands_and_recognizes_yolo() {
        let mut project = Project::new("demo", "C:/demo");
        project.cli_tool = "claude".into();
        project.linked_dirs = vec!["C:/linked".into()];
        for command in ["claude login", "claude doctor", "claude mcp", "claude --help", "claude && echo done"] {
            project.startup_cmd = command.into();
            assert_eq!(project.build_effective_startup_cmd_for_shell("pwsh").unwrap(), command);
        }
        project.startup_cmd = "codex --yolo".into();
        assert_eq!(
            project.build_effective_startup_cmd_for_shell("pwsh").unwrap(),
            "codex --no-daemon --yolo --add-dir 'C:/linked'"
        );
    }

    #[test]
    fn codex_option_values_are_not_mistaken_for_subcommands() {
        for command in ["codex --model login", "codex -p doctor", "codex -c mcp", "codex -C login"] {
            assert_eq!(ensure_codex_no_daemon(command.into()), command.replacen("codex", "codex --no-daemon", 1));
        }
        for command in ["codex login", "codex doctor", "codex mcp"] {
            assert_eq!(ensure_codex_no_daemon(command.into()), command);
        }
    }
}
