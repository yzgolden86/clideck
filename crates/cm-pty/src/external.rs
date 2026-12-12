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
        if tab.shell != "wsl" {
            if let Some(cwd) = &tab.cwd {
                args.extend(["-d".into(), cwd.to_string_lossy().into_owned()]);
            }
        }
        args.extend([
            "--title".into(),
            tab.title.clone(),
            "--suppressApplicationTitle".into(),
        ]);
        let spec = build_shell_launch(
            &tab.shell,
            tab.cwd.as_deref(),
            tab.startup_cmd.as_deref(),
            &tab.env_vars,
        )?;
        args.push(spec.exe);
        args.extend(spec.args);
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
    if shell.eq_ignore_ascii_case("cmd") && executable == "cmd.exe" {
        args.extend(["/D".into(), "/S".into(), "/K".into()]);
        if let Some(command) = tab
            .startup_cmd
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            args.push(command.into());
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
    command.arg(path);
    command
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("failed to launch Explorer: {error}"))
}

fn quote_ps(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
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
        assert_eq!(cmd.args, ["/D", "/S", "/K", "echo HELLO"]);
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
}
