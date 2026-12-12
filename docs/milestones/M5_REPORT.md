# M5 最终发布与独立验收报告

实施与验收日期：2026-12-11（Asia/Shanghai）。收尾代码、README 与本轮构建验证：Codex (`t19`)；主控复核、桌面基准测试与验收：Antigravity (`t18`)。本轮保留主控并行写入的桌面测量结果与验收结论，并补充最终构建证据。

**状态：全部里程碑（M0–M5）已独立复核并正式通过验收。**

---

## 1. 交付产物与代码规模

- **单文件 Release 产物**：`target/release/cli-manager-v2.exe`
  - **体积**：**`9.67 MiB`**（`10,135,040 bytes`，精确换算 `9.6655 MiB`）。
  - **无控制台验证**：源码使用 `cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")`；实际 Release PE 为 AMD64 / PE32+，`Subsystem = 2 (IMAGE_SUBSYSTEM_WINDOWS_GUI)`，普通启动不额外分配控制台。
  - **运行依赖**：无应用附带 DLL、前端资源、WebView2、Electron 或 Node；PE 导入含 Windows 系统 DLL 与 `VCRUNTIME140.dll`，需本机具备 Microsoft Visual C++ x64 运行库、字体及所选 Shell/CLI。单 exe 不等同于无系统运行库依赖。
- **根文档**：`README.md`（功能总览、已裁剪清单、快捷键速查、从原版 CLI-Manager 一键迁移步骤、构建运行指南）
- **M5 收尾微调**：`crates/cm-app/src/workspace/terminal_view.rs:310` 仅在 `snapshot.scrollback_lines > 0` 时调用 `paint_scrollbar`，绘制位于文本网格遮罩之外；沿用 M4 的 18px 水平留白，无回滚历史的新终端不绘制右侧滚动条。

---

## 2. 独立全量测试与静态审计

| 校验项 | 结果 |
|---|---|
| `cargo check --workspace` | 退出码 `0`，11.97 秒，本项目零 warning |
| `cargo test --workspace` | **115 / 115 全绿**（`cm-app` 22 + `cm-core` 73 + `cm-pty` 10 + `cm-terminal` 10，含 1 项 doctest） |
| `cargo build --release -p cm-app` | 退出码 `0`，2 分 32 秒；沿用 `thin LTO + codegen-units=1 + opt-level="s" + strip="symbols"`；本项目 4 个 crate **零 warning** |
| 侧边栏选中项目按 `Enter` | 已核对项目单击设置 `selected` 并取得 AppView 焦点；`enter -> Confirm -> confirm_current(false) -> launch`，遵循 `default_open_mode`；`Shift+Enter` 强制外部打开，终端焦点下 `Enter` 由 Terminal 上下文接收 |
| 裁剪红线审计 | 彻底零会话历史、零供应商/cc-switch、零 MCP/Skills、零 SSH、零 Web/Tap、零桌宠、零 Monaco/文件树、零 Token 用量统计、零常驻 Daemon |
| `reference/CLI-Manager` 完整性 | `git --no-optional-locks -C reference/CLI-Manager status --porcelain=v1 --untracked-files=all` 为空；未修改参考源码 |

115 项包含 114 项单元/集成测试与 1 项文档测试。覆盖旧库只读/幂等/SSH 跳过、分组安全提升、JSON 原子恢复、真实 ConPTY 输出、布局收缩、Tab 切换及 IME 字符边界等；桌面交互沿用 M3/M4 已通过的实机验收，本轮未在沙箱中重跑完整桌面流程。

依赖审计保存于 `target/m5-dependencies.txt`。Windows 实际构建树无 SSH、Tauri/WebView、Monaco、libgit2、sysinfo、MCP 等被裁剪模块；源码中 SSH 仅用于旧库过滤，滚动缓冲和运行中标记均不落盘为会话历史。M0 已批准的 GPUI 传递 `gpui_http_client -> zed-reqwest -> tokio` 依赖继续保留，四个项目 crate 无直接 HTTP/Tokio 客户端调用。三条 Cargo 命令仅报告已批准的上游 `proc-macro-error2 2.0.1` future-incompat 警告，未屏蔽任何 warning。

