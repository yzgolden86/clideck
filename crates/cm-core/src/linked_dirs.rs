//! Safe linked-folder validation, NTFS directory junction management, and `.git/info/exclude` protection.

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

pub const LINKED_MOUNT_DIR_NAME: &str = ".clideck-links";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkedDirError {
    NotFound,
    SameAsPrimary,
    AncestorOrDescendant,
    Duplicate,
}

/// Normalize a path string for deduplication and ancestor checks (strips Windows `\\?\` prefix).
pub fn normalize_dir_path(path: &Path) -> PathBuf {
    let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    strip_verbatim_prefix(&canonical)
}

fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}

fn path_key(path: &Path) -> String {
    let text = normalize_dir_path(path)
        .to_string_lossy()
        .replace('/', "\\");
    let trimmed = text.trim_end_matches('\\');
    if cfg!(windows) {
        trimmed.to_ascii_lowercase()
    } else {
        trimmed.to_owned()
    }
}

fn is_ancestor_or_descendant(a: &Path, b: &Path) -> bool {
    let ka = path_key(a);
    let kb = path_key(b);
    if ka.is_empty() || kb.is_empty() {
        return false;
    }
    if ka == kb {
        return true;
    }
    let a_prefix = format!("{ka}\\");
    let b_prefix = format!("{kb}\\");
    kb.starts_with(&a_prefix) || ka.starts_with(&b_prefix)
}

/// Validate a candidate linked directory against the primary project directory and existing links.
pub fn validate_linked_dir(
    primary_dir: &Path,
    candidate: &Path,
    existing: &[String],
) -> Result<String, LinkedDirError> {
    if !candidate.is_dir() {
        return Err(LinkedDirError::NotFound);
    }
    let normalized_candidate = normalize_dir_path(candidate);
    let candidate_key = path_key(&normalized_candidate);
    if !primary_dir.as_os_str().is_empty() {
        let primary_key = path_key(primary_dir);
        if candidate_key == primary_key {
            return Err(LinkedDirError::SameAsPrimary);
        }
        if is_ancestor_or_descendant(primary_dir, &normalized_candidate) {
            return Err(LinkedDirError::AncestorOrDescendant);
        }
    }
    if existing
        .iter()
        .any(|item| path_key(Path::new(item)) == candidate_key)
    {
        return Err(LinkedDirError::Duplicate);
    }
    Ok(normalized_candidate.to_string_lossy().into_owned())
}

/// Sanitize a linked folder name for mounting inside `.clideck-links/<name>`.
fn mount_leaf_name(target: &Path, used: &mut HashSet<String>) -> String {
    let base = target
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("linked")
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            other => other,
        })
        .collect::<String>();
    let base = if base.is_empty() {
        "linked".to_owned()
    } else {
        base
    };
    let mut candidate = base.clone();
    let mut suffix = 2usize;
    while !used.insert(candidate.to_ascii_lowercase()) {
        candidate = format!("{base}_{suffix}");
        suffix += 1;
    }
    candidate
}

/// Synchronize optional `.clideck-links/` NTFS junctions inside `primary_dir`.
///
/// Safety guarantees:
/// - When `mount_enabled == false` or `linked_dirs.is_empty()`, removes ONLY symlink/junction entries
///   inside `.clideck-links/` and removes `.clideck-links/` if empty. Never deletes real files.
/// - When `mount_enabled == true`, writes `.clideck-links/` into local `.git/info/exclude` (never
///   touches tracked `.gitignore`) and creates non-elevated Windows directory junctions (`mklink /J`).
pub fn sync_linked_junctions(
    primary_dir: &Path,
    linked_dirs: &[String],
    mount_enabled: bool,
) -> std::io::Result<()> {
    if primary_dir.as_os_str().is_empty() || !primary_dir.is_dir() {
        return Ok(());
    }
    let mount_root = primary_dir.join(LINKED_MOUNT_DIR_NAME);

    if !mount_enabled || linked_dirs.is_empty() {
        cleanup_junction_root(&mount_root)?;
        return Ok(());
    }

    ensure_git_info_exclude(primary_dir, LINKED_MOUNT_DIR_NAME);
    fs::create_dir_all(&mount_root)?;

    let mut desired: Vec<(String, PathBuf)> = Vec::new();
    let mut used_names = HashSet::new();
    for raw in linked_dirs {
        let target = PathBuf::from(raw.trim());
        if !target.is_dir() || is_ancestor_or_descendant(primary_dir, &target) {
            continue;
        }
        let leaf = mount_leaf_name(&target, &mut used_names);
        desired.push((leaf, target));
    }

    let desired_keys: HashSet<String> = desired
        .iter()
        .map(|(name, _)| name.to_ascii_lowercase())
        .collect();

    // Remove stale junctions only (never remove real non-reparse directories).
    if let Ok(entries) = fs::read_dir(&mount_root) {
        for entry in entries.flatten() {
            let path = entry.path();
            let key = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if !desired_keys.contains(&key) && is_reparse_or_symlink(&path) {
                let _ = remove_junction_only(&path);
            }
        }
    }

    for (leaf, target) in desired {
        let link_path = mount_root.join(&leaf);
        if link_path.exists() || fs::symlink_metadata(&link_path).is_ok() {
            if is_reparse_or_symlink(&link_path) {
                let _ = remove_junction_only(&link_path);
            } else {
                // Never overwrite a real user directory.
                continue;
            }
        }
        create_dir_junction(&link_path, &target)?;
    }

    Ok(())
}

