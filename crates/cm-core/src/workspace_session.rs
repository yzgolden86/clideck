use std::{collections::HashSet, fs, io::ErrorKind, path::Path, time::Duration};

use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};

use crate::Result;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SavedSplitAxis {
    Horizontal,
    Vertical,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedTab {
    pub project_id: Option<String>,
    pub cwd: Option<String>,
    pub title: String,
    #[serde(default)]
    pub shell_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub herdr_address: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cli_tool: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub startup_cmd: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum SavedPaneNode {
    Leaf {
        tabs: Vec<SavedTab>,
        active_index: usize,
    },
    Split {
        axis: SavedSplitAxis,
        ratio: f32,
        first: Box<SavedPaneNode>,
        second: Box<SavedPaneNode>,
    },
}

impl SavedPaneNode {
    pub fn tab_count(&self) -> usize {
        match self {
            Self::Leaf { tabs, .. } => tabs.len(),
            Self::Split { first, second, .. } => first.tab_count() + second.tab_count(),
        }
    }

    pub fn pane_count(&self) -> usize {
        match self {
            Self::Leaf { .. } => 1,
            Self::Split { first, second, .. } => first.pane_count() + second.pane_count(),
        }
    }

    fn collect_titles(&self, max: usize, titles: &mut Vec<String>) {
        if titles.len() >= max {
            return;
        }
        match self {
            Self::Leaf { tabs, .. } => {
                for tab in tabs {
                    if titles.len() == max {
                        break;
                    }
                    titles.push(tab.title.clone());
                }
            }
            Self::Split { first, second, .. } => {
                first.collect_titles(max, titles);
                second.collect_titles(max, titles);
            }
        }
    }

    fn normalized(self) -> Option<Self> {
        match self {
            Self::Leaf { tabs, active_index: _ } if tabs.is_empty() => None,
            Self::Leaf { tabs, active_index } => Some(Self::Leaf {
                active_index: active_index.min(tabs.len().saturating_sub(1)),
                tabs,
            }),
            Self::Split { axis, ratio, first, second } => {
                let first = first.normalized();
                let second = second.normalized();
                match (first, second) {
                    (Some(first), Some(second)) => Some(Self::Split {
                        axis,
                        ratio: if ratio.is_finite() { ratio.clamp(0.1, 0.9) } else { 0.5 },
                        first: Box::new(first),
                        second: Box::new(second),
                    }),
                    (Some(node), None) | (None, Some(node)) => Some(node),
                    (None, None) => None,
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedWorkspaceTab {
    pub root: SavedPaneNode,
    #[serde(default)]
    pub focused_pane_index: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceSessionSnapshot {
    pub version: u32,
    #[serde(default)]
    pub workspaces: Vec<SavedWorkspaceTab>,
    #[serde(default)]
    pub active_workspace_index: usize,
    pub saved_at: String,
    #[serde(default)]
    pub sidebar_hidden: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<SavedPaneNode>,
    #[serde(default)]
    pub focused_pane_index: usize,
}

impl WorkspaceSessionSnapshot {
    pub fn new(root: SavedPaneNode) -> Self {
        Self::new_v2(
            vec![SavedWorkspaceTab {
                root,
                focused_pane_index: 0,
            }],
            0,
            false,
        )
    }

    pub fn new_v2(
        workspaces: Vec<SavedWorkspaceTab>,
        active_workspace_index: usize,
        sidebar_hidden: bool,
    ) -> Self {
        Self {
            version: 2,
            workspaces,
            active_workspace_index,
            saved_at: crate::model::timestamp(),
            sidebar_hidden,
            root: None,
            focused_pane_index: 0,
        }
    }

    pub fn tab_count(&self) -> usize {
        self.workspaces
            .iter()
            .map(|workspace| workspace.root.tab_count())
            .sum()
    }

    pub fn pane_count(&self) -> usize {
        self.workspaces
            .iter()
            .map(|workspace| workspace.root.pane_count())
            .sum()
    }

    pub fn summary_titles(&self, max: usize) -> Vec<String> {
        let mut titles = Vec::with_capacity(max.min(self.tab_count()));
        for workspace in &self.workspaces {
            workspace.root.collect_titles(max, &mut titles);
            if titles.len() >= max {
                break;
            }
        }
        titles
    }

    pub fn load(path: impl AsRef<Path>) -> Option<Self> {
        let contents = match fs::read_to_string(path) {
            Ok(contents) => contents,
            Err(error) if error.kind() == ErrorKind::NotFound => return None,
            Err(_) => return None,
        };
        let mut snapshot: Self = serde_json::from_str(&contents).ok()?;
        match snapshot.version {
            1 => {
                let root = snapshot.root.take()?.normalized()?;
                snapshot.workspaces = vec![SavedWorkspaceTab {
                    root,
                    focused_pane_index: snapshot.focused_pane_index,
                }];
                snapshot.version = 2;
                snapshot.active_workspace_index = 0;
                snapshot.focused_pane_index = 0;
                snapshot.normalize();
                (snapshot.tab_count() > 0).then_some(snapshot)
            }
            2 => {
                snapshot.normalize();
                (!snapshot.workspaces.is_empty() && snapshot.tab_count() > 0).then_some(snapshot)
            }
            _ => None,
        }
    }

    pub fn save(&self, path: impl AsRef<Path>) -> Result<()> {
        let mut snapshot = self.clone();
        snapshot.normalize();
        let contents = serde_json::to_vec_pretty(&snapshot)?;
        let path = path.as_ref();
        crate::atomic_file::write_atomic(path, &contents, "workspace-session")?;
        Ok(())
    }

    pub fn clear(path: impl AsRef<Path>) {
        match fs::remove_file(path) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(_) => {}
        }
    }
}

impl WorkspaceSessionSnapshot {
    fn normalize(&mut self) {
        let mut workspaces = Vec::with_capacity(self.workspaces.len());
        for workspace in self.workspaces.drain(..) {
            if let Some(root) = workspace.root.normalized() {
                let focus = workspace.focused_pane_index.min(root.pane_count().saturating_sub(1));
                workspaces.push(SavedWorkspaceTab { root, focused_pane_index: focus });
            }
        }
        self.workspaces = workspaces;
        self.active_workspace_index = self.active_workspace_index.min(self.workspaces.len().saturating_sub(1));
    }
}

/// Read-only lookup of the newest unclaimed Antigravity CLI top-level conversation ID
/// matching `cwd` in `~/.gemini/antigravity-cli/conversation_summaries.db`.
pub fn discover_agy_conversation_id(
    db_path: &Path,
    cwd: &Path,
    min_modified_epoch_secs: Option<i64>,
    claimed_ids: &HashSet<String>,
) -> Option<String> {
    if !db_path.is_file() {
        return None;
    }
    let target_cwd = normalize_uri_path(&cwd.to_string_lossy());
    if target_cwd.is_empty() {
        return None;
    }
    let conn = Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()?;
    let _ = conn.busy_timeout(Duration::from_millis(50));
    let mut stmt = conn
        .prepare(
            "SELECT conversation_id, workspace_uris, last_modified_time \
             FROM conversation_summaries \
             WHERE non_top_level = 0 AND workspace_uris != '' \
             ORDER BY last_modified_time DESC \
             LIMIT 64",
        )
        .ok()?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .ok()?;
    for row in rows.flatten() {
        let (id, uris_json, modified_raw) = row;
        let id_trimmed = id.trim();
        if id_trimmed.is_empty() || claimed_ids.contains(&id_trimmed.to_ascii_lowercase()) {
            continue;
        }
        if let Some(min_epoch) = min_modified_epoch_secs {
            let Some(ts) = parse_sqlite_iso_epoch(&modified_raw) else {
                continue;
            };
            if ts < min_epoch {
                continue;
            }
        }
        let Ok(uris) = serde_json::from_str::<Vec<String>>(&uris_json) else {
            continue;
        };
        if uris.iter().any(|uri| file_uri_matches_path(uri, &target_cwd)) {
            return Some(id_trimmed.to_owned());
        }
    }
    None
}

fn parse_sqlite_iso_epoch(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(trimmed) {
        return Some(dt.timestamp());
    }
    // Antigravity writes "YYYY-MM-DD HH:MM:SS.fffffff+00:00" with a space separator.
    let normalized = if trimmed.len() > 10 && trimmed.as_bytes()[10] == b' ' {
        format!("{}T{}", &trimmed[..10], &trimmed[11..])
    } else {
        trimmed.to_owned()
    };
    chrono::DateTime::parse_from_rfc3339(&normalized)
        .ok()
        .map(|dt| dt.timestamp())
}

fn file_uri_matches_path(uri: &str, normalized_target: &str) -> bool {
    let stripped = uri
        .trim()
        .strip_prefix("file:///")
        .or_else(|| uri.trim().strip_prefix("file://"))
        .unwrap_or(uri.trim());
    let decoded = percent_decode_utf8(stripped);
    normalize_uri_path(&decoded) == normalized_target
}

fn percent_decode_utf8(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| input.to_owned())
}

fn hex_val(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn normalize_uri_path(path: &str) -> String {
    let mut normalized = path
        .trim()
        .trim_start_matches(r"\\?\")
        .replace('\\', "/");
    while normalized.ends_with('/') && normalized.len() > 1 {
        if normalized.len() == 3 && normalized.as_bytes()[1] == b':' {
            break;
        }
        normalized.pop();
    }
    if cfg!(windows) {
        normalized.make_ascii_lowercase();
    }
    normalized
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_root() -> SavedPaneNode {
        SavedPaneNode::Split {
            axis: SavedSplitAxis::Horizontal,
            ratio: 0.62,
            first: Box::new(SavedPaneNode::Leaf {
                tabs: vec![
                    SavedTab {
                        project_id: Some("a".into()),
                        cwd: Some("C:/a".into()),
                        title: "A".into(),
                        shell_only: false,
                        herdr_address: None,
                        cli_tool: None,
                        startup_cmd: None,
                    },
                    SavedTab {
                        project_id: None,
                        cwd: None,
                        title: "Shell".into(),
                        shell_only: true,
                        herdr_address: None,
                        cli_tool: None,
                        startup_cmd: None,
                    },
                ],
                active_index: 1,
            }),
            second: Box::new(SavedPaneNode::Split {
                axis: SavedSplitAxis::Vertical,
                ratio: 0.4,
                first: Box::new(SavedPaneNode::Leaf {
                    tabs: vec![SavedTab {
                        project_id: None,
                        cwd: Some("C:/b".into()),
                        title: "B".into(),
                        shell_only: true,
                        herdr_address: None,
                        cli_tool: None,
                        startup_cmd: None,
                    }],
                    active_index: 0,
                }),
                second: Box::new(SavedPaneNode::Leaf {
                    tabs: Vec::new(),
                    active_index: 0,
                }),
            }),
        }
    }

    #[test]
    fn v2_multi_workspace_snapshot_round_trips_and_summarizes() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("workspace_session.json");
        let snapshot = WorkspaceSessionSnapshot::new_v2(
            vec![
                SavedWorkspaceTab {
                    root: sample_root(),
                    focused_pane_index: 1,
                },
                SavedWorkspaceTab {
                    root: SavedPaneNode::Leaf {
                        tabs: vec![SavedTab {
                            project_id: Some("c".into()),
                            cwd: Some("C:/c".into()),
                            title: "C".into(),
                            shell_only: false,
                            herdr_address: Some("herdr-c".into()),
                            cli_tool: Some("agy".into()),
                            startup_cmd: None,
                        }],
                        active_index: 0,
                    },
                    focused_pane_index: 0,
                },
            ],
            1,
            true,
        );
        assert_eq!(snapshot.tab_count(), 4);
        assert_eq!(snapshot.pane_count(), 4);
        assert_eq!(snapshot.summary_titles(4), ["A", "Shell", "B", "C"]);
        snapshot.save(&path).unwrap();
        let loaded = WorkspaceSessionSnapshot::load(&path).unwrap();
        assert_eq!(loaded.tab_count(), 4);
        assert_eq!(loaded.pane_count(), 3);
        assert_ne!(loaded, snapshot);
    }

    #[test]
    fn v1_snapshot_migrates_root_and_focus_into_a_single_workspace() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("workspace_session.json");
        let legacy = serde_json::json!({
            "version": 1,
            "root": sample_root(),
            "saved_at": "then",
            "sidebar_hidden": true,
            "focused_pane_index": 1
        });
        fs::write(&path, serde_json::to_vec(&legacy).unwrap()).unwrap();

        let loaded = WorkspaceSessionSnapshot::load(&path).unwrap();
        assert_eq!(loaded.version, 2);
        assert_eq!(loaded.workspaces.len(), 1);
        assert_eq!(loaded.workspaces[0].focused_pane_index, 1);
        assert_eq!(loaded.tab_count(), 3);
        assert_eq!(loaded.pane_count(), 2);
        assert!(loaded.root.is_none());
        loaded.save(&path).unwrap();
        assert_eq!(WorkspaceSessionSnapshot::load(&path), Some(loaded));
    }

    #[test]
    fn legacy_tabs_default_herdr_metadata_and_v2_round_trips_it() {
        let legacy = serde_json::json!({
            "version": 2,
            "workspaces": [{
                "root": {
                    "kind": "leaf",
                    "tabs": [{
                        "project_id": null,
                        "cwd": "C:/legacy",
                        "title": "Legacy",
                        "shell_only": false
                    }],
                    "active_index": 0
                },
                "focused_pane_index": 0
            }],
            "saved_at": "then"
        });
        let decoded: WorkspaceSessionSnapshot = serde_json::from_value(legacy).unwrap();
        let SavedPaneNode::Leaf { tabs, .. } = &decoded.workspaces[0].root else {
            panic!("expected a leaf pane");
        };
        assert_eq!(tabs[0].herdr_address, None);
        assert_eq!(tabs[0].cli_tool, None);
        assert_eq!(tabs[0].startup_cmd, None);

        let with_herdr = WorkspaceSessionSnapshot::new(SavedPaneNode::Leaf {
            tabs: vec![SavedTab {
                project_id: Some("agy-project".into()),
                cwd: Some("C:/agy-project".into()),
                title: "agy-project".into(),
                shell_only: false,
                herdr_address: Some("t1x".into()),
                cli_tool: Some("agy".into()),
                startup_cmd: Some("agy --conversation=abc-123".into()),
            }],
            active_index: 0,
        });
        let encoded = serde_json::to_value(&with_herdr).unwrap();
        let saved_tab = &encoded["workspaces"][0]["root"]["tabs"][0];
        assert_eq!(saved_tab["herdr_address"], "t1x");
        assert_eq!(saved_tab["cli_tool"], "agy");
        assert_eq!(saved_tab["startup_cmd"], "agy --conversation=abc-123");
        assert_eq!(
            serde_json::from_value::<WorkspaceSessionSnapshot>(encoded).unwrap(),
            with_herdr
        );
    }

    #[test]
    fn missing_corrupt_and_empty_snapshots_load_as_none() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("workspace_session.json");
        assert!(WorkspaceSessionSnapshot::load(&path).is_none());
        fs::write(&path, "not json").unwrap();
        assert!(WorkspaceSessionSnapshot::load(&path).is_none());
        let empty = WorkspaceSessionSnapshot::new_v2(
            vec![SavedWorkspaceTab {
                root: SavedPaneNode::Leaf {
                    tabs: Vec::new(),
                    active_index: 0,
                },
                focused_pane_index: 0,
            }],
            0,
            false,
        );
        empty.save(&path).unwrap();
        assert!(WorkspaceSessionSnapshot::load(&path).is_none());
    }

    #[test]
    fn save_normalizes_non_finite_ratios_and_removes_empty_leaves() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("workspace_session.json");
        let snapshot = WorkspaceSessionSnapshot::new_v2(
            vec![SavedWorkspaceTab {
                root: SavedPaneNode::Split {
                    axis: SavedSplitAxis::Horizontal,
                    ratio: f32::NAN,
                    first: Box::new(SavedPaneNode::Leaf { tabs: Vec::new(), active_index: 0 }),
                    second: Box::new(SavedPaneNode::Leaf {
                        tabs: vec![SavedTab {
                            project_id: None,
                            cwd: None,
                            title: "kept".into(),
                            shell_only: true,
                            herdr_address: None,
                            cli_tool: None,
                            startup_cmd: None,
                        }],
                        active_index: 99,
                    }),
                },
                focused_pane_index: 99,
            }],
            99,
            false,
        );
        snapshot.save(&path).unwrap();
        let loaded = WorkspaceSessionSnapshot::load(&path).unwrap();
        assert_eq!(loaded.active_workspace_index, 0);
        assert_eq!(loaded.workspaces[0].focused_pane_index, 0);
        assert_eq!(loaded.pane_count(), 1);
        let SavedPaneNode::Leaf { active_index, .. } = &loaded.workspaces[0].root else {
            panic!("empty split branch should be pruned");
        };
        assert_eq!(*active_index, 0);
    }

    #[test]
    fn agy_conversation_discovery_filters_workspace_recency_and_claimed_ids() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("conversation_summaries.db");
        let conn = Connection::open(&db_path).unwrap();
        conn.execute(
            "CREATE TABLE conversation_summaries (
                conversation_id TEXT PRIMARY KEY,
                workspace_uris TEXT NOT NULL,
                last_modified_time TEXT NOT NULL,
                non_top_level INTEGER NOT NULL DEFAULT 0
            )",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO conversation_summaries VALUES (?1, ?2, ?3, ?4)",
            (
                "conv-claimed",
                r#"["file:///e%3A/Dev/research/coral%20kg"]"#,
                "2027-01-02 04:10:00.000000+00:00",
                0,
            ),
        )
        .unwrap();
        conn.execute(
            "INSERT INTO conversation_summaries VALUES (?1, ?2, ?3, ?4)",
            (
                "conv-subagent",
                r#"["file:///e%3A/Dev/research/coral%20kg"]"#,
                "2027-01-02 04:09:00.000000+00:00",
                1,
            ),
        )
        .unwrap();
        conn.execute(
            "INSERT INTO conversation_summaries VALUES (?1, ?2, ?3, ?4)",
            (
                "conv-target",
                r#"["file:///e%3A/Dev/research/coral%20kg"]"#,
                "2027-01-02 04:05:00.000000+00:00",
                0,
            ),
        )
        .unwrap();
        conn.execute(
            "INSERT INTO conversation_summaries VALUES (?1, ?2, ?3, ?4)",
            (
                "conv-other-dir",
                r#"["file:///e%3A/Dev/other"]"#,
                "2027-01-02 04:15:00.000000+00:00",
                0,
            ),
        )
        .unwrap();
        drop(conn);

        let mut claimed = HashSet::new();
        claimed.insert("conv-claimed".to_owned());
        let min_epoch = parse_sqlite_iso_epoch("2027-01-02 04:00:00+00:00");
        assert_eq!(
            discover_agy_conversation_id(
                &db_path,
                Path::new(r"E:\Dev\research\coral kg"),
                min_epoch,
                &claimed,
            )
            .as_deref(),
            Some("conv-target")
        );
        let too_new = parse_sqlite_iso_epoch("2027-01-02 04:08:00+00:00");
        assert_eq!(
            discover_agy_conversation_id(
                &db_path,
                Path::new(r"E:\Dev\research\coral kg"),
                too_new,
                &claimed,
            ),
            None
        );
    }
}
