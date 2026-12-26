//! Safe linked-folder validation, NTFS directory junction management, and `.git/info/exclude` protection.

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

pub type LinkedDirProjectConfig = (PathBuf, Vec<String>, bool);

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
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | '&' | '%' | '^' => '_',
            c if c.is_control() => '_',
            other => other,
        })
        .collect::<String>();
    let mut base = base.trim_end_matches(['.', ' ']).to_owned();
    let stem = base.split('.').next().unwrap_or_default().to_ascii_uppercase();
    if matches!(stem.as_str(), "CON" | "NUL" | "PRN" | "AUX")
        || ["COM", "LPT"].iter().any(|prefix| {
            stem.strip_prefix(prefix).is_some_and(|number| {
                matches!(number, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9")
            })
        })
    {
        base.insert(0, '_');
    }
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

    if desired.is_empty() {
        cleanup_junction_root(&mount_root)?;
        return Ok(());
    }
    ensure_git_info_exclude(primary_dir, LINKED_MOUNT_DIR_NAME);
    validate_mount_root(&mount_root)?;
    fs::create_dir_all(&mount_root)?;

    let desired_keys: HashSet<String> = desired
        .iter()
        .map(|(name, _)| name.to_ascii_lowercase())
        .collect();

    // Remove stale junctions only (never remove real non-reparse directories).
    if let Ok(entries) = fs::read_dir(&mount_root) {
        for entry in entries.flatten() {
            let path = entry.path();
            let key = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if !desired_keys.contains(&key) && is_safe_link(&path) {
                let _ = remove_junction_only(&path);
            }
        }
    }

    for (leaf, target) in desired {
        let link_path = mount_root.join(&leaf);
        if fs::symlink_metadata(&link_path).is_ok() {
            if is_safe_link(&link_path) {
                if junction_target(&link_path).is_some_and(|current| path_key(&current) == path_key(&target)) {
                    continue;
                }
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

pub fn aggregate_mounted_linked_dirs(
    shared_dir: &Path,
    projects: &[LinkedDirProjectConfig],
) -> Vec<String> {
    let shared_key = path_key(shared_dir);
    let mut seen = HashSet::new();
    let mut linked_dirs = Vec::new();
    for (project_dir, dirs, enabled) in projects {
        if !enabled || path_key(project_dir) != shared_key {
            continue;
        }
        for dir in dirs {
            let trimmed = dir.trim();
            if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
                continue;
            }
            let key = path_key(Path::new(trimmed));
            if seen.insert(key) {
                linked_dirs.push(trimmed.to_owned());
            }
        }
    }
    linked_dirs
}

pub fn sync_linked_junctions_for_shared_dir(
    shared_dir: &Path,
    projects: &[LinkedDirProjectConfig],
) -> std::io::Result<()> {
    let linked_dirs = aggregate_mounted_linked_dirs(shared_dir, projects);
    sync_linked_junctions(shared_dir, &linked_dirs, !linked_dirs.is_empty())
}

fn cleanup_junction_root(mount_root: &Path) -> std::io::Result<()> {
    validate_mount_root(mount_root)?;
    match fs::symlink_metadata(mount_root) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    }
    if let Ok(entries) = fs::read_dir(mount_root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if is_safe_link(&path) {
                let _ = remove_junction_only(&path);
            }
        }
    }
    // Remove `.clideck-links` only if completely empty.
    let _ = fs::remove_dir(mount_root);
    Ok(())
}

fn validate_mount_root(mount_root: &Path) -> std::io::Result<()> {
    match fs::symlink_metadata(mount_root) {
        Ok(metadata) if metadata.file_type().is_symlink() => Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "linked mount root is a symlink")),
        Ok(metadata) => {
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                if metadata.file_attributes() & 0x0400 != 0 {
                    return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "linked mount root is a reparse point"));
                }
            }
            #[cfg(not(windows))]
            let _ = metadata;
            Ok(())
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn is_safe_link(path: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x0400 != 0
            && reparse_tag(path).is_some_and(|tag| tag == 0xA0000003 || tag == 0xA000000C)
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

fn remove_junction_only(path: &Path) -> std::io::Result<()> {
    // On Windows, `fs::remove_dir` removes the junction reparse point itself without touching target contents.
    #[cfg(windows)]
    {
        if is_safe_link(path) { fs::remove_dir(path) } else { Ok(()) }
    }
    #[cfg(not(windows))]
    {
        if is_safe_link(path) { fs::remove_file(path) } else { Ok(()) }
    }
}

#[cfg(windows)]
fn create_dir_junction(link: &Path, target: &Path) -> std::io::Result<()> {
    use std::{ffi::c_void, os::windows::ffi::OsStrExt, ptr::null_mut};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateDirectoryW(path: *const u16, security: *mut c_void) -> i32;
        fn CreateFileW(path: *const u16, access: u32, share: u32, security: *mut c_void, creation: u32, flags: u32, template: *mut c_void) -> *mut c_void;
        fn DeviceIoControl(handle: *mut c_void, code: u32, input: *mut c_void, input_size: u32, output: *mut c_void, output_size: u32, returned: *mut u32, overlapped: *mut c_void) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }
    let link_wide: Vec<u16> = link.as_os_str().encode_wide().chain([0]).collect();
    let target = strip_verbatim_prefix(&fs::canonicalize(target)?);
    let raw_target = target.to_string_lossy().replace('/', "\\");
    let is_unc = raw_target.starts_with("\\\\");
    let raw_target = raw_target.trim_start_matches('\\');
    let target_text = format!(
        "{}{}",
        if is_unc { "\\\\" } else { "" },
        raw_target.replace("\\\\", "\\")
    );
    let native_target = if let Some(unc) = target_text.strip_prefix("\\\\") {
        format!("\\??\\UNC\\{unc}")
    } else {
        format!("\\??\\{target_text}")
    };
    let substitute: Vec<u16> = native_target.encode_utf16().collect();
    let print_name: Vec<u16> = target_text.encode_utf16().collect();
    let path_bytes = (substitute.len() + 1 + print_name.len() + 1) * 2;
    let data_length = 8 + path_bytes;
    if data_length > u16::MAX as usize {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "junction target path is too long"));
    }
    let mut buffer = vec![0u8; 8 + data_length];
    buffer[0..4].copy_from_slice(&0xA0000003u32.to_le_bytes());
    buffer[4..6].copy_from_slice(&(data_length as u16).to_le_bytes());
    buffer[8..10].copy_from_slice(&0u16.to_le_bytes());
    buffer[10..12].copy_from_slice(&((substitute.len() * 2) as u16).to_le_bytes());
    buffer[12..14].copy_from_slice(&(((substitute.len() + 1) * 2) as u16).to_le_bytes());
    buffer[14..16].copy_from_slice(&((print_name.len() * 2) as u16).to_le_bytes());
    for (index, unit) in substitute.iter().chain([&0u16]).chain(print_name.iter()).chain([&0u16]).enumerate() {
        let offset = 16 + index * 2;
        buffer[offset..offset + 2].copy_from_slice(&unit.to_le_bytes());
    }
    unsafe {
        if CreateDirectoryW(link_wide.as_ptr(), null_mut()) == 0 {
            return Err(std::io::Error::last_os_error());
        }
        let handle = CreateFileW(link_wide.as_ptr(), 0x40000000, 7, null_mut(), 3, 0x02000000 | 0x00200000, null_mut());
        if handle as isize == -1 {
            let error = std::io::Error::last_os_error();
            let _ = fs::remove_dir(link);
            return Err(error);
        }
        let mut returned = 0;
        let ok = DeviceIoControl(handle, 0x000900A4, buffer.as_mut_ptr().cast(), buffer.len() as u32, null_mut(), 0, &mut returned, null_mut());
        let error = (ok == 0).then(|| {
            let error = std::io::Error::last_os_error();
            std::io::Error::new(error.kind(), format!("{error}; target={target_text:?}; substitute={native_target:?}; data_length={data_length}"))
        });
        CloseHandle(handle);
        if let Some(error) = error {
            let _ = fs::remove_dir(link);
            return Err(error);
        }
    }
    Ok(())
}