fn cleanup_junction_root(mount_root: &Path) -> std::io::Result<()> {
    if !mount_root.exists() {
        return Ok(());
    }
    if let Ok(entries) = fs::read_dir(mount_root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if is_reparse_or_symlink(&path) {
                let _ = remove_junction_only(&path);
            }
        }
    }
    // Remove `.clideck-links` only if completely empty.
    let _ = fs::remove_dir(mount_root);
    Ok(())
}

fn is_reparse_or_symlink(path: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
    }
    #[cfg(not(windows))]
    {
        false
    }
}

fn remove_junction_only(path: &Path) -> std::io::Result<()> {
    // On Windows, `fs::remove_dir` removes the junction reparse point itself without touching target contents.
    fs::remove_dir(path)
}

#[cfg(windows)]
fn create_dir_junction(link: &Path, target: &Path) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    let status = std::process::Command::new("cmd.exe")
        .creation_flags(CREATE_NO_WINDOW)
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "mklink /J failed with status {status}"
        )))
    }
}

#[cfg(not(windows))]
fn create_dir_junction(link: &Path, target: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

/// Append `.clideck-links/` to the repository's local `.git/info/exclude` if `primary_dir` is a Git repo.
fn ensure_git_info_exclude(primary_dir: &Path, entry_name: &str) {
    let git_dir = primary_dir.join(".git");
    if !git_dir.is_dir() {
        return;
    }
    let info_dir = git_dir.join("info");
    if fs::create_dir_all(&info_dir).is_err() {
        return;
    }
    let exclude_path = info_dir.join("exclude");
    let existing = fs::read_to_string(&exclude_path).unwrap_or_default();
    let needle = format!("{entry_name}/");
    if existing
        .lines()
        .any(|line| line.trim() == needle || line.trim() == entry_name)
    {
        return;
    }
    let mut updated = existing;
    if !updated.is_empty() && !updated.ends_with('\n') {
        updated.push('\n');
    }
    updated.push_str(&needle);
    updated.push('\n');
    let _ = fs::write(&exclude_path, updated);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_linked_dir_blocks_self_ancestor_descendant_and_duplicates() {
        let root = tempfile::tempdir().unwrap();
        let primary = root.path().join("main-project");
        let child = primary.join("nested");
        let sibling = root.path().join("ref-docs");
        fs::create_dir_all(&child).unwrap();
        fs::create_dir_all(&sibling).unwrap();

        assert_eq!(
            validate_linked_dir(&primary, &primary, &[]),
            Err(LinkedDirError::SameAsPrimary)
        );
        assert_eq!(
            validate_linked_dir(&primary, root.path(), &[]),
            Err(LinkedDirError::AncestorOrDescendant)
        );
        assert_eq!(
            validate_linked_dir(&primary, &child, &[]),
            Err(LinkedDirError::AncestorOrDescendant)
        );
        let ok = validate_linked_dir(&primary, &sibling, &[]).unwrap();
        assert_eq!(
            validate_linked_dir(&primary, &sibling, &[ok]),
            Err(LinkedDirError::Duplicate)
        );
    }

    #[test]
    fn junction_sync_creates_git_exclude_and_unlinks_without_deleting_target_files() {
        let root = tempfile::tempdir().unwrap();
        let primary = root.path().join("primary");
        let linked = root.path().join("shared-refs");
        fs::create_dir_all(primary.join(".git")).unwrap();
        fs::create_dir_all(&linked).unwrap();
        let marker = linked.join("notes.md");
        fs::write(&marker, "# Reference").unwrap();

        let linked_str = normalize_dir_path(&linked).to_string_lossy().into_owned();
        sync_linked_junctions(&primary, &[linked_str.clone()], true).unwrap();

        let mounted = primary.join(LINKED_MOUNT_DIR_NAME).join("shared-refs");
        assert!(mounted.join("notes.md").exists());
        let exclude = fs::read_to_string(primary.join(".git/info/exclude")).unwrap();
        assert!(exclude.contains(".clideck-links/"));

        // Turning mount off must cleanly remove the junction and keep the real target untouched
        sync_linked_junctions(&primary, &[linked_str], false).unwrap();
        assert!(!mounted.exists());
        assert!(!primary.join(LINKED_MOUNT_DIR_NAME).exists());
        assert!(marker.exists());
        assert_eq!(fs::read_to_string(&marker).unwrap(), "# Reference");
    }
}
