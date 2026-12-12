//! Read the current Git branch directly from .git/HEAD without libgit2 (M1).

use std::{
    fs::{self, File},
    io::{ErrorKind, Read},
    path::Path,
};

pub fn read_git_branch(path: &Path) -> Option<String> {
    let start = if path.is_dir() {
        path
    } else if path.is_file() {
        path.parent()?
    } else {
        return None;
    };
    for directory in start.ancestors().take(5) {
        let marker = directory.join(".git");
        let metadata = match fs::metadata(&marker) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(_) => return None,
        };
        let git_directory = if metadata.is_dir() {
            marker
        } else if metadata.is_file() {
            let contents = read_small_file(&marker)?;
            let target = contents.trim().strip_prefix("gitdir:")?.trim();
            if target.is_empty() || target.contains(['\n', '\r', '\0']) {
                return None;
            }
            directory.join(target)
        } else {
            return None;
        };
        let contents = read_small_file(&git_directory.join("HEAD"))?;
        let head = contents.trim();
        if let Some(branch) = head.strip_prefix("ref: refs/heads/") {
            return (!branch.is_empty() && !branch.chars().any(char::is_whitespace))
                .then(|| branch.to_owned());
        }
        return (matches!(head.len(), 40 | 64)
            && head.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| head[..7].to_owned());
    }
    None
}

fn read_small_file(path: &Path) -> Option<String> {
    let mut contents = String::new();
    File::open(path)
        .ok()?
        .take(8193)
        .read_to_string(&mut contents)
        .ok()?;
    (contents.len() <= 8192).then_some(contents)
}