#[cfg(windows)]
fn reparse_tag(path: &Path) -> Option<u32> {
    use std::{ffi::c_void, os::windows::ffi::OsStrExt, ptr::null_mut};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateFileW(path: *const u16, access: u32, share: u32, security: *mut c_void, creation: u32, flags: u32, template: *mut c_void) -> *mut c_void;
        fn DeviceIoControl(handle: *mut c_void, code: u32, input: *mut c_void, input_size: u32, output: *mut c_void, output_size: u32, returned: *mut u32, overlapped: *mut c_void) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    unsafe {
        let handle = CreateFileW(wide.as_ptr(), 0, 7, null_mut(), 3, 0x02000000 | 0x00200000, null_mut());
        if handle as isize == -1 { return None; }
        let mut buffer = [0u8; 16 * 1024];
        let mut returned = 0;
        let ok = DeviceIoControl(handle, 0x000900A8, null_mut(), 0, buffer.as_mut_ptr().cast(), buffer.len() as u32, &mut returned, null_mut());
        CloseHandle(handle);
        (ok != 0 && returned >= 4).then(|| u32::from_le_bytes(buffer[..4].try_into().unwrap()))
    }
}

#[cfg(not(windows))]
fn junction_target(_path: &Path) -> Option<PathBuf> { None }

