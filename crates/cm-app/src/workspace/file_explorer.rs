use super::clipboard_media::is_image_path;
use std::{collections::HashSet, fs, path::{Path, PathBuf}};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExplorerFileKind { Folder, Markdown, Image, Code, Text, Binary }

pub(crate) fn classify_path(path: &Path, is_dir: bool) -> ExplorerFileKind {
    if is_dir { return ExplorerFileKind::Folder; }
    let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
    if matches!(ext.as_str(), "md" | "markdown" | "mdx") { ExplorerFileKind::Markdown }
    else if is_image_path(path) { ExplorerFileKind::Image }
    else if matches!(ext.as_str(), "rs" | "toml" | "json" | "jsonc" | "yaml" | "yml" | "ts" | "tsx" | "js" | "jsx" | "py" | "sh" | "ps1" | "cmd" | "bat" | "c" | "cpp" | "h" | "hpp" | "go" | "java" | "kt" | "css" | "html" | "xml" | "sql" | "lua" | "iss" | "lock") { ExplorerFileKind::Code }
    else { ExplorerFileKind::Text }
}

#[derive(Clone, Debug)]
pub(crate) struct ExplorerEntry { pub name: String, pub path: PathBuf, pub is_dir: bool, pub kind: ExplorerFileKind, pub size_bytes: u64, pub depth: usize, pub expanded: bool, pub dimmed: bool }

#[derive(Default)]
pub(crate) struct FileExplorerState { root: Option<PathBuf>, expanded: HashSet<PathBuf>, entries: Vec<ExplorerEntry>, last_error: Option<String> }

fn noisy(name: &str) -> bool { matches!(name.to_ascii_lowercase().as_str(), ".git" | "target" | "node_modules" | ".venv" | "venv" | "__pycache__" | "dist" | "build" | ".next" | ".cache") }
impl FileExplorerState {
    pub fn set_root(&mut self, cwd: Option<PathBuf>) { if self.root != cwd { self.root = cwd; self.expanded.clear(); self.refresh(); } }
    pub fn clear(&mut self) { self.root = None; self.expanded.clear(); self.expanded.shrink_to_fit(); self.entries.clear(); self.entries.shrink_to_fit(); self.last_error = None; }
    pub fn refresh(&mut self) { self.entries.clear(); self.last_error = None; if let Some(root) = self.root.clone() { self.read_dir(&root, 0); } }
    fn read_dir(&mut self, dir: &Path, depth: usize) {
        let iter = match fs::read_dir(dir) { Ok(i) => i, Err(e) => { self.last_error = Some(format!("{}: {e}", dir.display())); return; } };
        let mut children = Vec::new();
        for entry in iter {
            let entry = match entry { Ok(e) => e, Err(e) => { self.last_error = Some(format!("{}: {e}", dir.display())); continue; } };
            let metadata = match entry.metadata() { Ok(m) => m, Err(e) => { self.last_error = Some(format!("{}: {e}", entry.path().display())); continue; } };
            let name = entry.file_name().to_string_lossy().into_owned();
            let is_dir = metadata.is_dir(); let dimmed = is_dir && noisy(&name); let path = entry.path();
            children.push(ExplorerEntry { kind: classify_path(&path, is_dir), expanded: is_dir && self.expanded.contains(&path), name, path, is_dir, size_bytes: if is_dir { 0 } else { metadata.len() }, depth, dimmed });
        }
        children.sort_by(|a,b| { let rank = |e: &ExplorerEntry| if !e.is_dir { 2 } else if e.dimmed { 1 } else { 0 }; rank(a).cmp(&rank(b)).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())).then_with(|| a.name.cmp(&b.name)) });
        for entry in children.into_iter().take(400) { let recurse = entry.expanded && depth < 8; let path = entry.path.clone(); self.entries.push(entry); if recurse { self.read_dir(&path, depth + 1); } }
    }
    pub fn toggle_dir(&mut self, dir: &Path) { if !self.expanded.remove(dir) { self.expanded.insert(dir.to_path_buf()); } self.refresh(); }
    pub fn entries(&self) -> &[ExplorerEntry] { &self.entries }
    pub fn root(&self) -> Option<&Path> { self.root.as_deref() }
    pub fn last_error(&self) -> Option<&str> { self.last_error.as_deref() }
}
pub(crate) fn format_file_size(bytes: u64) -> String { if bytes < 1024 { return format!("{bytes} B"); } let mut size = bytes as f64; let mut unit = "B"; for next in ["KB", "MB", "GB"] { size /= 1024.0; unit = next; if size < 1024.0 { break; } } format!("{size:.1} {unit}") }

#[cfg(test)]
mod tests {
 use super::*;
 #[test] fn lazy_sort_clear() { let t = tempfile::tempdir().unwrap(); for n in ["z", "A", "target"] { fs::create_dir(t.path().join(n)).unwrap(); } fs::write(t.path().join("a.txt"), "x").unwrap(); fs::write(t.path().join("A").join("inside"), "x").unwrap(); let mut s = FileExplorerState::default(); s.set_root(Some(t.path().to_path_buf())); assert_eq!(s.entries().iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["A", "z", "target", "a.txt"]); assert!(s.entries()[2].dimmed); s.toggle_dir(&t.path().join("A")); assert_eq!(s.entries()[1].name, "inside"); assert_eq!(s.entries()[1].depth, 1); s.toggle_dir(&t.path().join("A")); assert_eq!(s.entries().len(), 4); s.clear(); assert!(s.root().is_none() && s.entries().is_empty() && s.expanded.is_empty() && s.last_error().is_none()); assert_eq!(s.entries.capacity(), 0); }
 #[test] fn sizes() { assert_eq!(format_file_size(0), "0 B"); assert_eq!(format_file_size(512), "512 B"); assert_eq!(format_file_size(4301), "4.2 KB"); assert_eq!(format_file_size(1887437), "1.8 MB"); assert_eq!(format_file_size(1288490189), "1.2 GB"); }
}
