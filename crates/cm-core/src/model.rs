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
        if self.env_vars.trim().is_empty() {
            return Ok(BTreeMap::new());
        }
        serde_json::from_str(&self.env_vars).map_err(|error| {
            format!("environment variables must be a JSON object with string values: {error}")
        })
    }

    pub fn build_effective_startup_cmd(&self) -> Option<String> {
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
        Some(append_add_dir_flags(with_codex, &self.linked_dirs))
    }
}

/// Automatically appends `--add-dir "<dir>"` for AI CLIs that natively support
/// additional workspace directories (Claude Code, Codex CLI, Antigravity CLI).
///
/// For Codex CLI, `--add-dir` requires at least `workspace-write` sandbox permissions;
/// when no explicit sandbox flag is provided by the user, we automatically add
/// `--sandbox workspace-write` so Codex accepts the linked directories without error.
fn append_add_dir_flags(cmd: String, linked_dirs: &[String]) -> String {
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
    if trimmed.is_empty() {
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
    if !matches!(preset.id, "claude" | "codex" | "agy" | "codebuddy") {
        return cmd;
    }
    let mut out = cmd;
    if preset.id == "codex" {
        let has_sandbox_flag = out.split_whitespace().any(|tok| {
            matches!(
                tok,
                "-s" | "--sandbox" | "--full-auto" | "--dangerously-bypass-approvals-and-sandbox"
            ) || tok.starts_with("--sandbox=")
                || tok.starts_with("-s=")
        });
        if !has_sandbox_flag {
            out.push_str(" --sandbox workspace-write");
        }
    }
    for cleaned in valid_dirs {
        let quoted = if cleaned.contains(' ') || cleaned.contains('\t') {
            format!("\"{}\"", cleaned.replace('"', "\\\""))
        } else {
            cleaned.to_owned()
        };
        out.push_str(" --add-dir ");
        out.push_str(&quoted);
    }
    out
}

/// Automatically inserts `--no-daemon` for interactive Codex CLI launches so updated
/// `config.toml` / Magpie model configurations take effect immediately without reusing
/// a stale shared background daemon.
fn ensure_codex_no_daemon(cmd: String) -> String {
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

    let mut first_subcommand: Option<&str> = None;
    for token in rest.split_whitespace() {
        if token.eq_ignore_ascii_case("--no-daemon")
            || token.eq_ignore_ascii_case("--remote")
            || token.starts_with("--remote=")
            || matches!(token, "-h" | "--help" | "-V" | "--version")
        {
            return cmd;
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

pub(crate) fn timestamp() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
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
