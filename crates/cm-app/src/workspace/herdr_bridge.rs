use super::agent_monitor::AgentStatus;
use cm_pty::shell::PtySpawnSpec;
use serde_json::Value;
use std::{
    collections::{BTreeSet, HashMap},
    env,
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const COMMAND_TIMEOUT: Duration = Duration::from_secs(5);
const UPDATE_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct HerdrServerInfo {
    pub installed: bool,
    pub binary_path: Option<PathBuf>,
    pub version: Option<String>,
    pub running: bool,
    pub live_count: usize,
    pub pid: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HerdrTerminalInfo {
    pub address: String,
    pub agent: String,
    pub cwd: Option<String>,
    pub state: String,
    pub status: Option<String>,
    pub turn: u64,
    pub where_label: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HerdrGroupMode {
    Project,
    Agent,
}

impl HerdrGroupMode {
    pub fn from_setting(value: &str) -> Self {
        match value.trim() {
            "agent" => Self::Agent,
            _ => Self::Project,
        }
    }

    pub fn as_setting(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Agent => "agent",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HerdrSessionGroup {
    pub key: String,
    pub title: String,
    pub tooltip: Option<String>,
    pub brand_key: Option<String>,
    pub sessions: Vec<HerdrTerminalInfo>,
}

pub(crate) fn normalize_path_key(path: &str) -> String {
    let raw = path.trim();
    let windows_style = raw.as_bytes().get(1) == Some(&b':') || raw.contains('\\');
    let mut key = raw.replace('/', "\\");
    while key.ends_with('\\') && key.len() > 1 {
        let drive_root = key.len() == 3
            && key.as_bytes()[0].is_ascii_alphabetic()
            && key.as_bytes()[1] == b':';
        if drive_root {
            break;
        }
        key.pop();
    }
    if cfg!(windows) || windows_style {
        key.make_ascii_lowercase();
    }
    key
}

pub(crate) fn resolve_project_group_label(
    cwd: Option<&str>,
    where_label: Option<&str>,
    projects: &[(String, String)],
    groups: &[(String, String)],
) -> (String, String, Option<String>) {
    if let Some(raw) = cwd.map(str::trim).filter(|path| !path.is_empty()) {
        let norm = normalize_path_key(raw);
        let names: BTreeSet<&str> = projects
            .iter()
            .filter(|(path, _)| normalize_path_key(path) == norm)
            .map(|(_, name)| name.trim())
            .filter(|name| !name.is_empty())
            .collect();
        let group_name = groups
            .iter()
            .filter(|(path, name)| {
                !path.trim().is_empty()
                    && !name.trim().is_empty()
                    && normalize_path_key(path) == norm
            })
            .map(|(_, name)| name.trim())
            .min();
        // Split both separators so Windows paths also resolve correctly in non-Windows tests.
        let basename = raw
            .trim_end_matches(['\\', '/'])
            .rsplit(['\\', '/'])
            .next()
            .filter(|name| !name.is_empty() && !name.ends_with(':'));
        let title = if names.len() == 1 {
            names.first().copied().unwrap_or(raw)
        } else {
            group_name.or(basename).unwrap_or(raw)
        };
        return (format!("proj:{norm}"), title.into(), Some(raw.into()));
    }
    if let Some(label) = where_label.map(str::trim).filter(|label| !label.is_empty()) {
        return (format!("where:{}", label.to_lowercase()), label.into(), None);
    }
    (
        "proj:__unassigned".into(),
        crate::i18n::tr("未分类项目").into(),
        None,
    )
}

pub(crate) fn resolve_agent_display(agent: &str) -> (String, String, String) {
    let short = short_agent_label(agent);
    if let Some(preset) = cm_core::presets::find_preset(&short) {
        if !preset.id.is_empty() {
            return (
                format!("agent:{}", preset.id),
                preset.label.into(),
                preset.id.into(),
            );
        }
    }
    if short.is_empty()
        || matches!(
            short.to_ascii_lowercase().as_str(),
            "shell" | "pwsh" | "powershell" | "cmd" | "bash" | "zsh" | "sh" | "nu"
                | "fish" | "wsl"
        )
    {
        ("agent:shell".into(), "Shell".into(), String::new())
    } else {
        (format!("agent:{}", short.to_ascii_lowercase()), short.clone(), short)
    }
}

pub(crate) fn group_herdr_terminals(
    terminals: &[HerdrTerminalInfo],
    mode: HerdrGroupMode,
    projects: &[(String, String)],
    groups: &[(String, String)],
) -> Vec<HerdrSessionGroup> {
    let mut sorted: Vec<_> = terminals.iter().collect();
    sorted.sort_by(|left, right| {
        // Herdr addresses have a fixed `t` prefix and a base36 counter.
        left.address
            .len()
            .cmp(&right.address.len())
            .then_with(|| left.address.cmp(&right.address))
    });
    let mut by_key: HashMap<String, HerdrSessionGroup> = HashMap::new();
    for terminal in sorted {
        let (key, title, tooltip, brand_key) = match mode {
            HerdrGroupMode::Project => {
                let (key, title, tooltip) = resolve_project_group_label(
                    terminal.cwd.as_deref(),
                    terminal.where_label.as_deref(),
                    projects,
                    groups,
                );
                (key, title, tooltip, None)
            }
            HerdrGroupMode::Agent => {
                let (key, title, brand) = resolve_agent_display(&terminal.agent);
                (key, title, None, Some(brand))
            }
        };
        by_key
            .entry(key.clone())
            .or_insert_with(|| HerdrSessionGroup {
                key,
                title,
                tooltip,
                brand_key,
                sessions: Vec::new(),
            })
            .sessions
            .push(terminal.clone());
    }
    let mut result: Vec<_> = by_key.into_values().collect();
    result.sort_by_cached_key(|group| {
        (
            matches!(group.key.as_str(), "proj:__unassigned" | "agent:shell"),
            group.title.to_lowercase(),
            group.key.clone(),
        )
    });
    result
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum HerdrUpdateState {
    #[default]
    Idle,
    Updating,
    Done(String),
    Error(String),
}

pub(crate) fn find_herdr_core() -> Option<PathBuf> {
    let executable = if cfg!(windows) {
        "herdr-core.exe"
    } else {
        "herdr-core"
    };
    if let Some(path) = env::var_os("PATH").and_then(|path| {
        env::split_paths(&path)
            .map(|directory| directory.join(executable))
            .find(|path| path.is_file())
    }) {
        return Some(path);
    }

    let candidates = if cfg!(windows) {
        [
            env::var_os("LOCALAPPDATA")
                .map(PathBuf::from)
                .map(|path| path.join("Programs/herdr-core/herdr-core.exe")),
            env::var_os("USERPROFILE")
                .map(PathBuf::from)
                .map(|path| path.join(".local/bin/herdr-core.exe")),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
    } else {
        [env::var_os("HOME")
            .map(PathBuf::from)
            .map(|path| path.join(".local/bin/herdr-core"))]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
    };
    candidates.into_iter().find(|path| path.is_file())
}

pub(crate) fn short_agent_label(agent: &str) -> String {
    let name = agent
        .trim()
        .trim_matches('"')
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or_default();
    if name.len() >= 4 && name.as_bytes()[name.len() - 4..].eq_ignore_ascii_case(b".exe") {
        name[..name.len() - 4].to_string()
    } else {
        name.to_string()
    }
}

pub(crate) fn map_herdr_status(state: &str, status: Option<&str>) -> AgentStatus {
    if state.trim().eq_ignore_ascii_case("finished") {
        return AgentStatus::Done;
    }
    match status
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("working") => AgentStatus::Running,
        Some("blocked") => AgentStatus::Attention,
        Some("error") => AgentStatus::Failed,
        Some("done") => AgentStatus::Done,
        _ => AgentStatus::Idle,
    }
}

pub(crate) fn query_server_info(bin: Option<&Path>) -> HerdrServerInfo {
    let Some(bin) = bin else {
        return HerdrServerInfo::default();
    };
    let base = HerdrServerInfo {
        installed: true,
        binary_path: Some(bin.to_path_buf()),
        ..HerdrServerInfo::default()
    };

    let status = command(bin, ["server", "--json", "status"]);
    if let Ok(output) = status {
        if output.status.success() {
            if let Some(mut info) = parse_server_status_json(&text(&output.stdout)) {
                info.installed = true;
                info.binary_path = Some(bin.to_path_buf());
                return info;
            }
        }
    }

    let version = command(bin, ["--version"])
        .ok()
        .and_then(|output| parse_version_output(&combined_output(&output)));
    HerdrServerInfo { version, ..base }
}

pub(crate) fn refresh_herdr_snapshot(
    bin: Option<&Path>,
) -> (HerdrServerInfo, Vec<HerdrTerminalInfo>) {
    let info = query_server_info(bin);
    if !info.running {
        return (info, Vec::new());
    }
    let Some(bin) = bin else {
        return (info, Vec::new());
    };
    let terminals = list_live_terminals(bin).unwrap_or_default();
    (info, terminals)
}

pub(crate) fn ensure_server_running(bin: &Path) -> Result<(), String> {
    if let Ok(output) = command(bin, ["server", "--json", "status"])
        && output.status.success()
        && parse_server_status_json(&text(&output.stdout)).is_some_and(|info| info.running)
    {
        return Ok(());
    }

    let output = command(bin, ["server", "start"])
        .map_err(|error| format!("启动 herdr-core 服务失败：{error}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "启动 herdr-core 服务失败：{}",
            output_error(&output)
        ))
    }
}

pub(crate) fn list_live_terminals(bin: &Path) -> Result<Vec<HerdrTerminalInfo>, String> {
    let output = command(bin, ["ls", "--json"])
        .map_err(|error| format!("读取 herdr-core 终端列表失败：{error}"))?;
    if !output.status.success() {
        return Err(format!(
            "读取 herdr-core 终端列表失败：{}",
            output_error(&output)
        ));
    }
    parse_ls_json(&text(&output.stdout))
}

pub(crate) fn spawn_herdr_terminal(
    bin: &Path,
    cwd: Option<&Path>,
    shell_spec: &PtySpawnSpec,
    project_label: Option<&str>,
) -> Result<String, String> {
    ensure_server_running(bin)?;
    let mut args = vec![
        "run".to_string(),
        "--bg".to_string(),
        "--json".to_string(),
        "--no-parent".to_string(),
        "--outlive-parent".to_string(),
    ];
    if let Some(cwd) = cwd {
        args.extend(["--cwd".into(), cwd.to_string_lossy().into_owned()]);
    }
    if let Some(label) = project_label.map(str::trim).filter(|s| !s.is_empty()) {
        args.extend(["--label".into(), format!("clideck.project={label}")]);
    }
    args.push("--".into());
    args.push(shell_spec.exe.clone());
    args.extend(shell_spec.args.iter().cloned());

    let mut process = Command::new(bin);
    process.args(args).envs(&shell_spec.env);
    configure_hidden(&mut process);
    let output = run_process_with_timeout(process, COMMAND_TIMEOUT)
        .map_err(|error| format!("启动 herdr-core 终端失败：{error}"))?;
    if !output.status.success() {
        return Err(format!(
            "启动 herdr-core 终端失败：{}",
            output_error(&output)
        ));
    }
    parse_run_address_json(&text(&output.stdout))
        .ok_or_else(|| "启动 herdr-core 终端失败：响应中缺少终端地址".into())
}

pub(crate) fn build_attach_spec(bin: &Path, address: &str, cwd: Option<PathBuf>) -> PtySpawnSpec {
    let address = if is_safe_herdr_address(address) {
        address
    } else {
        ""
    };
    PtySpawnSpec {
        exe: bin.to_string_lossy().into_owned(),
        args: vec!["attach".into(), "--history".into(), "400".into(), "--".into(), address.into()],
        cwd,
        env: HashMap::new(),
    }
}

pub(crate) fn kill_herdr_terminal(bin: &Path, address: &str) -> Result<(), String> {
    if !is_safe_herdr_address(address) {
        return Err("终止 herdr-core 终端失败：终端地址无效".into());
    }
    let output = command(bin, ["kill", "--json", "--", address])
        .map_err(|error| format!("终止 herdr-core 终端失败：{error}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "终止 herdr-core 终端失败：{}",
            output_error(&output)
        ))
    }
}

pub(crate) fn update_herdr_core(bin: &Path) -> Result<String, String> {
    let output = command_with_timeout(bin, ["update", "--json"], UPDATE_TIMEOUT)
        .map_err(|error| format!("更新 herdr-core 失败：{error}"))?;
    if !output.status.success() {
        return Err(format!("更新 herdr-core 失败：{}", output_error(&output)));
    }
    match parse_update_json(&combined_output(&output))? {
        HerdrUpdateState::Done(message) => Ok(message),
        HerdrUpdateState::Error(message) => Err(message),
        HerdrUpdateState::Idle | HerdrUpdateState::Updating => {
            Err("更新 herdr-core 失败：响应未说明更新结果".into())
        }
    }
}

pub(crate) fn parse_server_status_json(output: &str) -> Option<HerdrServerInfo> {
    let value: Value = serde_json::from_str(output.trim()).ok()?;
    let object = value
        .get("server")
        .and_then(Value::as_object)
        .or_else(|| value.as_object())?;
    let version = object.get("version").and_then(value_string);
    let live_count = object
        .get("live")
        .and_then(value_usize)
        .or_else(|| object.get("live_count").and_then(value_usize))
        .or_else(|| object.get("terminals").and_then(Value::as_array).map(Vec::len))
        .unwrap_or(0);
    let pid = object.get("pid").and_then(value_u32);
    let running = object
        .get("running")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    Some(HerdrServerInfo {
        installed: true,
        binary_path: None,
        version,
        running,
        live_count,
        pid,
    })
}

pub(crate) fn parse_version_output(output: &str) -> Option<String> {
    output.split_whitespace().find_map(|token| {
        let token = token.trim_matches(|ch: char| {
            matches!(ch, '(' | ')' | '[' | ']' | '{' | '}' | ',' | ':' | ';')
        });
        let version = token.strip_prefix('v').unwrap_or(token);
        let valid = version
            .split(['.', '-', '+'])
            .next()
            .is_some_and(|part| !part.is_empty() && part.chars().all(|ch| ch.is_ascii_digit()));
        valid.then(|| version.to_string())
    })
}

pub(crate) fn parse_ls_json(output: &str) -> Result<Vec<HerdrTerminalInfo>, String> {
    let value: Value = serde_json::from_str(output.trim())
        .map_err(|error| format!("解析 herdr-core 终端列表失败：{error}"))?;
    let terminals = value
        .get("terminals")
        .and_then(Value::as_array)
        .ok_or_else(|| "解析 herdr-core 终端列表失败：缺少 terminals 数组".to_string())?;
    terminals
        .iter()
        .filter(|terminal| terminal.get("state").and_then(Value::as_str) == Some("live"))
        .map(|terminal| {
            let object = terminal
                .as_object()
                .ok_or_else(|| "解析 herdr-core 终端列表失败：终端项不是对象".to_string())?;
            let address = object
                .get("address")
                .and_then(Value::as_str)
                .filter(|address| is_safe_herdr_address(address))
                .ok_or_else(|| "解析 herdr-core 终端列表失败：终端缺少 address".to_string())?;
            Ok(HerdrTerminalInfo {
                address: address.into(),
                agent: object
                    .get("agent")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .into(),
                cwd: object.get("cwd").and_then(value_string),
                state: object
                    .get("state")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .into(),
                status: object.get("status").and_then(value_string),
                turn: object.get("turn").and_then(value_u64).unwrap_or(0),
                where_label: object.get("where").and_then(value_string),
            })
        })
        .collect()
}

pub(crate) fn parse_run_address_json(output: &str) -> Option<String> {
    let value: Value = serde_json::from_str(output.trim()).ok()?;
    value
        .get("address")
        .and_then(Value::as_str)
        .filter(|address| is_safe_herdr_address(address))
        .map(String::from)
}

pub(crate) fn parse_update_json(output: &str) -> Result<HerdrUpdateState, String> {
    let trimmed = output.trim();
    if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
        let object = value
            .as_object()
            .ok_or_else(|| "更新 herdr-core 失败：响应不是对象".to_string())?;
        let version = object
            .get("to")
            .and_then(value_string)
            .or_else(|| object.get("new_version").and_then(value_string))
            .or_else(|| object.get("version").and_then(value_string))
            .or_else(|| object.get("current").and_then(value_string));
        let status = object
            .get("status")
            .and_then(Value::as_str)
            .map(str::to_ascii_lowercase);
        let updated = object
            .get("updated")
            .and_then(Value::as_bool)
            .or_else(|| object.get("changed").and_then(Value::as_bool))
            .or_else(|| object.get("restarted").and_then(Value::as_bool))
            .unwrap_or(false)
            || matches!(status.as_deref(), Some("updated" | "success" | "done"));
        let latest = object
            .get("latest")
            .and_then(Value::as_bool)
            .or_else(|| object.get("up_to_date").and_then(Value::as_bool))
            .or_else(|| object.get("already_latest").and_then(Value::as_bool))
            .or_else(|| object.get("already_current").and_then(Value::as_bool))
            .unwrap_or(false)
            || matches!(
                status.as_deref(),
                Some("latest" | "up_to_date" | "up-to-date" | "already_latest" | "current")
            );
        if updated {
            return Ok(HerdrUpdateState::Done(match version {
                Some(version) => format!("herdr-core 已更新到 v{}", version.trim_start_matches('v')),
                None => "herdr-core 已更新到新版本".into(),
            }));
        }
        if latest || object.get("updated").is_some() || object.get("changed").is_some() {
            return Ok(HerdrUpdateState::Done(match version {
                Some(version) => format!(
                    "herdr-core 已是最新版本（v{}）",
                    version.trim_start_matches('v')
                ),
                None => "herdr-core 已是最新版本".into(),
            }));
        }
        if let Some(message) = object.get("error").and_then(Value::as_str) {
            return Ok(HerdrUpdateState::Error(format!("更新 herdr-core 失败：{message}")));
        }
        if let Some(message) = object.get("message").and_then(Value::as_str) {
            return Ok(HerdrUpdateState::Done(message.to_string()));
        }
        return Err("更新 herdr-core 失败：响应未说明更新结果".into());
    }

    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("already up to date") || lower.contains("up to date") {
        return Ok(HerdrUpdateState::Done("herdr-core 已是最新版本".into()));
    }
    if lower.contains("updated") || lower.contains("update complete") {
        return Ok(HerdrUpdateState::Done("herdr-core 已更新到新版本".into()));
    }
    Err("更新 herdr-core 失败：无法解析更新结果".into())
}

fn command<I, S>(bin: &Path, args: I) -> std::io::Result<Output>
where
    I: IntoIterator<Item = S>,
    S: AsRef<std::ffi::OsStr>,
{
    let mut process = Command::new(bin);
    process.args(args);
    configure_hidden(&mut process);
    run_process_with_timeout(process, COMMAND_TIMEOUT)
}

fn command_with_timeout<I, S>(bin: &Path, args: I, timeout: Duration) -> io::Result<Output>
where
    I: IntoIterator<Item = S>,
    S: AsRef<std::ffi::OsStr>,
{
    let mut process = Command::new(bin);
    process.args(args);
    configure_hidden(&mut process);
    run_process_with_timeout(process, timeout)
}

fn run_process_with_timeout(mut process: Command, timeout: Duration) -> io::Result<Output> {
    process
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = process.spawn()?;
    let (sender, receiver) = std::sync::mpsc::channel();
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("子进程 stdout 管道不可用"))?;
    let mut stderr = child
        .stderr
        .take()
        .ok_or_else(|| io::Error::other("子进程 stderr 管道不可用"))?;
    let stdout_sender = sender.clone();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let result = stdout.read_to_end(&mut bytes).map(|_| bytes);
        let _ = stdout_sender.send((true, result));
    });
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let result = stderr.read_to_end(&mut bytes).map(|_| bytes);
        let _ = sender.send((false, result));
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("命令运行超过 {:.0} 秒", timeout.as_secs_f64()),
            ));
        }
        thread::sleep(Duration::from_millis(10));
    };
    let mut stdout = None;
    let mut stderr = None;
    while stdout.is_none() || stderr.is_none() {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let (is_stdout, bytes) = receiver.recv_timeout(remaining).map_err(|error| {
            io::Error::new(
                io::ErrorKind::TimedOut,
                format!("等待子进程输出超时：{error}"),
            )
        })?;
        let bytes = bytes.map_err(|error| {
            io::Error::new(io::ErrorKind::Other, format!("读取子进程输出失败：{error}"))
        })?;
        if is_stdout {
            stdout = Some(bytes);
        } else {
            stderr = Some(bytes);
        }
    }
    Ok(Output {
        status,
        stdout: stdout.unwrap_or_default(),
        stderr: stderr.unwrap_or_default(),
    })
}

