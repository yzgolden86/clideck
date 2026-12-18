use super::clipboard_media::is_image_path;
use std::{
    cmp::Ordering,
    collections::{BinaryHeap, HashSet},
    fs,
    path::{Path, PathBuf},
};

const MAX_DEPTH: usize = 8;
const MAX_ITEMS_PER_DIRECTORY: usize = 400;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExplorerFileKind {
    Folder,
    Markdown,
    Image,
    Code,
    Text,
    Binary,
}

pub(crate) fn classify_path(path: &Path, is_dir: bool) -> ExplorerFileKind {
    if is_dir {
        return ExplorerFileKind::Folder;
    }

    let name = path.file_name().and_then(|value| value.to_str()).unwrap_or("");
    let lower_name = name.to_ascii_lowercase();
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    if matches!(extension.as_str(), "md" | "markdown" | "mdx") {
        ExplorerFileKind::Markdown
    } else if is_image_path(path) {
        ExplorerFileKind::Image
    } else if matches!(
        extension.as_str(),
        "rs" | "toml"
            | "json" | "jsonc" | "yaml" | "yml" | "ts" | "tsx" | "js" | "jsx" | "py" | "sh"
            | "ps1" | "cmd" | "bat" | "c" | "cpp" | "h" | "hpp" | "go" | "java" | "kt"
            | "css" | "html" | "xml" | "sql" | "lua" | "iss" | "lock"
    ) {
        ExplorerFileKind::Code
    } else if matches!(
        lower_name.as_str(),
        ".env" | ".gitignore" | ".gitattributes" | ".editorconfig" | "dockerfile" | "makefile"
            | "license" | "readme"
    ) || matches!(
        extension.as_str(),
        "txt" | "log" | "csv" | "tsv" | "env" | "gitignore" | "gitattributes" | "editorconfig"
    ) {
        ExplorerFileKind::Text
    } else if matches!(
        extension.as_str(),
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "zip" | "7z" | "rar"
            | "gz" | "exe" | "dll" | "bin" | "db" | "sqlite" | "sqlite3" | "wasm" | "iso"
            | "mp4" | "mov" | "avi" | "mkv" | "mp3" | "wav" | "flac" | "ogg" | "webm" | "heic"
            | "heif" | "ttf" | "otf" | "woff" | "woff2"
    ) {
        ExplorerFileKind::Binary
    } else {
        // Unknown extensions are inspected when opened; use the ordinary file icon in the tree.
        ExplorerFileKind::Text
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ExplorerEntry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub kind: ExplorerFileKind,
    pub size_bytes: u64,
    pub depth: usize,
    pub expanded: bool,
    pub dimmed: bool,
}

#[derive(Default)]
pub(crate) struct FileExplorerState {
    root: Option<PathBuf>,
    linked_roots: Vec<PathBuf>,
    expanded: HashSet<PathBuf>,
    entries: Vec<ExplorerEntry>,
    last_error: Option<String>,
}

struct RankedEntry {
    rank: u8,
    folded_name: String,
    name: String,
    entry: ExplorerEntry,
}

impl PartialEq for RankedEntry {
    fn eq(&self, other: &Self) -> bool {
        self.rank == other.rank
            && self.folded_name == other.folded_name
            && self.name == other.name
    }
}

impl Eq for RankedEntry {}

impl PartialOrd for RankedEntry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for RankedEntry {
    fn cmp(&self, other: &Self) -> Ordering {
        (&self.rank, &self.folded_name, &self.name).cmp(&(
            &other.rank,
            &other.folded_name,
            &other.name,
        ))
    }
}

impl FileExplorerState {
    pub fn set_root(&mut self, cwd: Option<PathBuf>) {
        if self.root != cwd {
            self.root = cwd;
            self.expanded.clear();
            self.refresh();
        }
    }

    pub fn set_linked_roots(&mut self, roots: Vec<PathBuf>) {
        if self.linked_roots != roots {
            self.linked_roots = roots;
            self.refresh();
        }
    }

    pub fn clear(&mut self) {
        self.root = None;
        self.linked_roots.clear();
        self.expanded.clear();
        self.expanded.shrink_to_fit();
        self.entries.clear();
        self.entries.shrink_to_fit();
        self.last_error = None;
    }

    pub fn refresh(&mut self) {
        self.entries.clear();
        self.last_error = None;
        if let Some(root) = self.root.clone() {
            self.read_dir(&root, 0);
        }
        let linked = self.linked_roots.clone();
        for dir in linked {
            if !dir.is_dir() {
                continue;
            }
            let name = dir
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|s| !s.is_empty())
                .map(|s| format!("🔗 {s}"))
                .unwrap_or_else(|| dir.to_string_lossy().into_owned());
            let expanded = self.expanded.contains(&dir);
            self.entries.push(ExplorerEntry {
                name,
                path: dir.clone(),
                is_dir: true,
                kind: ExplorerFileKind::Folder,
                size_bytes: 0,
                depth: 0,
                expanded,
                dimmed: false,
            });
            if expanded {
                self.read_dir(&dir, 1);
            }
        }
    }

    fn read_dir(&mut self, directory: &Path, depth: usize) {
        let entries = match fs::read_dir(directory) {
            Ok(entries) => entries,
            Err(error) => {
                self.last_error = Some(format!("{}: {error}", directory.display()));
                return;
            }
        };

        let mut ranked_entries = BinaryHeap::with_capacity(MAX_ITEMS_PER_DIRECTORY);
        for result in entries {
            let entry = match result {
                Ok(entry) => entry,
                Err(error) => {
                    self.last_error = Some(format!("{}: {error}", directory.display()));
                    continue;
                }
            };
            let metadata = match entry.metadata() {
                Ok(metadata) => metadata,
                Err(error) => {
                    self.last_error = Some(format!("{}: {error}", entry.path().display()));
                    continue;
                }
            };

            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            let is_dir = metadata.is_dir();
            let dimmed = is_dir && is_noisy_directory(&name);
            let candidate = RankedEntry {
                rank: sort_rank(is_dir, dimmed),
                folded_name: name.to_lowercase(),
                name: name.clone(),
                entry: ExplorerEntry {
                    kind: classify_path(&path, is_dir),
                    expanded: is_dir && self.expanded.contains(&path),
                    name,
                    path,
                    is_dir,
                    size_bytes: if is_dir { 0 } else { metadata.len() },
                    depth,
                    dimmed,
                },
            };

            if ranked_entries.len() < MAX_ITEMS_PER_DIRECTORY {
                ranked_entries.push(candidate);
            } else if ranked_entries
                .peek()
                .is_some_and(|worst| candidate.cmp(worst) == Ordering::Less)
            {
                ranked_entries.pop();
                ranked_entries.push(candidate);
            }
        }

        for ranked in ranked_entries.into_sorted_vec() {
            let entry = ranked.entry;
            let should_recurse = entry.expanded && depth < MAX_DEPTH;
            let path = entry.path.clone();
            self.entries.push(entry);
            if should_recurse {
                self.read_dir(&path, depth + 1);
            }
        }
    }

    pub fn toggle_dir(&mut self, directory: &Path) {
        if !self.expanded.remove(directory) {
            self.expanded.insert(directory.to_path_buf());
        }
        self.refresh();
    }

    pub fn entries(&self) -> &[ExplorerEntry] {
        &self.entries
    }

    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }
}

