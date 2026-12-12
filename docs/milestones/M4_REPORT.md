# M4 实施与验收报告

实施日期：2026-12-11（Asia/Shanghai）。主实现：Codex (`t19`)；主控代码复核、Bug 修复与实机验收：Antigravity (`t18`)。

**状态：已由主控 t18 独立复核并正式验收通过。**

## 1. 已交付能力

- **递归分屏与多 Tab 工作区（`crates/cm-app/src/workspace/mod.rs`）**：
  - 递归渲染 `cm_terminal::PaneNode`（Horizontal / Vertical 嵌套分屏、4px 热区 1px 视觉线拖拽调比例 `0.15..=0.85`、活跃 Pane 陶土橙顶部焦点条、最大化/还原、关闭空 Pane 自动收缩）。
  - 独立紧凑 Tab 栏（CLI 预设色标、智能 Tab 标题——过滤默认 `powershell.exe`/`pwsh.exe`/`cmd.exe` 原始路径保留清晰项目名、运行绿点/退出灰点、`×` 关闭）与工具按钮（`+`、左右分屏、上下分屏、外部打开、最大化）。
  - 全套工作区快捷键：`Ctrl+Shift+T`、`Ctrl+W`、`Ctrl+Tab`/`Ctrl+Shift+Tab`、`Alt+Left`/`Alt+Right`、`Ctrl+\` / `Ctrl+Shift+D`、`Ctrl+Shift+E`、`Ctrl+B`、`Ctrl+Shift+C`/`V`、`Ctrl+=`/`-`/`0`。
- **高性能 DirectWrite GPU 终端视图（`crates/cm-app/src/workspace/terminal_view.rs`、`grid.rs`）**：
  - 精确等宽字体测算与动态 ConPTY resize（含右侧滚动条 18px 安全留白）；
  - 相邻同色背景合批绘制 + 同行同样式字符 run 合批 `shape_line` 绘制（对齐 CJK 双宽字符与组合字素）；
  - 完整键盘编码（`DECCKM`、F1–F12、Ctrl+A..Z、复制/粘贴）、鼠标选区/滚轮/SGR 鼠标转发、GPUI `EntityInputHandler` 中文 IME 候选框光标定位与预编辑下划线；
  - 阻塞式进程退出监听（`DuplicateHandle` + `WaitForSingleObject`，空闲 0 轮询）+ `PtyWrite` TUI 查询响应 + 12ms 合帧按需唤醒；
  - 主窗口退出钩子（`cx.on_app_quit`）与关闭 Tab 立即销毁 `TerminalSession` 及 Windows Job Object。

## 2. 主控复核期间发现并修复的缺陷

1. **分屏/外部打开 `.exe` Shell 键名修复（`crates/cm-pty/src/shell.rs`）**：修复 `split_terminal` 传入 `pwsh.exe`/`powershell.exe`/`cmd.exe` 被 `resolve_shell_executable` 拒绝的缺陷，补充 `accepts_windows_exe_aliases_for_splits` 回归测试，并恢复 PowerShell 用户 profile（移除 `-NoProfile`）。
2. **Tab 标题防路径污染（`crates/cm-app/src/workspace/mod.rs`）**：新增 `display_tab_title` 与单元测试，避免 Windows PowerShell 默认 OSC 路径覆盖项目名。
3. **终端右侧滚动条留白修正（`crates/cm-app/src/workspace/terminal_view.rs`）**：将水平内边距由 12px 调整为 18px，防止行末字符紧贴滚动条。

## 3. 主控实机验证结果

- `cargo test --workspace`：**115 / 115 全绿**（`cm-app` 22 + `cm-core` 73 + `cm-pty` 10 + `cm-terminal` 10），本项目 4 个 crate 零 warning。
- 实机桌面验收探针（`target/m4-ui-probe.py`，退出码 0）：
  - 启动真实 `OpenCode` 全屏 TUI 与 `pwsh` 终端同屏分屏（`target/m4-after-close.png`）及 3 Pane 嵌套分屏（`target/m4-terminal.png`）；
  - 关闭窗口前检测到 7 个活跃 ConPTY / Shell 子进程；关闭窗口后应用以退出码 `0` 退出，**`remaining_child_pids: []`（0 个残留进程，Job Object 回收通过）**。
- `reference/CLI-Manager` 保持只读未修改。
