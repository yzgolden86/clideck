//! Native Windows ConPTY process ownership and synchronous I/O.

use crate::shell::PtySpawnSpec;
use std::io::Write;

#[cfg(windows)]
mod windows_impl {
    use super::*;
    use std::collections::BTreeMap;
    use std::ffi::c_void;
    use std::fs::File;
    use std::mem::{size_of, zeroed};
    use std::os::windows::io::{FromRawHandle, RawHandle};
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::{
        CloseHandle, DuplicateHandle, DUPLICATE_SAME_ACCESS, GetLastError, HANDLE,
        HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, SetHandleInformation, WAIT_OBJECT_0,
    };
    use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
    use windows_sys::Win32::System::Console::{
        COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON, ResizePseudoConsole,
    };
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
    };
    use windows_sys::Win32::System::Pipes::CreatePipe;
    use windows_sys::Win32::System::Threading::{
        CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
        DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess,
        InitializeProcThreadAttributeList, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE,
        GetCurrentProcess, INFINITE, PROCESS_INFORMATION, ResumeThread, STARTF_USESTDHANDLES,
        STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
    };

    struct Handle(HANDLE);
    unsafe impl Send for Handle {}

    impl Drop for Handle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }

    impl Handle {
        fn into_file(self) -> File {
            let handle = self.0;
            std::mem::forget(self);
            unsafe { File::from_raw_handle(handle as RawHandle) }
        }
    }

    struct Job(Handle);

    impl Job {
        fn for_process(process: HANDLE) -> Result<Self, String> {
            unsafe {
                let job = CreateJobObjectW(null(), null());
                if job.is_null() {
                    return Err(last_error("CreateJobObjectW"));
                }
                let handle = Handle(job);
                let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
                // Allow explicit detached daemons (e.g. `codex app-server --managed-daemon`, `herdr-core`)
                // to break away so closing one tab never kills shared background servers used by other tabs,
                // while still cleanly terminating normal tab child processes on Job close.
                limits.BasicLimitInformation.LimitFlags =
                    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
                if SetInformationJobObject(
                    handle.0,
                    JobObjectExtendedLimitInformation,
                    &limits as *const _ as *const c_void,
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                ) == 0
                {
                    return Err(last_error("SetInformationJobObject"));
                }
                if AssignProcessToJobObject(handle.0, process) == 0 {
                    return Err(last_error("AssignProcessToJobObject"));
                }
                Ok(Self(handle))
            }
        }

        fn terminate(&self) {
            unsafe {
                let _ = TerminateJobObject(self.0.0, 1);
            }
        }
    }

    pub struct PtyProcess {
        writer: Option<File>,
        reader: Option<File>,
        process: Handle,
        job: Job,
        console: HPCON,
    }

    unsafe impl Send for PtyProcess {}

    /// Owns a duplicate process handle, so waiting never locks PTY input or shutdown.
    pub struct ExitWaiter(Handle);

    impl ExitWaiter {
        pub fn wait(self) -> Result<i32, String> {
            if unsafe { WaitForSingleObject(self.0.0, INFINITE) } != WAIT_OBJECT_0 {
                return Err(last_error("WaitForSingleObject"));
            }
            let mut code = 0;
            if unsafe { GetExitCodeProcess(self.0.0, &mut code) } == 0 {
                return Err(last_error("GetExitCodeProcess"));
            }
            Ok(code as i32)
        }
    }

    impl PtyProcess {
        pub fn spawn(spec: &PtySpawnSpec, cols: u16, rows: u16) -> Result<Self, String> {
            let security = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: null_mut(),
                bInheritHandle: 0,
            };
            let mut input_read = null_mut();
            let mut input_write = null_mut();
            let mut output_read = null_mut();
            let mut output_write = null_mut();
            unsafe {
                if CreatePipe(&mut input_read, &mut input_write, &security, 0) == 0 {
                    return Err(last_error("CreatePipe(input)"));
                }
                if CreatePipe(&mut output_read, &mut output_write, &security, 0) == 0 {
                    CloseHandle(input_read);
                    CloseHandle(input_write);
                    return Err(last_error("CreatePipe(output)"));
                }
                let input_read = Handle(input_read);
                let input_write = Handle(input_write);
                let output_read = Handle(output_read);
                let output_write = Handle(output_write);
                if SetHandleInformation(input_write.0, HANDLE_FLAG_INHERIT, 0) == 0
                    || SetHandleInformation(output_read.0, HANDLE_FLAG_INHERIT, 0) == 0
                {
                    return Err(last_error("SetHandleInformation"));
                }

                let mut console = 0;
                let result = CreatePseudoConsole(
                    COORD {
                        X: cols.clamp(1, i16::MAX as u16) as i16,
                        Y: rows.clamp(1, i16::MAX as u16) as i16,
                    },
                    input_read.0,
                    output_write.0,
                    0,
                    &mut console,
                );
                if result < 0 {
                    return Err(format!(
                        "CreatePseudoConsole failed: HRESULT 0x{result:08x}"
                    ));
                }
                drop(input_read);
                drop(output_write);

                let mut attribute_size = 0usize;
                let _ = InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut attribute_size);
                let mut attribute_storage =
                    vec![0usize; attribute_size.div_ceil(size_of::<usize>())];
                let attribute_list = attribute_storage.as_mut_ptr().cast();
                if InitializeProcThreadAttributeList(attribute_list, 1, 0, &mut attribute_size) == 0
                {
                    ClosePseudoConsole(console);
                    return Err(last_error("InitializeProcThreadAttributeList"));
                }
                if UpdateProcThreadAttribute(
                    attribute_list,
                    0,
                    PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                    console as *const c_void,
                    size_of::<HPCON>(),
                    null_mut(),
                    null(),
                ) == 0
                {
                    DeleteProcThreadAttributeList(attribute_list);
                    ClosePseudoConsole(console);
                    return Err(last_error("UpdateProcThreadAttribute"));
                }

                let mut startup: STARTUPINFOEXW = zeroed();
                startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
                startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
                startup.StartupInfo.hStdInput = INVALID_HANDLE_VALUE;
                startup.StartupInfo.hStdOutput = INVALID_HANDLE_VALUE;
                startup.StartupInfo.hStdError = INVALID_HANDLE_VALUE;
                startup.lpAttributeList = attribute_list;
                let mut process_info: PROCESS_INFORMATION = zeroed();
                let mut command_line = wide_null(&build_command_line(&spec.exe, &spec.args));
                let cwd = spec
                    .cwd
                    .as_ref()
                    .map(|path| wide_null(&path.to_string_lossy()));
                let environment = build_environment(&spec.env);
                let created = CreateProcessW(
                    null(),
                    command_line.as_mut_ptr(),
                    null(),
                    null(),
                    0,
                    EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED,
                    environment.as_ptr().cast(),
                    cwd.as_ref().map_or(null(), |value| value.as_ptr()),
                    &startup.StartupInfo,
                    &mut process_info,
                );
                DeleteProcThreadAttributeList(attribute_list);
                if created == 0 {
                    ClosePseudoConsole(console);
                    return Err(last_error("CreateProcessW"));
                }
                let process = Handle(process_info.hProcess);
                let job = match Job::for_process(process.0) {
                    Ok(job) => job,
                    Err(error) => {
                        let _ = TerminateProcess(process.0, 1);
                        CloseHandle(process_info.hThread);
                        ClosePseudoConsole(console);
                        return Err(error);
                    }
                };
                if ResumeThread(process_info.hThread) == u32::MAX {
                    let error = last_error("ResumeThread");
                    let _ = TerminateProcess(process.0, 1);
                    CloseHandle(process_info.hThread);
                    ClosePseudoConsole(console);
                    return Err(error);
                }
                CloseHandle(process_info.hThread);
                Ok(Self {
                    writer: Some(input_write.into_file()),
                    reader: Some(output_read.into_file()),
                    process,
                    job,
                    console,
                })
            }
        }

        pub fn write_input(&mut self, bytes: &[u8]) -> std::io::Result<()> {
            let writer = self.writer.as_mut().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::BrokenPipe, "PTY writer was transferred"))?;
            writer.write_all(bytes)?;
            writer.flush()
        }
        pub fn exit_waiter(&self) -> Result<ExitWaiter, String> {
            let mut duplicate = null_mut();
            let current = unsafe { GetCurrentProcess() };
            if unsafe {
                DuplicateHandle(current, self.process.0, current, &mut duplicate, 0, 0,
                    DUPLICATE_SAME_ACCESS)
            } == 0 {
                return Err(last_error("DuplicateHandle"));
            }
            Ok(ExitWaiter(Handle(duplicate)))
        }
        pub fn process_id(&self) -> u32 {
            unsafe { windows_sys::Win32::System::Threading::GetProcessId(self.process.0) }
        }
        pub fn take_reader(&mut self) -> Option<File> {
            self.reader.take()
        }
        pub fn clone_writer(&self) -> std::io::Result<File> {
            self.writer.as_ref().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::BrokenPipe, "PTY writer was transferred"))?.try_clone()
        }
        pub fn take_writer(&mut self) -> Result<Box<dyn Write + Send>, String> {
            self.writer.take().map(|writer| Box::new(writer) as Box<dyn Write + Send>).ok_or_else(|| "PTY writer was transferred".into())
        }
        pub fn resize(&self, cols: u16, rows: u16) -> Result<(), String> {
            let result = unsafe {
                ResizePseudoConsole(
                    self.console,
                    COORD {
                        X: cols.clamp(1, i16::MAX as u16) as i16,
                        Y: rows.clamp(1, i16::MAX as u16) as i16,
                    },
                )
            };
            if result < 0 {
                Err(format!(
                    "ResizePseudoConsole failed: HRESULT 0x{result:08x}"
                ))
            } else {
                Ok(())
            }
        }
        pub fn try_exit_status(&self) -> Result<Option<i32>, String> {
            let wait = unsafe { WaitForSingleObject(self.process.0, 0) };
            if wait != WAIT_OBJECT_0 {
                return Ok(None);
            }
            let mut code = 0;
            if unsafe { GetExitCodeProcess(self.process.0, &mut code) } == 0 {
                return Err(last_error("GetExitCodeProcess"));
            }
            Ok(Some(code as i32))
        }
        pub fn kill(&self) -> Result<(), String> {
            self.job.terminate();
            Ok(())
        }
        #[cfg(test)]
        pub(crate) fn job_limit_flags(&self) -> Result<u32, String> {
            use windows_sys::Win32::System::JobObjects::QueryInformationJobObject;
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { zeroed() };
            let ok = unsafe {
                QueryInformationJobObject(
                    self.job.0.0,
                    JobObjectExtendedLimitInformation,
                    &mut info as *mut _ as *mut c_void,
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                    null_mut(),
                )
            };
            if ok == 0 {
                Err(last_error("QueryInformationJobObject"))
            } else {
                Ok(info.BasicLimitInformation.LimitFlags)
            }
        }
    }

    impl Drop for PtyProcess {
        fn drop(&mut self) {
            self.job.terminate();
            unsafe {
                ClosePseudoConsole(self.console);
            }
        }
    }

    fn wide_null(value: &str) -> Vec<u16> {
        value.encode_utf16().chain([0]).collect()
    }
    fn quote_arg(value: &str) -> String {
        if !value.is_empty() && !value.contains([' ', '\t', '\n', '\r', '"']) {
            return value.to_string();
        }
        let mut quoted = String::from("\"");
        let mut backslashes = 0;
        for character in value.chars() {
            match character {
                '\\' => backslashes += 1,
                '"' => {
                    quoted.push_str(&"\\".repeat(backslashes * 2 + 1));
                    quoted.push('"');
                    backslashes = 0;
                }
                _ => {
                    quoted.push_str(&"\\".repeat(backslashes));
                    quoted.push(character);
                    backslashes = 0;
                }
            }
        }
        quoted.push_str(&"\\".repeat(backslashes * 2));
        quoted.push('"');
        quoted
    }
    fn build_command_line(exe: &str, args: &[String]) -> String {
        if std::path::Path::new(exe)
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.eq_ignore_ascii_case("cmd.exe"))
        {
            let mut args = args.iter().map(String::as_str).peekable();
            if args.peek().is_some_and(|arg| arg.eq_ignore_ascii_case("/D")) { args.next(); }
            if args.peek().is_some_and(|arg| arg.eq_ignore_ascii_case("/S")) { args.next(); }
            let mode = if args.peek().is_some_and(|arg| arg.eq_ignore_ascii_case("/C")) {
                args.next().unwrap_or("/C")
            } else if args.peek().is_some_and(|arg| arg.eq_ignore_ascii_case("/K")) {
                args.next().unwrap_or("/K")
            } else {
                "/K"
            };
            let command = args.collect::<Vec<_>>().join(" ");
            return if command.is_empty() {
                format!("{} /D /S {mode}", quote_arg(exe))
            } else {
                format!("{} /D /S {mode} \"{command}\"", quote_arg(exe))
            };
        }
        std::iter::once(exe)
            .chain(args.iter().map(String::as_str))
            .map(quote_arg)
            .collect::<Vec<_>>()
            .join(" ")
    }
    fn build_environment(overrides: &std::collections::HashMap<String, String>) -> Vec<u16> {
        let mut vars = BTreeMap::<String, (String, String)>::new();
        for (key, value) in std::env::vars() {
            if key.contains(['\0', '=']) || value.contains('\0') {
                continue;
            }
            vars.insert(key.to_ascii_uppercase(), (key, value));
        }
        for (key, value) in overrides {
            if key.contains(['\0', '=']) || value.contains('\0') {
                continue;
            }
            vars.insert(key.to_ascii_uppercase(), (key.clone(), value.clone()));
        }
        vars.entry("TERM".into())
            .or_insert_with(|| ("TERM".into(), "xterm-256color".into()));
        vars.entry("COLORTERM".into())
            .or_insert_with(|| ("COLORTERM".into(), "truecolor".into()));
        vars.entry("TERM_PROGRAM".into())
            .or_insert_with(|| ("TERM_PROGRAM".into(), "CliDeck".into()));
        let mut block = Vec::new();
        for (_, (key, value)) in vars {
            block.extend(wide_null(&format!("{key}={value}")));
        }
        block.push(0);
        block
    }
    fn last_error(operation: &str) -> String {
        format!("{operation} failed with Win32 error {}", unsafe {
            GetLastError()
        })
    }
}