fn sort_rank(is_dir: bool, dimmed: bool) -> u8 {
    if !is_dir {
        2
    } else if dimmed {
        1
    } else {
        0
    }
}

fn is_noisy_directory(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        ".git"
            | "target"
            | "node_modules"
            | ".venv"
            | "venv"
            | "__pycache__"
            | "dist"
            | "build"
            | ".next"
            | ".cache"
    )
}

pub(crate) fn format_file_size(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }

    let mut size = bytes as f64;
    let mut unit = "B";
    for next_unit in ["KB", "MB", "GB"] {
        size /= 1024.0;
        unit = next_unit;
        if size < 1024.0 {
            break;
        }
    }
    format!("{size:.1} {unit}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_directories_noisy_directories_then_files_and_expands_lazily() {
        let root = tempfile::tempdir().unwrap();
        for name in ["z", "A", "target"] {
            fs::create_dir(root.path().join(name)).unwrap();
        }
        fs::write(root.path().join("a.txt"), "x").unwrap();
        fs::write(root.path().join("A").join("inside.txt"), "x").unwrap();

        let mut explorer = FileExplorerState::default();
        explorer.set_root(Some(root.path().to_path_buf()));
        assert_eq!(
            explorer
                .entries()
                .iter()
                .map(|entry| entry.name.as_str())
                .collect::<Vec<_>>(),
            ["A", "z", "target", "a.txt"]
        );
        assert!(explorer.entries()[2].dimmed);

        explorer.toggle_dir(&root.path().join("A"));
        assert_eq!(explorer.entries()[1].name, "inside.txt");
        assert_eq!(explorer.entries()[1].depth, 1);
        explorer.toggle_dir(&root.path().join("A"));
        assert_eq!(explorer.entries().len(), 4);

        let next_root = tempfile::tempdir().unwrap();
        explorer.set_root(Some(next_root.path().to_path_buf()));
        assert!(explorer.expanded.is_empty());
    }

    #[test]
    fn clear_releases_root_entries_expansions_and_error_state() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("folder")).unwrap();
        let mut explorer = FileExplorerState::default();
        explorer.set_root(Some(root.path().to_path_buf()));
        explorer.toggle_dir(&root.path().join("folder"));
        explorer.last_error = Some("test error".into());

        explorer.clear();

        assert!(explorer.root().is_none());
        assert!(explorer.entries().is_empty());
        assert!(explorer.expanded.is_empty());
        assert!(explorer.last_error().is_none());
        assert_eq!(explorer.entries.capacity(), 0);
        assert_eq!(explorer.expanded.capacity(), 0);
    }

    #[test]
    fn caps_each_directory_at_400_entries_and_expansion_at_depth_eight() {
        let root = tempfile::tempdir().unwrap();
        for index in 0..405 {
            fs::write(root.path().join(format!("file-{index:03}.txt")), "").unwrap();
        }

        let mut explorer = FileExplorerState::default();
        explorer.set_root(Some(root.path().to_path_buf()));
        assert_eq!(explorer.entries().len(), MAX_ITEMS_PER_DIRECTORY);
        assert_eq!(explorer.entries().first().unwrap().name, "file-000.txt");
        assert_eq!(explorer.entries().last().unwrap().name, "file-399.txt");

        let deep_root = tempfile::tempdir().unwrap();
        let mut directory = deep_root.path().to_path_buf();
        for depth in 0..10 {
            directory.push(format!("d{depth}"));
            fs::create_dir(&directory).unwrap();
        }
        let mut deep_explorer = FileExplorerState::default();
        deep_explorer.set_root(Some(deep_root.path().to_path_buf()));
        for depth in 0..8 {
            let components = (0..=depth)
                .map(|index| format!("d{index}"))
                .collect::<PathBuf>();
            deep_explorer.toggle_dir(&deep_root.path().join(components));
        }
        assert!(deep_explorer
            .entries()
            .iter()
            .any(|entry| entry.name == "d8" && entry.depth == 8));
        assert!(!deep_explorer.entries().iter().any(|entry| entry.name == "d9"));
    }

    #[test]
    fn classifies_extensionless_text_binary_and_unknown_files() {
        for name in [".env", ".gitignore", "Dockerfile", "Makefile", "LICENSE", "README"] {
            assert_eq!(classify_path(Path::new(name), false), ExplorerFileKind::Text);
        }
        assert_eq!(
            classify_path(Path::new("report.pdf"), false),
            ExplorerFileKind::Binary
        );
        assert_eq!(
            classify_path(Path::new("unknown.xyz"), false),
            ExplorerFileKind::Text
        );
    }

    #[test]
    fn formats_file_sizes_with_binary_units() {
        assert_eq!(format_file_size(0), "0 B");
        assert_eq!(format_file_size(512), "512 B");
        assert_eq!(format_file_size(4301), "4.2 KB");
        assert_eq!(format_file_size(1_887_437), "1.8 MB");
        assert_eq!(format_file_size(1_288_490_189), "1.2 GB");
    }
}
