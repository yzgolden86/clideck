use super::agent_monitor::AgentStatus;
use cm_pty::shell::PtySpawnSpec;
use serde_json::Value;
use std::{
    collections::HashMap,
    env,
    path::{Path, PathBuf},
    process::{Command, Output},
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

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
    if name.len() >= 4 && name[name.len() - 4..].eq_ignore_ascii_case(".exe") {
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
    let output = process
        .output()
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
    PtySpawnSpec {
        exe: bin.to_string_lossy().into_owned(),
        args: vec!["attach".into(), "--history".into(), "400".into(), address.into()],
        cwd,
        env: HashMap::new(),
    }
}

pub(crate) fn kill_herdr_terminal(bin: &Path, address: &str) -> Result<(), String> {
    let output = command(bin, ["kill", "--json", address])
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
    let output = command(bin, ["update", "--json"])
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
    Some(HerdrServerInfo {
        installed: true,
        binary_path: None,
        version,
        running: true,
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
                .filter(|address| !address.is_empty())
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
        .filter(|address| !address.is_empty())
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
    process.output()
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

    #[test]
    fn builds_attach_spec_without_inheriting_environment() {
        let cwd = PathBuf::from(r"E:\Dev\tools\cli-managerv2");
        let spec = build_attach_spec(Path::new(r"C:\bin\herdr-core.exe"), "t2a", Some(cwd.clone()));
        assert_eq!(spec.exe, r"C:\bin\herdr-core.exe");
        assert_eq!(spec.args, ["attach", "--history", "400", "t2a"]);
        assert_eq!(spec.cwd, Some(cwd));
        assert!(spec.env.is_empty());
    }
}
