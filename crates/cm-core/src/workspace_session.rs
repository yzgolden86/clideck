use std::{fs::{self, OpenOptions}, io::{ErrorKind, Write}, path::Path};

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
pub struct WorkspaceSessionSnapshot {
    pub version: u32,
    pub root: SavedPaneNode,
    pub saved_at: String,
    #[serde(default)]
    pub sidebar_hidden: bool,
    #[serde(default)]
    pub focused_pane_index: usize,
}

impl WorkspaceSessionSnapshot {
    pub fn new(root: SavedPaneNode) -> Self {
        Self {
            version: 1,
            root,
            saved_at: crate::model::timestamp(),
            sidebar_hidden: false,
            focused_pane_index: 0,
        }
    }

    pub fn tab_count(&self) -> usize {
        self.root.tab_count()
    }

    pub fn pane_count(&self) -> usize {
        self.root.pane_count()
    }

    pub fn summary_titles(&self, max: usize) -> Vec<String> {
        let mut titles = Vec::with_capacity(max.min(self.tab_count()));
        self.root.collect_titles(max, &mut titles);
        titles
    }

    pub fn load(path: impl AsRef<Path>) -> Option<Self> {
        let contents = match fs::read_to_string(path) {
            Ok(contents) => contents,
            Err(error) if error.kind() == ErrorKind::NotFound => return None,
            Err(_) => return None,
        };
        let snapshot: Self = serde_json::from_str(&contents).ok()?;
        (snapshot.version == 1 && snapshot.tab_count() > 0).then_some(snapshot)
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
        let mut file = OpenOptions::new().create_new(true).write(true).open(&temporary)?;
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

    fn sample() -> WorkspaceSessionSnapshot {
        WorkspaceSessionSnapshot {
            version: 1,
            saved_at: "now".into(),
            sidebar_hidden: true,
            focused_pane_index: 1,
            root: SavedPaneNode::Split {
                axis: SavedSplitAxis::Horizontal,
                ratio: 0.62,
                first: Box::new(SavedPaneNode::Leaf {
                    tabs: vec![
                        SavedTab {
                            project_id: Some("a".into()),
                            cwd: Some("C:/a".into()),
                            title: "A".into(),
                            shell_only: false,
                        },
                        SavedTab {
                            project_id: None,
                            cwd: None,
                            title: "Shell".into(),
                            shell_only: true,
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
                        }],
                        active_index: 0,
                    }),
                    second: Box::new(SavedPaneNode::Leaf { tabs: Vec::new(), active_index: 0 }),
                }),
            },
        }
    }

    #[test]
    fn nested_split_snapshot_round_trips_and_summarizes() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("workspace_session.json");
        let snapshot = sample();
        assert_eq!(snapshot.tab_count(), 3);
        assert_eq!(snapshot.pane_count(), 3);
        assert_eq!(snapshot.summary_titles(2), ["A", "Shell"]);
        snapshot.save(&path).unwrap();
        assert_eq!(WorkspaceSessionSnapshot::load(&path), Some(snapshot));
    }

    #[test]
    fn missing_corrupt_and_empty_snapshots_load_as_none() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("workspace_session.json");
        assert!(WorkspaceSessionSnapshot::load(&path).is_none());
        fs::write(&path, "not json").unwrap();
        assert!(WorkspaceSessionSnapshot::load(&path).is_none());
        let mut empty = sample();
        empty.root = SavedPaneNode::Leaf { tabs: Vec::new(), active_index: 0 };
        empty.save(&path).unwrap();
        assert!(WorkspaceSessionSnapshot::load(&path).is_none());
    }
}