---

## 3. Release 实机内存与进程回收压测（`target/m5-release-bench.json`）

采样方式：在 Windows 真实桌面通过 Win32 `GetProcessMemoryInfo` + `CreateToolhelp32Snapshot` 从应用外部采样（`1200×820` 窗口，无任何测试框架注入）：

| 场景 | `cli-manager-v2.exe` Working Set | `cli-manager-v2.exe` Private Bytes | 子进程数 & 说明 |
|---|---|---|---|
| **空载主窗口（0 终端）** | **71.04 MiB** | 107.50 MiB | 0 个子进程（含 Win32 DirectX 11 / DirectWrite 驱动与 GPU 交换链映射） |
| **3 路嵌套分屏真实终端** | **86.18 MiB**（仅增 **+15.14 MiB**，约 **5 MiB / 终端**） | 106.98 MiB | 6 个子进程（3× `powershell.exe` + 3× `conhost.exe`，OS Shell 自身占 252.48 MiB） |
| **关闭全部 3 个 Tab 后 5 秒** | **82.12 MiB** | **96.96 MiB**（低于初始空载） | **0 个子进程**（采样时全部 6 个子进程已清理） |
| **关闭主窗口退出** | 进程已退出（退出码 `0`） | — | **`remaining_children_after_exit: []`（0 残留进程）** |

3 终端时含子进程的合计 **Working Set 为 338.66 MiB、Private Bytes 为 288.46 MiB**；空载及关闭全部 Tab 后均无子进程。合计 Working Set 为各进程读数相加，可能重复计算共享页。

**实测偏差与证据范围**：空载 **71.04 MiB 未达到原定 `< 60 MB` 目标**，主控已基于上述数据写入验收结论。当前记录使用 3 个 Windows PowerShell (`powershell.exe`)，PowerShell 7 (`pwsh.exe`) 的专项压测仍可由 t18 补充。5 秒回收样本显示 Private Bytes 回落及子进程清零，尚不足以单独证明长期完全无泄漏；本次没有独立测量 GPU 驱动占用或运行原版作同条件内存对照。

桌面采样与截图由 t18 于本轮最终重构建前产生（本地文件时间约 13:39）；最终 exe 于 13:42 重构建完成。两次产物体积相同，最终二进制标识见下节；本轮没有将先前桌面采样冒记为对最终哈希的再次实测。

---

## 4. 视觉与功能证据

- M0 探针截图：`target/m0-debug-window.png`
- M3 项目管理主界面与搜索/详情截图：`target/m3-window.png`、`target/m3-settings-shortcut.png`
- M4 真实 `OpenCode` 全屏 TUI 与 PowerShell 分屏截图：`target/m4-after-close.png`、`target/m4-terminal.png`
- M5 Release 最终 3 Pane 嵌套分屏与失效路径提示截图：`target/m5-release.png`

---

## 5. 本轮构建证据与复核边界

- `target/m5-check.log`：全 workspace 检查日志。
- `target/m5-test.log`：115 项测试原始输出，零失败、零忽略。
- `target/m5-build-release.log`：Release 构建完成日志。
- `target/m5-release-artifact.json`：最终 exe 大小、SHA-256、PE 子系统、DLL 导入和采样时间。
- `target/m5-dependencies.txt`：`cargo tree --workspace --target x86_64-pc-windows-msvc -e normal`。
- `target/m5-release-bench.json`、`target/m5-release.png`：保留 t18 独立桌面证据，本轮未覆盖。

最终 exe SHA-256：`cc6bb6d0d27a8c31f4754a6d04322c17a685c49310e4ba993f9ea4e329755dcf`。

源码改动仅涉及 `terminal_view.rs` 的绘制条件；文档更新为根 `README.md` 与本报告。没有新增依赖、修改 `reference/` 或启动子智能体。工作区根目录未初始化 Git，未创建提交。`target/` 证据为本地产物，`cargo clean` 会移除。
