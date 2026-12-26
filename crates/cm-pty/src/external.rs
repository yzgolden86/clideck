//! External Windows Terminal and console launchers.

use crate::shell::{PtySpawnSpec, build_shell_launch};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalTab {
    pub title: String,
    pub cwd: Option<PathBuf>,
    pub shell: String,
    pub startup_cmd: Option<String>,
    pub env_vars: HashMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalLaunchPlan {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
    pub env_vars: HashMap<String, String>,
}

pub fn build_windows_terminal_args(tabs: &[ExternalTab]) -> Result<Vec<String>, String> {
    let mut args = vec!["-w".into(), "0".into()];
    for (index, tab) in tabs.iter().enumerate() {
        if index != 0 {
            args.push(";".into());
        }
        args.extend(["new-tab".into()]);
        if normalize_shell(&tab.shell) != "wsl" {
            if let Some(cwd) = &tab.cwd {
                args.extend(["-d".into(), wt_escape(&cwd.to_string_lossy())]);
            }
        }
        args.extend([
            "--title".into(),
            wt_escape(&tab.title),
            "--suppressApplicationTitle".into(),
        ]);
        let spec = build_shell_launch(
            &tab.shell,
            tab.cwd.as_deref(),
            tab.startup_cmd.as_deref(),
            &tab.env_vars,
        )?;
        args.push("--".into());
        args.push(wt_escape(&spec.exe));
        args.extend(spec.args.into_iter().map(|arg| wt_escape(&arg)));
    }
    Ok(args)
}

pub fn build_console_plan(tab: &ExternalTab, program: &str) -> Result<ExternalLaunchPlan, String> {
    let shell = if tab.shell.trim().is_empty() {
        program
    } else {
        tab.shell.as_str()
    };
    let spec: PtySpawnSpec = build_shell_launch(
        shell,
        tab.cwd.as_deref(),
        tab.startup_cmd.as_deref(),
        &tab.env_vars,
    )?;
    let executable = match program.to_ascii_lowercase().as_str() {
        "cmd" | "cmd.exe" => "cmd.exe",
        "powershell" | "powershell.exe" => "powershell.exe",
        "pwsh" | "pwsh.exe" => "pwsh.exe",
        other => return Err(format!("Unsupported external terminal program: {other}")),
    };
    let mut args = Vec::new();
    if executable == "cmd.exe" {
        args.extend(["/D".into(), "/S".into(), "/K".into()]);
        let command = if normalize_shell(shell) == "cmd" {
            tab.startup_cmd.as_deref().map(str::trim).filter(|value| !value.is_empty()).map(str::to_owned)
        } else {
            Some(std::iter::once(spec.exe.as_str())
                .chain(spec.args.iter().map(String::as_str))
                .map(quote_cmd_argument)
                .collect::<Vec<_>>()
                .join(" "))
        };
        if let Some(command) = command {
            args.push(format!("\"{command}\""));
        }
    } else if shell.eq_ignore_ascii_case(program)
        || shell.eq_ignore_ascii_case(executable.trim_end_matches(".exe"))
    {
        args.extend(spec.args);
    } else {
        args.extend([
            "-NoExit".into(),
            "-Command".into(),
            format!(
                "& {} {}",
                quote_ps(&spec.exe),
                spec.args
                    .iter()
                    .map(|arg| quote_ps(arg))
                    .collect::<Vec<_>>()
                    .join(" ")
            ),
        ]);
    }
    Ok(ExternalLaunchPlan {
        program: PathBuf::from(executable),
        args,
        cwd: spec.cwd,
        env_vars: spec.env,
    })
}

pub fn launch_windows_terminal(tabs: &[ExternalTab]) -> Result<(), String> {
    if tabs.is_empty() {
        return Ok(());
    }
    let args = build_windows_terminal_args(tabs)?;
    let mut command = Command::new("wt.exe");
    command.args(args);
    if let [tab] = tabs {
        command.envs(&tab.env_vars);
    }
    command
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("failed to launch wt.exe: {error}"))
}

pub fn launch_external_console(tab: &ExternalTab, program: &str) -> Result<(), String> {
    let plan = build_console_plan(tab, program)?;
    let mut command = Command::new(&plan.program);
    command.args(&plan.args);
    if let Some(cwd) = &plan.cwd {
        command.current_dir(cwd);
    }
    command.envs(&plan.env_vars);
    configure_new_console(&mut command);
    command
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("failed to launch {}: {error}", plan.program.display()))
}

pub fn open_in_explorer(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Err(format!("path does not exist: {}", path.display()));
    }
    let mut command = Command::new("explorer.exe");
    command.arg(explorer_path(path));
    command
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("failed to launch Explorer: {error}"))
}

