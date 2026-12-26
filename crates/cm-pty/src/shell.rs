//! Shell discovery and launch specification assembly.

use std::collections::HashMap;
use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

/// A complete process description consumed by [`crate::conpty::PtyProcess`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PtySpawnSpec {
    pub exe: String,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
    pub env: HashMap<String, String>,
}

impl PtySpawnSpec {
    pub fn new(exe: impl Into<String>) -> Self {
        Self {
            exe: exe.into(),
            args: Vec::new(),
            cwd: None,
            env: HashMap::new(),
        }
    }
}

/// A shell discovered on the current machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellInfo {
    pub key: String,
    pub executable: PathBuf,
}

/// Convert a Windows drive path to WSL's default mount path.
pub fn windows_path_to_wsl(path: &str) -> Option<String> {
    let path = path.trim().strip_prefix(r"\\?\").unwrap_or(path.trim());
    let bytes = path.as_bytes();
    if bytes.len() < 3 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' {
        return None;
    }
    let rest = &path[2..];
    if !rest.starts_with(['\\', '/']) {
        return None;
    }
    let tail = rest.replace('\\', "/").trim_start_matches('/').to_string();
    let drive = path[..1].to_ascii_lowercase();
    Some(if tail.is_empty() {
        format!("/mnt/{drive}")
    } else {
        format!("/mnt/{drive}/{tail}")
    })
}

/// Normalize a verbatim WSL UNC path while preserving ordinary UNC paths.
pub fn normalize_wsl_unc_path(path: &str) -> String {
    let normalized = path.trim().replace('/', "\\");
    let lower = normalized.to_ascii_lowercase();
    const VERBATIM_UNC: &str = r"\\?\unc\";
    if lower.starts_with(VERBATIM_UNC)
        && ["wsl.localhost\\", "wsl$\\"]
            .iter()
            .any(|host| lower[VERBATIM_UNC.len()..].starts_with(host))
    {
        return format!(r"\\{}", &normalized[VERBATIM_UNC.len()..]);
    }
    normalized
}

/// Parse a WSL UNC path into a distribution name and Linux path.
pub fn parse_wsl_unc_path(path: &str) -> Option<(String, String)> {
    let normalized = normalize_wsl_unc_path(path);
    let lower = normalized.to_ascii_lowercase();
    let prefix = if lower.starts_with(r"\\wsl.localhost\") {
        r"\\wsl.localhost\"
    } else if lower.starts_with(r"\\wsl$\") {
        r"\\wsl$\"
    } else {
        return None;
    };
    let tail = &normalized[prefix.len()..];
    let (distro, path) = match tail.split_once('\\') {
        Some((distro, path)) => (distro, path),
        None => (tail, ""),
    };
    if distro.is_empty() {
        return None;
    }
    let path = if path.is_empty() { "/".to_owned() } else { format!("/{}", path.replace('\\', "/")) };
    Some((distro.to_string(), path))
}

/// Detect the shell executables available to the current user.
pub fn detect_shells() -> Vec<ShellInfo> {
    [
        ("pwsh", "pwsh.exe"),
        ("powershell", "powershell.exe"),
        ("cmd", "cmd.exe"),
        ("gitbash", "bash.exe"),
        ("wsl", "wsl.exe"),
    ]
    .into_iter()
    .filter_map(|(key, executable)| {
        let path = if key == "gitbash" {
            resolve_git_bash()
        } else {
            resolve_executable(executable)
        }?;
        Some(ShellInfo {
            key: key.to_string(),
            executable: path,
        })
    })
    .filter(|shell| shell.key != "wsl" || wsl_available())
    .collect()
}

/// Controls how interactive shell command history (`↑` / PSReadLine / Bash `HISTFILE`) is scoped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShellHistoryMode {
    /// Tab-local in-memory history only; never reads or writes global history files.
    Session,
    /// Dedicated per-project history file so each project keeps its own persistent history.
    Project(PathBuf),
    /// Native OS / shell global history behavior.
    Global,
}