#[cfg(windows)]
fn junction_target(path: &Path) -> Option<PathBuf> {
    use std::{ffi::c_void, os::windows::ffi::OsStrExt, ptr::null_mut};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateFileW(path: *const u16, access: u32, share: u32, security: *mut c_void, creation: u32, flags: u32, template: *mut c_void) -> *mut c_void;
        fn DeviceIoControl(handle: *mut c_void, code: u32, input: *mut c_void, input_size: u32, output: *mut c_void, output_size: u32, returned: *mut u32, overlapped: *mut c_void) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    unsafe {
        let handle = CreateFileW(wide.as_ptr(), 0, 7, null_mut(), 3, 0x02000000 | 0x00200000, null_mut());
        if handle as isize == -1 { return None; }
        let mut buffer = [0u8; 16 * 1024];
        let mut returned = 0;
        let ok = DeviceIoControl(handle, 0x000900A8, null_mut(), 0, buffer.as_mut_ptr().cast(), buffer.len() as u32, &mut returned, null_mut());
        CloseHandle(handle);
        if ok == 0 || returned < 16 || u32::from_le_bytes(buffer[..4].try_into().ok()?) != 0xA0000003 { return None; }
        let offset = u16::from_le_bytes(buffer[8..10].try_into().ok()?) as usize;
        let length = u16::from_le_bytes(buffer[10..12].try_into().ok()?) as usize;
        let start = 16usize.checked_add(offset)?;
        let end = start.checked_add(length)?;
        if end > returned as usize { return None; }
        let units: Vec<u16> = buffer[start..end].chunks_exact(2).map(|chunk| u16::from_le_bytes([chunk[0], chunk[1]])).collect();
        let value = String::from_utf16(&units).ok()?.strip_prefix("\\??\\")?.to_owned();
        Some(PathBuf::from(value))
    }
}

#[cfg(not(windows))]
fn create_dir_junction(link: &Path, target: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

/// Append `.clideck-links/` to the repository's local `.git/info/exclude` if `primary_dir` is a Git repo.
fn ensure_git_info_exclude(primary_dir: &Path, entry_name: &str) {
    let Some((git_dir, repo_root)) = find_git_dir(primary_dir) else { return; };
    let Ok(relative) = primary_dir.strip_prefix(repo_root) else { return; };
    let relative = relative.to_string_lossy().replace('\\', "/");
    let info_dir = git_dir.join("info");
    if fs::create_dir_all(&info_dir).is_err() {
        return;
    }
    let exclude_path = info_dir.join("exclude");
    let existing = fs::read_to_string(&exclude_path).unwrap_or_default();
    let needle = if relative.is_empty() { format!("{entry_name}/") } else { format!("{relative}/{entry_name}/") };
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
    let _ = crate::atomic_file::write_atomic(&exclude_path, updated.as_bytes(), "git-exclude");
}

fn find_git_dir(primary_dir: &Path) -> Option<(PathBuf, PathBuf)> {
    for repo_root in primary_dir.ancestors() {
        let marker = repo_root.join(".git");
        let metadata = match fs::symlink_metadata(&marker) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return None,
        };
        let mut git_dir = if metadata.is_dir() { marker } else if metadata.is_file() {
            let contents = fs::read_to_string(&marker).ok()?;
            let target = contents.trim().strip_prefix("gitdir:")?.trim();
            if target.is_empty() || target.contains(['\0', '\r', '\n']) || target.starts_with(['\\', '/']) || target.starts_with("//") || target.starts_with(r"\\?\") || target.starts_with(r"\\.\") { return None; }
            repo_root.join(target)
        } else { return None; };
        if let Ok(common) = fs::read_to_string(git_dir.join("commondir")) {
            let common = common.trim();
            if !common.is_empty() && !common.contains(['\0', '\r', '\n']) && !common.starts_with(['\\', '/']) {
                git_dir = git_dir.join(common);
            }
        }
        return Some((git_dir, repo_root.to_path_buf()));
    }
    None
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

    #[test]
    fn shared_directory_aggregation_keeps_mounts_from_other_enabled_projects() {
        let shared = PathBuf::from("C:/shared");
        let configs = vec![
            (shared.clone(), vec!["C:/docs".into()], true),
            (shared.clone(), vec!["C:/stale".into()], false),
            (PathBuf::from("C:/other"), vec!["C:/ignored".into()], true),
        ];
        assert_eq!(aggregate_mounted_linked_dirs(&shared, &configs), ["C:/docs"]);
    }

    #[test]
    fn mount_leaf_sanitizes_windows_devices_controls_and_trailing_dots() {
        let mut used = HashSet::new();
        assert_eq!(mount_leaf_name(Path::new("C:/CON."), &mut used), "_CON");
        assert_eq!(mount_leaf_name(Path::new("C:/docs&refs. "), &mut used), "docs_refs");
        assert_eq!(mount_leaf_name(Path::new("C:/bad\nname"), &mut used), "bad_name");
    }
}