fn is_safe_herdr_address(address: &str) -> bool {
    if address.is_empty() || address.len() > 128 || address.starts_with('-') {
        return false;
    }
    let mut parts = address.split('/');
    let Some(first) = parts.next() else {
        return false;
    };
    let valid_part = |part: &str| {
        !part.is_empty()
            && !part.starts_with('-')
            && part != "."
            && part != ".."
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
    };
    match (parts.next(), parts.next()) {
        (None, None) => valid_part(first),
        (Some(second), None) => valid_part(first) && valid_part(second),
        _ => false,
    }
}

fn configure_hidden(process: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        process.creation_flags(CREATE_NO_WINDOW);
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).trim().to_string()
}

fn combined_output(output: &Output) -> String {
    let stdout = text(&output.stdout);
    let stderr = text(&output.stderr);
    if stdout.is_empty() {
        stderr
    } else if stderr.is_empty() {
        stdout
    } else {
        format!("{stdout}\n{stderr}")
    }
}

fn output_error(output: &Output) -> String {
    let message = combined_output(output);
    if message.is_empty() {
        format!("进程退出码 {}", output.status)
    } else {
        message
    }
}

fn value_string(value: &Value) -> Option<String> {
    value.as_str().map(String::from)
}

fn value_u64(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_str()?.parse::<u64>().ok())
}