/// Apply shell command history isolation to a built [`PtySpawnSpec`].
pub fn apply_shell_history_isolation(
    spec: &mut PtySpawnSpec,
    shell_key: &str,
    mode: &ShellHistoryMode,
) {
    if matches!(mode, ShellHistoryMode::Global) {
        return;
    }
    let key = normalize_shell_key(shell_key);
    let effective = if key.contains(['\\', '/']) {
        Path::new(&key)
            .file_name()
            .and_then(|n| n.to_str())
            .map(normalize_shell_key)
            .unwrap_or(key)
    } else {
        key
    };
    match effective.as_str() {
        "pwsh" | "powershell" => {
            let filter = "{ param($l) -not $l.Contains('Set-PSReadLineOption -HistorySaveStyle') }";
            let snippet = match mode {
                ShellHistoryMode::Session => {
                    let empty = env::temp_dir().join("clideck-empty-history.txt");
                    let escaped = empty.to_string_lossy().replace('\'', "''");
                    format!(
                        "try {{ Set-PSReadLineOption -HistorySaveStyle SaveNothing -HistorySavePath '{escaped}' -AddToHistoryHandler {filter} }} catch {{}}; $global:__cm_p=$function:prompt; function global:prompt {{ $function:prompt=$global:__cm_p; Remove-Variable __cm_p -Scope Global -EA SilentlyContinue; Clear-History -EA SilentlyContinue; try {{ [Microsoft.PowerShell.PSConsoleReadLine]::ClearHistory() }} catch {{}}; & $function:prompt }}"
                    )
                }
                ShellHistoryMode::Project(path) => {
                    if let Some(parent) = path.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    let escaped = path.to_string_lossy().replace('\'', "''");
                    format!(
                        "try {{ Set-PSReadLineOption -HistorySaveStyle SaveIncrementally -HistorySavePath '{escaped}' -AddToHistoryHandler {filter} }} catch {{}}"
                    )
                }
                ShellHistoryMode::Global => return,
            };
            if let Some(pos) = spec
                .args
                .iter()
                .position(|arg| arg.eq_ignore_ascii_case("-Command"))
            {
                if let Some(existing) = spec.args.get_mut(pos + 1) {
                    *existing = format!("{snippet}; {existing}");
                }
            } else {
                spec.args.extend(["-Command".into(), snippet]);
            }
        }
        "gitbash" | "bash" | "bash.exe" => match mode {
            ShellHistoryMode::Session => {
                spec.env.insert("HISTFILE".into(), "/dev/null".into());
            }
            ShellHistoryMode::Project(path) => {
                if let Some(parent) = path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                spec.env.insert(
                    "HISTFILE".into(),
                    path.to_string_lossy().replace('\\', "/"),
                );
            }
            ShellHistoryMode::Global => {}
        },
        "wsl" | "wsl.exe" => match mode {
            ShellHistoryMode::Session => {
                spec.env.insert("HISTFILE".into(), "/dev/null".into());
                add_wslenv_name(spec, "HISTFILE");
            }
            ShellHistoryMode::Project(path) => {
                spec.env.insert(
                    "HISTFILE".into(),
                    path.to_str()
                        .and_then(windows_path_to_wsl)
                        .unwrap_or_else(|| path.to_string_lossy().replace('\\', "/")),
                );
                add_wslenv_name(spec, "HISTFILE");
            }
            ShellHistoryMode::Global => {}
        },
        _ => {}
    }
}

fn add_wslenv_name(spec: &mut PtySpawnSpec, name: &str) {
    let value = spec.env.entry("WSLENV".into()).or_default();
    let entry = format!("{name}/u");
    if !value.split(':').any(|existing| existing.eq_ignore_ascii_case(&entry)) {
        if !value.is_empty() { value.push(':'); }
        value.push_str(&entry);
    }
}