#[cfg(not(windows))]
mod windows_impl {
    use super::*;
    use std::process::{Child, Command, Stdio};

    pub struct PtyProcess {
        child: Child,
        writer: Option<std::process::ChildStdin>,
        reader: Option<std::process::ChildStdout>,
    }
    impl PtyProcess {
        pub fn spawn(spec: &PtySpawnSpec, _cols: u16, _rows: u16) -> Result<Self, String> {
            let mut command = Command::new(&spec.exe);
            command
                .args(&spec.args)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            if let Some(cwd) = &spec.cwd {
                command.current_dir(cwd);
            }
            command.envs(&spec.env);
            let mut child = command.spawn().map_err(|error| error.to_string())?;
            let writer = child
                .stdin
                .take()
                .ok_or_else(|| "child stdin unavailable".to_string())?;
            let reader = child
                .stdout
                .take()
                .ok_or_else(|| "child stdout unavailable".to_string())?;
            Ok(Self {
                child,
                writer: Some(writer),
                reader: Some(reader),
            })
        }
        pub fn write_input(&mut self, bytes: &[u8]) -> std::io::Result<()> {
            let writer = self.writer.as_mut().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::BrokenPipe, "PTY writer was transferred"))?;
            writer.write_all(bytes)?;
            writer.flush()
        }
        pub fn take_writer(&mut self) -> Result<Box<dyn Write + Send>, String> {
            self.writer.take().map(|writer| Box::new(writer) as Box<dyn Write + Send>).ok_or_else(|| "PTY writer was transferred".into())
        }
        pub fn take_reader(&mut self) -> Option<std::process::ChildStdout> {
            self.reader.take()
        }
        pub fn resize(&self, _cols: u16, _rows: u16) -> Result<(), String> {
            Ok(())
        }
        pub fn try_exit_status(&mut self) -> Result<Option<i32>, String> {
            self.child
                .try_wait()
                .map(|status| status.map(|value| value.code().unwrap_or(-1)))
                .map_err(|error| error.to_string())
        }
        pub fn kill(&mut self) -> Result<(), String> {
            self.child.kill().map_err(|error| error.to_string())
        }
    }
}

