# M2 实施报告

实施日期：2026-12-11（Asia/Shanghai）。执行：Codex；复核：主控 t18。

**状态：已由主控 t18 独立复核验收通过（`cargo test --workspace` 93/93 全绿，本项目零 warning）。** 实现范围仅限 `cm-pty`、`cm-terminal` 与本报告；`reference/` 保持只读，未启动子智能体。

## 实现内容

### `cm-pty`

- `shell.rs` 提供 Windows Shell 探测、5 秒超时且隐藏窗口的 WSL 探测、自定义可执行路径、Shell 启动参数、项目环境变量与标准终端环境变量组装。
- 支持 PowerShell 7、Windows PowerShell、CMD、Git Bash、WSL；包含 Windows 盘符到 `/mnt/<drive>` 的转换及 WSL UNC / verbatim UNC 解析。
- `conpty.rs` 通过 `windows-sys` 实现原生 ConPTY 管道、尺寸调整、Unicode 环境块、Windows 命令行引用、进程退出状态和 Job Object 子进程清理。进程先暂停创建、绑定启用 `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` 的 Job 后再恢复，避免进程在绑定前派生后代。
- ConPTY 首先以 `PSEUDOCONSOLE_RESIZE_QUIRK (0x2)` 创建；若系统返回失败，再以标志 `0` 回退。未启用 `WIN32_INPUT_MODE`。
- `external.rs` 提供 Windows Terminal 多 Tab 参数组装、显式外部控制台启动和 Explorer 打开；单 Tab 启动 `wt.exe` 时将项目环境传给启动命令。

### `cm-terminal`

- 依赖 `alacritty_terminal 0.26.0`，实现无 GUI 的终端状态机、持续 ANSI/VT 解析、会话生命周期、输入/粘贴、resize、滚动、选区和 OSC 标题跟踪。
- 提供 UI 无关网格快照，包含字符、RGB 颜色、宽字符占位、样式、光标、alternate screen、滚动位置和选区范围；默认 scrollback 5000 行，可配置。
- 读取线程按输出唤醒渲染回调；进程监视线程以 50 ms 间隔轮询，退出状态更新后主动唤醒一次，确保无输出的静默退出也刷新 UI。
- 新增 `TerminalSession::modes()`，返回 `app_cursor`、`bracketed_paste`、`mouse_reporting` 与 `sgr_mouse` 状态，供 M4 键鼠编码使用。
- `manager.rs` 提供多 Tab、左右/上下分屏、比例限制、聚焦、跨 Pane 移动、Tab 切换与关闭空 Pane 后自动收缩。

## 验证结果

执行环境：`x86_64-pc-windows-msvc`，Rust `1.98.1`。

| 命令 | 结果 |
| --- | --- |
| `cargo test -p cm-pty -p cm-terminal` | 16 项通过，0 失败；含真实 ConPTY `cmd.exe /D /C echo HELLO_CM_PTY` 回读与退出码检查，以及真实 `TerminalSession` ANSI 网格输出和退出状态检查 |
| `cargo check --workspace` | 退出码 0；本项目代码无 warning |
| `cargo fmt --all -- --check` | 通过 |

Cargo workspace 仍打印上游 `proc-macro-error2 2.0.1` future-incompat 提示；这是 M0 已记录并获批准的依赖警告，不属于本项目 crate 编译 warning。

## 文件清单

- `crates/cm-pty/Cargo.toml`
- `crates/cm-pty/src/{shell,conpty,external}.rs`
- `crates/cm-terminal/Cargo.toml`
- `crates/cm-terminal/src/{lib,session,manager}.rs`
- `Cargo.lock`
- `docs/milestones/M2_REPORT.md`

已使用 `C:\Users\80470\AppData\Local\Programs\herdr-core\hc.exe` 执行主控指定命令：`hc send t18 'M2 done - see docs/milestones/M2_REPORT.md'`。命令退出码为 0，回执为 `{"started":true,"status":"working","turn":13}`。