/// Build an interactive shell launch specification.
pub fn build_shell_launch(
    shell_key: &str,
    cwd: Option<&Path>,
    startup_cmd: Option<&str>,
    env_vars: &HashMap<String, String>,
) -> Result<PtySpawnSpec, String> {
    let key = normalize_shell_key(shell_key);
    let (exe, custom) = resolve_shell_executable(&key)?;
    let startup = startup_cmd.map(str::trim).filter(|value| !value.is_empty());
    let mut spec = PtySpawnSpec::new(exe);
    spec.cwd = cwd.map(Path::to_path_buf);
    spec.env.extend(
        env_vars
            .iter()
            .map(|(key, value)| (key.clone(), value.clone())),
    );
    spec.env
        .entry("TERM".into())
        .or_insert_with(|| "xterm-256color".into());
    spec.env
        .entry("COLORTERM".into())
        .or_insert_with(|| "truecolor".into());

    let dialect = shell_dialect(&key, &spec.exe);
    match dialect.as_str() {
        "cmd" => {
            spec.args.extend(["/D".into(), "/K".into()]);
            if let Some(command) = startup {
                spec.args.push(command.into());
            }
        }
        "pwsh" | "powershell" => {
            spec.args.extend(["-NoLogo".into(), "-NoExit".into()]);
            if let Some(command) = startup {
                spec.args.extend(["-Command".into(), command.into()]);
            }
        }
        "gitbash" => {
            spec.args.extend(["--login".into(), "-i".into()]);
            if let Some(command) = startup {
                spec.args
                    .extend(["-c".into(), format!("{command}\nexec bash --login -i")]);
            }
        }
        "wsl" => {
            if let Some(cwd_text) = cwd.and_then(|path| path.to_str()) {
                if let Some((distro, linux_path)) = parse_wsl_unc_path(cwd_text) {
                    spec.args
                        .extend(["--distribution".into(), distro, "--cd".into(), linux_path]);
                    spec.cwd = None;
                } else if let Some(linux_path) = windows_path_to_wsl(cwd_text) {
                    spec.args.extend(["--cd".into(), linux_path]);
                    spec.cwd = None;
                } else if cwd_text.starts_with('/') {
                    spec.args.extend(["--cd".into(), cwd_text.into()]);
                    spec.cwd = None;
                }
            }
            let mut forwarded = spec
                .env
                .keys()
                .filter(|key| !key.eq_ignore_ascii_case("WSLENV"))
                .map(|key| format!("{key}/u"))
                .collect::<Vec<_>>();
            for existing in spec.env.iter().filter_map(|(key, value)| key.eq_ignore_ascii_case("WSLENV").then_some(value)) {
                forwarded.extend(existing.split(':').filter(|value| !value.is_empty()).map(str::to_owned));
            }
            spec.env.retain(|key, _| !key.eq_ignore_ascii_case("WSLENV"));
            forwarded.sort_unstable();
            forwarded.dedup();
            spec.env.insert("WSLENV".into(), forwarded.join(":"));
            if let Some(command) = startup {
                spec.args.extend([
                    "--exec".into(),
                    "bash".into(),
                    "--login".into(),
                    "-i".into(),
                    "-c".into(),
                    format!("{command}\nexec bash --login -i"),
                ]);
            }
        }
        _ if custom => {
            if let Some(command) = startup {
                spec.args.push(command.into());
            }
        }
        _ => {
            if let Some(command) = startup {
                spec.args.push(command.into());
            }
        }
    }
    Ok(spec)
}

fn shell_dialect(key: &str, executable: &str) -> String {
    let name = Path::new(executable)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(executable)
        .to_ascii_lowercase();
    match key.to_ascii_lowercase().as_str() {
        "cmd" | "pwsh" | "powershell" | "gitbash" | "wsl" => key.to_ascii_lowercase(),
        _ if name == "bash.exe" || name == "bash" => "gitbash".into(),
        _ if name == "wsl.exe" || name == "wsl" => "wsl".into(),
        _ if name == "cmd.exe" || name == "cmd" => "cmd".into(),
        _ if name == "pwsh.exe" || name == "pwsh" => "pwsh".into(),
        _ if name == "powershell.exe" || name == "powershell" => "powershell".into(),
        _ => key.to_ascii_lowercase(),
    }
}

fn normalize_shell_key(shell_key: &str) -> String {
    let trimmed = shell_key.trim();
    if trimmed.contains(['\\', '/']) {
        return trimmed.to_string();
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "pwsh.exe" => "pwsh".into(),
        "powershell.exe" => "powershell".into(),
        "cmd.exe" => "cmd".into(),
        "wsl.exe" => "wsl".into(),
        other => other.into(),
    }
}

fn resolve_shell_executable(shell_key: &str) -> Result<(String, bool), String> {
    if shell_key.contains(['\\', '/']) {
        let path = PathBuf::from(shell_key);
        return path
            .is_file()
            .then(|| (path.to_string_lossy().into_owned(), true))
            .ok_or_else(|| format!("Shell executable not found: {shell_key}"));
    }
    let executable = match shell_key {
        "pwsh" => "pwsh.exe".into(),
        "powershell" | "" => "powershell.exe".into(),
        "cmd" => "cmd.exe".into(),
        "gitbash" => resolve_git_bash().ok_or_else(|| "Git Bash executable not found. Please install Git for Windows or add Git Bash to PATH.".to_string())?.to_string_lossy().into_owned(),
        "wsl" => "wsl.exe".into(),
        other => return Err(format!("Unsupported shell: {other}")),
    };
    Ok((executable, false))
}