pub use windows_impl::PtyProcess;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::PtySpawnSpec;
    use std::io::Read;
    use std::time::{Duration, Instant};

    #[cfg(windows)]
    #[test]
    fn conpty_reads_echo_and_returns_zero() {
        let mut spec = PtySpawnSpec::new("cmd.exe");
        spec.args = vec!["/D".into(), "/C".into(), "echo HELLO_CM_PTY".into()];
        let mut process = PtyProcess::spawn(&spec, 120, 30).unwrap();
        let mut reader = process.take_reader().unwrap();
        let reader_thread = std::thread::spawn(move || {
            let mut output = String::new();
            let result = reader.read_to_string(&mut output);
            (result, output)
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        let exit_code = loop {
            if let Some(code) = process.try_exit_status().unwrap() {
                break Some(code);
            }
            if Instant::now() >= deadline {
                break None;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        drop(process);
        let (read_result, output) = reader_thread.join().unwrap();
        read_result.unwrap();
        assert!(output.contains("HELLO_CM_PTY"), "output was {output:?}");
        assert_eq!(exit_code, Some(0));
    }

    #[cfg(windows)]
    #[test]
    fn job_allows_explicit_breakaway_while_keeping_kill_on_close() {
        use windows_sys::Win32::System::JobObjects::{
            JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };
        let mut spec = PtySpawnSpec::new("cmd.exe");
        spec.args = vec!["/D".into(), "/C".into(), "echo BREAKAWAY_TEST".into()];
        let process = PtyProcess::spawn(&spec, 80, 24).unwrap();
        let flags = process.job_limit_flags().unwrap();
        assert_ne!(flags & JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, 0);
        assert_ne!(flags & JOB_OBJECT_LIMIT_BREAKAWAY_OK, 0);
    }

    #[cfg(windows)]
    #[test]
    fn pwsh_session_history_isolation_keeps_up_arrow_clean() {
        let shell_key = if crate::shell::detect_shells().iter().any(|s| s.key == "pwsh") {
            "pwsh"
        } else {
            "powershell"
        };
        let mut spec =
            crate::shell::build_shell_launch(shell_key, None, None, &Default::default()).unwrap();
        crate::shell::apply_shell_history_isolation(
            &mut spec,
            shell_key,
            &crate::shell::ShellHistoryMode::Session,
        );
        let mut process = PtyProcess::spawn(&spec, 120, 30).unwrap();
        let mut reader = process.take_reader().unwrap();
        let collected = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let reader_buf = std::sync::Arc::clone(&collected);
        let reader_thread = std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                if let Ok(mut guard) = reader_buf.lock() {
                    guard.push_str(&String::from_utf8_lossy(&buf[..n]));
                }
            }
        });
        let wait_for = |needle: &str, timeout_ms: u64| {
            let deadline = Instant::now() + Duration::from_millis(timeout_ms);
            while Instant::now() < deadline {
                if collected.lock().is_ok_and(|s| s.contains(needle)) {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(40));
            }
            false
        };
        assert!(wait_for("PS ", 8000), "shell prompt never appeared");
        std::thread::sleep(Duration::from_millis(200));
        let _ = process.write_input(b"\x1b[A\x1b[A");
        std::thread::sleep(Duration::from_millis(300));
        let _ = process.write_input(b"echo CLEAN_TAB_HISTORY_OK\r\n");
        assert!(wait_for("CLEAN_TAB_HISTORY_OK", 6000), "echo never appeared");
        let _ = process.write_input(b"exit\r\n");
        std::thread::sleep(Duration::from_millis(400));
        drop(process);
        let _ = reader_thread.join();
        let output = collected.lock().unwrap().clone();
        assert!(
            !output.contains("Set-PSReadLineOption"),
            "bootstrap command leaked into Up Arrow history: {output:?}"
        );
    }
}
