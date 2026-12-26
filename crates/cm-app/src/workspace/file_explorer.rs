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
    generation: u64,
}

pub(crate) struct FileExplorerScan {
    pub generation: u64,
    root: Option<PathBuf>,
    linked_roots: Vec<PathBuf>,
    expanded: HashSet<PathBuf>,
}

impl FileExplorerScan {
    pub fn run(self) -> (u64, Vec<ExplorerEntry>, Option<String>) {
        let (entries, last_error) = scan_file_tree(
            self.root.as_deref(),
            &self.linked_roots,
            &self.expanded,
        );
        (self.generation, entries, last_error)
    }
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
    pub fn set_root(&mut self, cwd: Option<PathBuf>) -> bool {
        if self.root != cwd {
            self.root = cwd;
            self.expanded.clear();
            true
        } else {
            false
        }
    }

    pub fn set_linked_roots(&mut self, roots: Vec<PathBuf>) -> bool {
        if self.linked_roots != roots {
            self.linked_roots = roots;
            true
        } else {
            false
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
        self.generation = self.generation.wrapping_add(1);
    }

    pub fn refresh(&mut self) -> FileExplorerScan {
        self.generation = self.generation.wrapping_add(1);
        FileExplorerScan {
            generation: self.generation,
            root: self.root.clone(),
            linked_roots: self.linked_roots.clone(),
            expanded: self.expanded.clone(),
        }
    }

    pub fn toggle_dir(&mut self, directory: &Path) -> FileExplorerScan {
        if !self.expanded.remove(directory) {
            self.expanded.insert(directory.to_path_buf());
        }
        self.refresh()
    }

    pub fn apply_scan_result(
        &mut self,
        generation: u64,
        entries: Vec<ExplorerEntry>,
        last_error: Option<String>,
    ) -> bool {
        if generation != self.generation {
            return false;
        }
        self.entries = entries;
        self.last_error = last_error;
        true
    }

    pub fn read_dir(
        directory: &Path,
        depth: usize,
        expanded: &HashSet<PathBuf>,
        ancestors: &mut HashSet<PathBuf>,
        entries: &mut Vec<ExplorerEntry>,
        last_error: &mut Option<String>,
    ) {
        let canonical = match fs::canonicalize(directory) {
            Ok(path) => path,
            Err(error) => {
                *last_error = Some(format!("{}: {error}", directory.display()));
                return;
            }
        };
        if !ancestors.insert(canonical.clone()) {
            return;
        }
        let directory_entries = match fs::read_dir(directory) {
            Ok(entries) => entries,
            Err(error) => {
                *last_error = Some(format!("{}: {error}", directory.display()));
                ancestors.remove(&canonical);
                return;
            }
        };

        let mut ranked_entries = BinaryHeap::with_capacity(MAX_ITEMS_PER_DIRECTORY);
        for result in directory_entries {
            let entry = match result {
                Ok(entry) => entry,
                Err(error) => {
                    *last_error = Some(format!("{}: {error}", directory.display()));
                    continue;
                }
            };
            let metadata = match entry.metadata() {
                Ok(metadata) => metadata,
                Err(error) => {
                    *last_error = Some(format!("{}: {error}", entry.path().display()));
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
                    expanded: is_dir && expanded.contains(&path),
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
            entries.push(entry);
            if should_recurse {
                Self::read_dir(&path, depth + 1, expanded, ancestors, entries, last_error);
            }
        }
        ancestors.remove(&canonical);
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

pub(crate) fn scan_file_tree(
    root: Option<&Path>,
    linked_roots: &[PathBuf],
    expanded: &HashSet<PathBuf>,
) -> (Vec<ExplorerEntry>, Option<String>) {
    let mut entries = Vec::new();
    let mut last_error = None;
    let mut ancestors = HashSet::new();
    if let Some(root) = root {
        FileExplorerState::read_dir(
            root,
            0,
            expanded,
            &mut ancestors,
            &mut entries,
            &mut last_error,
        );
    }
    for directory in linked_roots {
        if !directory.is_dir() {
            continue;
        }
        let name = directory
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.is_empty())
            .map(|name| format!("🔗 {name}"))
            .unwrap_or_else(|| directory.to_string_lossy().into_owned());
        let is_expanded = expanded.contains(directory);
        entries.push(ExplorerEntry {
            name,
            path: directory.clone(),
            is_dir: true,
            kind: ExplorerFileKind::Folder,
            size_bytes: 0,
            depth: 0,
            expanded: is_expanded,
            dimmed: false,
        });
        if is_expanded {
            FileExplorerState::read_dir(
                directory,
                1,
                expanded,
                &mut ancestors,
                &mut entries,
                &mut last_error,
            );
        }
    }
    (entries, last_error)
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
        let _ = explorer.set_root(Some(root.path().to_path_buf()));
        let scan = explorer.refresh();
        let (generation, entries, error) = scan.run();
        assert!(explorer.apply_scan_result(generation, entries, error));
        assert_eq!(
            explorer
                .entries()
                .iter()
                .map(|entry| entry.name.as_str())
                .collect::<Vec<_>>(),
            ["A", "z", "target", "a.txt"]
        );
        assert!(explorer.entries()[2].dimmed);

        let scan = explorer.toggle_dir(&root.path().join("A"));
        let (generation, entries, error) = scan.run();
        assert!(explorer.apply_scan_result(generation, entries, error));
        assert_eq!(explorer.entries()[1].name, "inside.txt");
        assert_eq!(explorer.entries()[1].depth, 1);
        let scan = explorer.toggle_dir(&root.path().join("A"));
        let (generation, entries, error) = scan.run();
        assert!(explorer.apply_scan_result(generation, entries, error));
        assert_eq!(explorer.entries().len(), 4);

        let next_root = tempfile::tempdir().unwrap();
        let _ = explorer.set_root(Some(next_root.path().to_path_buf()));
        let scan = explorer.refresh();
        let (generation, entries, error) = scan.run();
        assert!(explorer.apply_scan_result(generation, entries, error));
        assert!(explorer.expanded.is_empty());
    }

    #[test]
    fn clear_releases_root_entries_expansions_and_error_state() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("folder")).unwrap();
        let mut explorer = FileExplorerState::default();
        let _ = explorer.set_root(Some(root.path().to_path_buf()));
        let scan = explorer.refresh();
        let (generation, entries, error) = scan.run();
        explorer.apply_scan_result(generation, entries, error);
        let scan = explorer.toggle_dir(&root.path().join("folder"));
        let (generation, entries, error) = scan.run();
        explorer.apply_scan_result(generation, entries, error);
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
    fn discards_old_scan_results_after_a_newer_generation_is_requested() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("fresh.txt"), "fresh").unwrap();
        let mut explorer = FileExplorerState::default();
        let _ = explorer.set_root(Some(root.path().to_path_buf()));
        let stale = explorer.refresh();
        let current = explorer.refresh();
        let (stale_generation, stale_entries, stale_error) = stale.run();
        assert!(!explorer.apply_scan_result(stale_generation, stale_entries, stale_error));
        let (generation, entries, error) = current.run();
        assert!(explorer.apply_scan_result(generation, entries, error));
        assert_eq!(explorer.entries().len(), 1);
        assert_eq!(explorer.entries()[0].name, "fresh.txt");
    }