fn quote_ps(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn explorer_path(path: &Path) -> String {
    let normalized = path.to_string_lossy().replace('/', "\\");
    if let Some(rest) = normalized.strip_prefix(r"\\?\") {
        if rest.get(..4).is_some_and(|prefix| prefix.eq_ignore_ascii_case("UNC\\")) {
            format!(r"\\{}", &rest[4..])
        } else {
            rest.to_owned()
        }
    } else {
        normalized
    }
}

fn normalize_shell(shell: &str) -> String {
    let name = Path::new(shell.trim())
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or(shell.trim())
        .trim_end_matches(".exe")
        .to_ascii_lowercase();
    match name.as_str() {
        "bash" => "gitbash".into(),
        other => other.into(),
    }
}

fn wt_escape(value: &str) -> String {
    value.replace(';', "\\;")
}

fn quote_cmd_argument(value: &str) -> String {
    format!("\"{}\"", value.replace('"', "\"\""))
}

fn configure_new_console(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0000_0010);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(shell: &str, cwd: &str, command: Option<&str>) -> ExternalTab {
        ExternalTab {
            title: "my project".into(),
            cwd: Some(PathBuf::from(cwd)),
            shell: shell.into(),
            startup_cmd: command.map(str::to_string),
            env_vars: HashMap::new(),
        }
    }

    #[test]
    fn windows_terminal_args_preserve_tab_boundaries_and_spaces() {
        let args = build_windows_terminal_args(&[tab("cmd", r"C:\my project", Some("echo HELLO"))])
            .unwrap();
        assert_eq!(
            &args[..6],
            ["-w", "0", "new-tab", "-d", r"C:\my project", "--title"]
        );
        assert!(args.contains(&"echo HELLO".into()));
    }

    #[test]
    fn console_plan_supports_cmd_and_powershell() {
        let cmd =
            build_console_plan(&tab("cmd", r"C:\project", Some("echo HELLO")), "cmd").unwrap();
        assert_eq!(cmd.program, PathBuf::from("cmd.exe"));
        assert_eq!(cmd.args, ["/D", "/S", "/K", "\"echo HELLO\""]);
        let pwsh = build_console_plan(
            &tab("pwsh", r"C:\project", Some("Write-Output HELLO")),
            "pwsh",
        )
        .unwrap();
        assert_eq!(pwsh.program, PathBuf::from("pwsh.exe"));
        assert!(pwsh.args.contains(&"-Command".into()));
    }

    #[test]
    fn windows_terminal_builds_wsl_unc_and_drive_launches() {
        let unc = build_windows_terminal_args(&[tab(
            "wsl",
            r"\\wsl.localhost\Ubuntu Test\home\dev\repo",
            Some("codex"),
        )])
        .unwrap();
        assert!(!unc.contains(&"-d".into()));
        assert!(
            unc.windows(2)
                .any(|pair| pair == ["--distribution", "Ubuntu Test"])
        );
        assert!(
            unc.windows(2)
                .any(|pair| pair == ["--cd", "/home/dev/repo"])
        );
        let drive = build_windows_terminal_args(&[tab("wsl", r"D:\my project", None)]).unwrap();
        assert!(
            drive
                .windows(2)
                .any(|pair| pair == ["--cd", "/mnt/d/my project"])
        );
    }

    #[test]
    fn multiple_tabs_keep_command_separators_and_escape_semicolons_in_values() {
        let mut first = tab("cmd", r"C:\first;project", Some("echo first;value"));
        first.title = "first; title".into();
        let mut second = tab("cmd.exe", r"C:\second", Some("echo second"));
        second.title = "second; title".into();
        let args = build_windows_terminal_args(&[first, second]).unwrap();
        let separator = args.iter().position(|arg| arg == ";").unwrap();
        assert_eq!(args.iter().filter(|arg| *arg == ";").count(), 1);
        assert_eq!(args[separator + 1], "new-tab");
        assert_eq!(args.iter().filter(|arg| *arg == "--").count(), 2);
        for value in ["first\\; title", "second\\; title", r"C:\first\;project", "echo first\\;value"] {
            assert!(args.iter().any(|arg| arg == value), "missing {value:?}");
        }
    }

    #[test]
    fn explorer_paths_remove_verbatim_prefixes_and_normalize_separators() {
        assert_eq!(explorer_path(Path::new(r"\\?\D:\project/folder")), r"D:\project\folder");
        assert_eq!(explorer_path(Path::new(r"\\?\UNC\host\share/folder")), r"\\host\share\folder");
        assert_eq!(explorer_path(Path::new("D:/project")), r"D:\project");
    }
}
