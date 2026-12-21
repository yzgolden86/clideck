use std::{
    fs::{self, OpenOptions},
    io::{ErrorKind, Write},
    path::Path,
};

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
                let root = snapshot.root.take()?;
                snapshot.workspaces = vec![SavedWorkspaceTab {
                    root,
                    focused_pane_index: snapshot.focused_pane_index,
                }];
                snapshot.version = 2;
                snapshot.active_workspace_index = 0;
                snapshot.focused_pane_index = 0;
                (snapshot.tab_count() > 0).then_some(snapshot)
            }
            2 if !snapshot.workspaces.is_empty() && snapshot.tab_count() > 0 => {
                snapshot.active_workspace_index = snapshot
                    .active_workspace_index
                    .min(snapshot.workspaces.len() - 1);
                Some(snapshot)
            }
            _ => None,
        }
    }

    pub fn save(&self, path: impl AsRef<Path>) -> Result<()> {
        let contents = serde_json::to_vec_pretty(self)?;
        let path = path.as_ref();
        let directory = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        fs::create_dir_all(directory)?;
        let temporary = directory.join(format!(".workspace-session-{}.tmp", uuid::Uuid::new_v4()));
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temporary)?;
        let written = file.write_all(&contents).and_then(|()| file.sync_all());
        drop(file);
        let result = written.and_then(|()| fs::rename(&temporary, path));
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result?;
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
                    },
                    SavedTab {
                        project_id: None,
                        cwd: None,
                        title: "Shell".into(),
                        shell_only: true,
                        herdr_address: None,
                        cli_tool: None,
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
        assert_eq!(WorkspaceSessionSnapshot::load(&path), Some(snapshot));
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
        assert_eq!(loaded.pane_count(), 3);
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

        let with_herdr = WorkspaceSessionSnapshot::new(SavedPaneNode::Leaf {
            tabs: vec![SavedTab {
                project_id: Some("agy-project".into()),
                cwd: Some("C:/agy-project".into()),
                title: "agy-project".into(),
                shell_only: false,
                herdr_address: Some("t1x".into()),
                cli_tool: Some("agy".into()),
            }],
            active_index: 0,
        });
        let encoded = serde_json::to_value(&with_herdr).unwrap();
        let saved_tab = &encoded["workspaces"][0]["root"]["tabs"][0];
        assert_eq!(saved_tab["herdr_address"], "t1x");
        assert_eq!(saved_tab["cli_tool"], "agy");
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
}