    #[cfg(unix)]
    #[test]
    fn does_not_recurse_through_a_symlink_cycle() {
        use std::os::unix::fs::symlink;

        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("child")).unwrap();
        symlink(root.path(), root.path().join("child/back")).unwrap();
        let mut explorer = FileExplorerState::default();
        let _ = explorer.set_root(Some(root.path().to_path_buf()));
        let scan = explorer.refresh();
        let (generation, entries, error) = scan.run();
        assert!(explorer.apply_scan_result(generation, entries, error));
        let scan = explorer.toggle_dir(&root.path().join("child"));
        let (generation, entries, error) = scan.run();
        assert!(explorer.apply_scan_result(generation, entries, error));
        assert!(explorer.entries().iter().any(|entry| entry.name == "back"));
        assert!(explorer.entries().len() < 4);
    }

    #[test]
    fn caps_each_directory_at_400_entries_and_expansion_at_depth_eight() {
        let root = tempfile::tempdir().unwrap();
        for index in 0..405 {
            fs::write(root.path().join(format!("file-{index:03}.txt")), "").unwrap();
        }

        let mut explorer = FileExplorerState::default();
        let _ = explorer.set_root(Some(root.path().to_path_buf()));
        let scan = explorer.refresh();
        let (generation, entries, error) = scan.run();
        explorer.apply_scan_result(generation, entries, error);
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
        let _ = deep_explorer.set_root(Some(deep_root.path().to_path_buf()));
        let scan = deep_explorer.refresh();
        let (generation, entries, error) = scan.run();
        deep_explorer.apply_scan_result(generation, entries, error);
        for depth in 0..8 {
            let components = (0..=depth)
                .map(|index| format!("d{index}"))
                .collect::<PathBuf>();
            let scan = deep_explorer.toggle_dir(&deep_root.path().join(components));
            let (generation, entries, error) = scan.run();
            deep_explorer.apply_scan_result(generation, entries, error);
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
