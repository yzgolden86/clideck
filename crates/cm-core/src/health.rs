pub fn check_paths_exist(paths: &[String]) -> Vec<bool> {
    paths
        .iter()
        .map(|path| !path.trim().is_empty() && std::path::Path::new(path).exists())
        .collect()
}