fn resolve_git_bash() -> Option<PathBuf> {
    [
        r"C:\Program Files\Git\bin\bash.exe",
        r"C:\Program Files\Git\usr\bin\bash.exe",
        r"C:\Program Files (x86)\Git\bin\bash.exe",
        r"C:\Program Files (x86)\Git\usr\bin\bash.exe",
    ]
    .into_iter()
    .map(PathBuf::from)
    .find(|path| path.is_file())
    .or_else(|| {
        env::var_os("PATH").and_then(|path| {
            env::split_paths(&path)
                .filter(|dir| {
                    let normalized = dir
                        .to_string_lossy()
                        .replace('\\', "/")
                        .to_ascii_lowercase();
                    normalized.ends_with("/git/bin") || normalized.ends_with("/git/usr/bin")
                })
                .map(|dir| dir.join("bash.exe"))
                .find(|path| path.is_file())
        })
    })
}

fn resolve_executable(name: &str) -> Option<PathBuf> {
    let direct = PathBuf::from(name);
    if direct.is_file() {
        return Some(direct);
    }
    if let Some(path) = env::var_os("PATH") {
        if let Some(found) = env::split_paths(&path)
            .map(|dir| dir.join(name))
            .find(|path| path.is_file())
        {
            return Some(found);
        }
    }
    if name.eq_ignore_ascii_case("powershell.exe") {
        return env::var_os("SystemRoot")
            .map(PathBuf::from)
            .map(|root| root.join(r"System32\WindowsPowerShell\v1.0").join(name))
            .filter(|path| path.is_file());
    }
    None
}