fn value_u32(value: &Value) -> Option<u32> {
    value_u64(value).and_then(|value| u32::try_from(value).ok())
}

fn value_usize(value: &Value) -> Option<usize> {
    value_u64(value).and_then(|value| usize::try_from(value).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_running_server_status() {
        let info = parse_server_status_json(
            r#"{"version":"0.1.23","live":2,"pid":4812}"#,
        )
        .unwrap();
        assert_eq!(info.version.as_deref(), Some("0.1.23"));
        assert_eq!(info.live_count, 2);
        assert_eq!(info.pid, Some(4812));
        assert!(info.running);
        assert!(!parse_server_status_json(r#"{"running":false,"live":0}"#)
            .unwrap()
            .running);
    }

    #[test]
    fn parses_version_output_with_hc_prefix() {
        assert_eq!(parse_version_output("hc 0.1.23\n"), Some("0.1.23".into()));
        assert_eq!(parse_version_output("herdr-core v1.2.3"), Some("1.2.3".into()));
        assert_eq!(parse_version_output("no version here"), None);
    }

    #[test]
    fn parses_only_live_terminals_and_optional_fields() {
        let terminals = parse_ls_json(
            r#"{"hidden_finished":0,"terminals":[{"address":"t1f","agent":"codex","cwd":"E:\\Dev\\tools\\cli-managerv2","state":"live","status":"working","turn":4,"where":"cli-managerv2 / 1"},{"address":"t0a","agent":"pwsh","state":"finished"},{"address":"t2b","agent":"codex","state":"live"}]}"#,
        )
        .unwrap();
        assert_eq!(terminals.len(), 2);
        assert_eq!(terminals[0].address, "t1f");
        assert_eq!(terminals[0].cwd.as_deref(), Some(r"E:\Dev\tools\cli-managerv2"));
        assert_eq!(terminals[0].turn, 4);
        assert_eq!(terminals[1].agent, "codex");
        assert_eq!(terminals[1].status, None);
        assert_eq!(terminals[1].where_label, None);
    }

    #[test]
    fn parses_run_address() {
        assert_eq!(parse_run_address_json(r#"{"address":"t2a"}"#), Some("t2a".into()));
        assert_eq!(parse_run_address_json(r#"{"address":""}"#), None);
        assert_eq!(parse_run_address_json(r#"{"address":"-help"}"#), None);
        assert_eq!(parse_run_address_json(r#"{"address":"bad;address"}"#), None);
    }

    #[test]
    fn parses_update_results_for_both_outcomes() {
        assert_eq!(
            parse_update_json(r#"{"updated":true,"version":"0.1.24"}"#),
            Ok(HerdrUpdateState::Done("herdr-core 已更新到 v0.1.24".into()))
        );
        assert_eq!(
            parse_update_json(r#"{"from":"0.1.23","to":"0.1.24","restarted":true}"#),
            Ok(HerdrUpdateState::Done("herdr-core 已更新到 v0.1.24".into()))
        );
        assert_eq!(
            parse_update_json(r#"{"updated":false,"version":"0.1.24"}"#),
            Ok(HerdrUpdateState::Done("herdr-core 已是最新版本（v0.1.24）".into()))
        );
        assert_eq!(
            parse_update_json(r#"{"already_latest":true,"version":"0.1.23"}"#),
            Ok(HerdrUpdateState::Done("herdr-core 已是最新版本（v0.1.23）".into()))
        );
        assert_eq!(
            parse_update_json("Already up to date"),
            Ok(HerdrUpdateState::Done("herdr-core 已是最新版本".into()))
        );
    }

    #[test]
    fn maps_herdr_states_and_statuses() {
        assert_eq!(map_herdr_status("finished", Some("working")), AgentStatus::Done);
        assert_eq!(map_herdr_status("live", Some("working")), AgentStatus::Running);
        assert_eq!(map_herdr_status("live", Some("blocked")), AgentStatus::Attention);
        assert_eq!(map_herdr_status("live", Some("error")), AgentStatus::Failed);
        assert_eq!(map_herdr_status("live", Some("done")), AgentStatus::Done);
        assert_eq!(map_herdr_status("live", None), AgentStatus::Idle);
    }

    #[test]
    fn extracts_short_agent_labels_from_windows_and_plain_names() {
        assert_eq!(
            short_agent_label(r"C:\Program Files\PowerShell\7\pwsh.exe"),
            "pwsh"
        );
        assert_eq!(short_agent_label("codex"), "codex");
        assert_eq!(short_agent_label("/usr/local/bin/CODEX.EXE"), "CODEX");
    }

    fn terminal(address: &str, agent: &str, cwd: Option<&str>) -> HerdrTerminalInfo {
        HerdrTerminalInfo {
            address: address.into(),
            agent: agent.into(),
            cwd: cwd.map(str::to_owned),
            state: "live".into(),
            status: Some("working".into()),
            turn: 1,
            where_label: None,
        }
    }

    #[test]
    fn groups_realistic_herdr_terminals_by_project_and_agent() {
        let cli_deck = r"E:\Dev\tools\cli-managerv2";
        let coral = r"E:\Dev\projects\coral-kg";
        let terminals = [
            terminal("t1x", "codex", Some(cli_deck)),
            terminal("t22", "agy", Some(cli_deck)),
            terminal("t1z", "agy", Some(coral)),
            terminal("t20", "codex", Some(coral)),
        ];
        let projects = vec![
            (cli_deck.into(), "clideck".into()),
            (coral.into(), "coral Knowledge Graph".into()),
        ];

        let project_groups =
            group_herdr_terminals(&terminals, HerdrGroupMode::Project, &projects, &[]);
        assert_eq!(project_groups.len(), 2);
        assert_eq!(project_groups[0].title, "clideck");
        assert_eq!(
            project_groups[0]
                .sessions
                .iter()
                .map(|s| s.address.as_str())
                .collect::<Vec<_>>(),
            ["t1x", "t22"]
        );
        assert_eq!(project_groups[1].title, "coral Knowledge Graph");
        assert_eq!(
            project_groups[1]
                .sessions
                .iter()
                .map(|s| s.address.as_str())
                .collect::<Vec<_>>(),
            ["t1z", "t20"]
        );

        let agent_groups = group_herdr_terminals(&terminals, HerdrGroupMode::Agent, &projects, &[]);
        assert_eq!(agent_groups.len(), 2);
        assert_eq!(agent_groups[0].title, "Antigravity CLI");
        assert_eq!(
            agent_groups[0]
                .sessions
                .iter()
                .map(|s| s.address.as_str())
                .collect::<Vec<_>>(),
            ["t1z", "t22"]
        );
        assert_eq!(agent_groups[1].title, "Codex CLI");
        assert_eq!(
            agent_groups[1]
                .sessions
                .iter()
                .map(|s| s.address.as_str())
                .collect::<Vec<_>>(),
            ["t1x", "t20"]
        );

        let with_shell = [terminals[0].clone(), terminal("t30", "pwsh.exe", Some(cli_deck))];
        let shell_groups =
            group_herdr_terminals(&with_shell, HerdrGroupMode::Agent, &projects, &[]);
        assert_eq!(shell_groups.last().map(|group| group.key.as_str()), Some("agent:shell"));
        assert_eq!(shell_groups.last().map(|group| group.title.as_str()), Some("Shell"));
        assert_eq!(
            resolve_agent_display("pwsh.exe"),
            ("agent:shell".into(), "Shell".into(), String::new())
        );
    }

    #[test]
    fn project_label_falls_back_to_folder_and_normalizes_windows_paths() {
        let projects = vec![(r"E:\Dev\tools\cli-managerv2\".into(), "clideck".into())];
        let normalized = resolve_project_group_label(
            Some("e:/dev/tools/cli-managerv2"),
            None,
            &projects,
            &[],
        );
        assert_eq!(normalized.0, r"proj:e:\dev\tools\cli-managerv2");
        assert_eq!(normalized.1, "clideck");

        let fallback = resolve_project_group_label(
            Some(r"E:\Dev\scratch\unmatched-project\"),
            None,
            &projects,
            &[],
        );
        assert_eq!(fallback.1, "unmatched-project");
        assert_eq!(
            normalize_path_key(r"E:\Dev\tools\cli-managerv2\"),
            normalize_path_key("e:/dev/tools/cli-managerv2")
        );
        assert_eq!(normalize_path_key("E:\\"), "e:\\");
    }

    #[test]
    fn project_group_prefers_a_bound_group_when_project_names_are_ambiguous() {
        let path = r"E:\Dev\shared";
        let label = resolve_project_group_label(
            Some(path),
            None,
            &[(path.into(), "one".into()), (path.into(), "two".into())],
            &[(path.into(), "Shared Workspace".into())],
        );
        assert_eq!(label.1, "Shared Workspace");
    }

    #[test]
    fn builds_attach_spec_without_inheriting_environment() {
        let cwd = PathBuf::from(r"E:\Dev\tools\cli-managerv2");
        let spec = build_attach_spec(Path::new(r"C:\bin\herdr-core.exe"), "t2a", Some(cwd.clone()));
        assert_eq!(spec.exe, r"C:\bin\herdr-core.exe");
        assert_eq!(spec.args, ["attach", "--history", "400", "--", "t2a"]);
        assert_eq!(spec.cwd, Some(cwd));
        assert!(spec.env.is_empty());
    }

    #[test]
    fn attach_spec_rejects_unsafe_addresses() {
        let spec = build_attach_spec(Path::new("hc"), "-help", None);
        assert_eq!(spec.args.last().map(String::as_str), Some(""));
    }

    #[test]
    fn herdr_addresses_accept_only_bounded_safe_identifiers() {
        assert!(is_safe_herdr_address("t2a_01"));
        assert!(is_safe_herdr_address("vps/t7"));
        assert!(!is_safe_herdr_address(""));
        assert!(!is_safe_herdr_address("-help"));
        assert!(!is_safe_herdr_address("vps/-help"));
        assert!(!is_safe_herdr_address("a/b/c"));
        assert!(!is_safe_herdr_address("bad;address"));
        assert!(!is_safe_herdr_address("../outside"));
    }
}