fn wsl_available() -> bool {
    let mut command = Command::new("wsl.exe");
    command.args(["-l", "-q"]);
    configure_hidden(&mut command);
    let Some(mut child) = command
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()
    else {
        return false;
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(25)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

fn configure_hidden(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_drive_paths_and_rejects_relative_drive_paths() {
        assert_eq!(
            windows_path_to_wsl(r"D:\work\project").as_deref(),
            Some("/mnt/d/work/project")
        );
        assert_eq!(
            windows_path_to_wsl("E:/data").as_deref(),
            Some("/mnt/e/data")
        );
        assert_eq!(windows_path_to_wsl("C:relative"), None);
    }

    #[test]
    fn parses_wsl_unc_paths_and_verbatim_prefixes() {
        assert_eq!(
            parse_wsl_unc_path(r"\\wsl.localhost\Ubuntu Test\home\dev\project"),
            Some(("Ubuntu Test".into(), "/home/dev/project".into()))
        );
        assert_eq!(
            parse_wsl_unc_path(r"\\?\UNC\wsl$\Debian\root\work"),
            Some(("Debian".into(), "/root/work".into()))
        );
        assert_eq!(parse_wsl_unc_path(r"\\server\share\work"), None);
    }

    #[test]
    fn builds_shell_specs_with_environment_and_spaces() {
        let env = HashMap::from([(String::from("PROJECT_MODE"), String::from("test value"))]);
        let spec = build_shell_launch(
            "cmd",
            Some(Path::new(r"C:\my project")),
            Some("echo HELLO"),
            &env,
        )
        .unwrap();
        assert_eq!(spec.args, ["/D", "/K", "echo HELLO"]);
        assert_eq!(spec.cwd.as_deref(), Some(Path::new(r"C:\my project")));
        assert_eq!(
            spec.env.get("PROJECT_MODE").map(String::as_str),
            Some("test value")
        );
        assert_eq!(
            spec.env.get("TERM").map(String::as_str),
            Some("xterm-256color")
        );
    }

    #[test]
    fn assembles_powershell_and_wsl_interactive_startup() {
        let powershell =
            build_shell_launch("pwsh", None, Some("codex --yolo"), &HashMap::new()).unwrap();
        assert_eq!(
            powershell.args,
            ["-NoLogo", "-NoExit", "-Command", "codex --yolo"]
        );
        let wsl = build_shell_launch(
            "wsl",
            Some(Path::new(r"\\wsl.localhost\Ubuntu Test\home\dev\repo")),
            Some("codex"),
            &HashMap::new(),
        )
        .unwrap();
        assert_eq!(
            wsl.args,
            [
                "--distribution",
                "Ubuntu Test",
                "--cd",
                "/home/dev/repo",
                "--exec",
                "bash",
                "--login",
                "-i",
                "-c",
                "codex\nexec bash --login -i"
            ]
        );
    }

    #[test]
    fn custom_shell_paths_are_supported() {
        let path = std::env::current_exe().unwrap();
        let spec = build_shell_launch(
            path.to_str().unwrap(),
            None,
            Some("--probe"),
            &HashMap::new(),
        )
        .unwrap();
        assert_eq!(spec.args, ["--probe"]);
    }

    #[test]
    fn accepts_windows_exe_aliases_for_splits() {
        let pwsh = build_shell_launch("pwsh.exe", None, None, &HashMap::new()).unwrap();
        assert_eq!(pwsh.exe, "pwsh.exe");
        assert_eq!(pwsh.args, ["-NoLogo", "-NoExit"]);

        let ps = build_shell_launch("powershell.exe", None, None, &HashMap::new()).unwrap();
        assert_eq!(ps.exe, "powershell.exe");
        assert_eq!(ps.args, ["-NoLogo", "-NoExit"]);

        let cmd = build_shell_launch("cmd.exe", None, None, &HashMap::new()).unwrap();
        assert_eq!(cmd.exe, "cmd.exe");
        assert_eq!(cmd.args, ["/D", "/K"]);
    }

    #[test]
    fn wsl_environment_forwards_existing_entries_without_self_reference() {
        for key in ["WSLENV", "wslenv"] {
            let env = HashMap::from([
                (key.into(), "KEEP/u:PATH/p".into()),
                ("PROJECT_MODE".into(), "test".into()),
            ]);
            let spec = build_shell_launch("wsl", None, None, &env).unwrap();
            let forwarded = spec.env.get("WSLENV").unwrap();
            assert!(forwarded.split(':').any(|entry| entry == "KEEP/u"));
            assert!(forwarded.split(':').any(|entry| entry == "PATH/p"));
            assert!(forwarded.split(':').any(|entry| entry == "PROJECT_MODE/u"));
            assert!(!forwarded.split(':').any(|entry| entry.split('/').next().unwrap().eq_ignore_ascii_case("WSLENV")));
            assert_eq!(spec.env.keys().filter(|key| key.eq_ignore_ascii_case("WSLENV")).count(), 1);
        }
    }

    #[test]
    fn history_isolation_configures_powershell_and_gitbash() {
        let env = HashMap::new();
        let mut blank_pwsh = build_shell_launch("pwsh", None, None, &env).unwrap();
        apply_shell_history_isolation(&mut blank_pwsh, "pwsh", &ShellHistoryMode::Session);
        assert_eq!(blank_pwsh.args[2], "-Command");
        assert!(blank_pwsh.args[3].contains("SaveNothing"));
        assert!(blank_pwsh.args[3].contains("clideck-empty-history.txt"));

        let mut cmd_pwsh = build_shell_launch("pwsh", None, Some("codex"), &env).unwrap();
        let hist = PathBuf::from(r"C:\tmp\proj-1.txt");
        apply_shell_history_isolation(&mut cmd_pwsh, "pwsh", &ShellHistoryMode::Project(hist));
        assert_eq!(cmd_pwsh.args[2], "-Command");
        assert!(cmd_pwsh.args[3].contains("SaveIncrementally"));
        assert!(cmd_pwsh.args[3].ends_with("; codex"));

        let mut global_pwsh = build_shell_launch("pwsh", None, None, &env).unwrap();
        apply_shell_history_isolation(&mut global_pwsh, "pwsh", &ShellHistoryMode::Global);
        assert_eq!(global_pwsh.args, ["-NoLogo", "-NoExit"]);

        let mut bash_spec = PtySpawnSpec::new("bash.exe");
        apply_shell_history_isolation(&mut bash_spec, "gitbash", &ShellHistoryMode::Session);
        assert_eq!(
            bash_spec.env.get("HISTFILE").map(String::as_str),
            Some("/dev/null")
        );
    }
}
