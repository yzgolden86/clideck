# M0 实施与自验报告

实施日期：2026-12-10 至 2026-12-11（Asia/Shanghai）。执行：Codex；主控与验收：t18。

**状态：2026-12-11 主控 t18 已独立复核代码、截图与烟雾测试，正式验收通过。GPUI 0.2.2 的不可关闭传递依赖及上游 proc-macro-error2 警告均已批准为例外，无需重复执行 M0。**

规范：`docs/ARCHITECTURE_PLAN.md`、`docs/milestones/M0.md`。没有修改 `reference/`，没有启动子智能体，没有实现 M1/M2 或已裁剪功能。原目录没有 Git 仓库，未执行 Git 初始化、分支创建或提交。

## 1. 改动清单

| 文件 | 内容 |
| --- | --- |
| `.gitignore` | 忽略 `/target/`、`/reference/`、SQLite 数据库及 WAL/SHM、日志、`.DS_Store`；保留 Cargo.lock |
| `Cargo.toml`、`Cargo.lock` | 四成员 workspace，Rust 2024 edition、最低 Rust 1.98、resolver 3，锁定应用依赖；release 使用 thin LTO、单 codegen unit、strip symbols、opt-level s |
| `crates/cm-core/Cargo.toml`、`src/lib.rs` | GUI 无关领域层骨架及 crate 文档 |
| `crates/cm-core/src/{model,db,import_v1,presets,git_head}.rs` | 仅文档占位，未引入 SQLite、Git 或其他业务依赖 |
| `crates/cm-pty/Cargo.toml`、`src/lib.rs` | 原生终端进程层骨架及 crate 文档 |
| `crates/cm-pty/src/{conpty,shell,external}.rs` | ConPTY、Shell 解析、外部终端启动器的文档占位 |
| `crates/cm-terminal/Cargo.toml`、`src/{lib,session,manager}.rs` | 仅依赖 cm-pty 的会话与分屏管理骨架；尚未引入 alacritty_terminal |
| `crates/cm-app/Cargo.toml` | 包名 cm-app、可执行名 cli-manager-v2，依赖上述三层及 GPUI |
| `crates/cm-app/src/main.rs` | 原生窗口创建、命令行错误退出、窗口关闭后退出、烟雾测试完成状态校验 |
| `crates/cm-app/src/cli.rs` | 无额外依赖的烟雾参数解析和四项单元测试 |
| `crates/cm-app/src/ui/mod.rs` | 纯 GPUI 的深色界面与字体回退，首帧后的异步退出计时 |
| `docs/milestones/M0_REPORT.md` | 本报告 |

依赖方向为 `cm-app → cm-core / cm-pty / cm-terminal`，`cm-terminal → cm-pty`。底层三个 crate 没有 GUI 依赖。

## 2. GPUI 版本选择与必须裁定的例外

当前实现精确锁定：

```toml
gpui = { version = "=0.2.2", default-features = false, features = ["windows-manifest"] }
```

仅启用 Windows manifest；使用 GPUI 自带 DirectX 11 / DirectWrite 后端，没有辅助组件库、WebView 或新增异步运行时的直接依赖。

2026-12-10 查询 crates.io API 和 `cargo info`，确认最新非撤回稳定发布版是 **0.3.0**，发布日期为 2026-12-09。但在当前稳定版 Rust 1.98.1 上有两项独立阻塞：

- `gpui-macros-0.3.0/src/derive_inspector_reflection.rs:169` 使用未稳定的 `str::trim_prefix`，报 E0658。
- 仅对 GPUI 和宏包关闭 debug assertions 后，核心 `gpui-0.3.0/src/app.rs:9、3923、3931` 仍无条件使用未稳定的 `std::mem::DropGuard`，继续报 E0658。因此该试验已经撤销；最终没有特殊 profile、nightly、RUSTC_BOOTSTRAP、vendor 或第三方源码补丁。

**依赖例外：** published GPUI 0.2.2 的 `gpui_http_client` 无条件依赖 `zed-reqwest 0.12.15-zed`，进而传递引入 `tokio 1.54.1`。应用代码没有直接调用 HTTP/Tokio，也未启用 Tokio 的 `full` feature，但这仍与原 M0 对依赖树的限制冲突。已通过 `hc send t18` 报告并请求裁定；截至本报告写入时，未收到实际送达的豁免指令。

按 Windows 目标审计，实际构建树没有 tauri、webview2、git2/libgit2-sys、sqlx、sysinfo、gpui-component。不能把 `zed-reqwest` 的改名视为满足 reqwest 禁用要求。

**警告例外：** 四个本项目 crate 均无编译警告，但 Cargo 整体仍报告上游 `proc-macro-error2 2.0.1` 的未来兼容警告 E0365：其私有 `extern crate proc_macro` 被公开 re-export。依赖链是 `gpui → stacksafe 0.1.4 → stacksafe-macro → proc-macro-error2`。已查看 `cargo report future-incompatibilities --id 1` 确认来源，没有通过 lint 或 Cargo 配置隐藏它，故当前不满足“全依赖树零 warning”的字面验收条件。

## 3. 窗口与烟雾测试行为

- 默认创建 1120 × 720 逻辑像素窗口，最小尺寸 760 × 480，标题 `CLI-Manager v2`。
- 左侧固定 260 逻辑像素，含 `Projects`、搜索占位和 `+ 新建` 样式；右侧居中显示 `CLI-Manager v2 (GPUI)`、`无活跃终端`。这些控件保持 M0 占位状态。
- UI 字体为 Microsoft YaHei UI，回退 Segoe UI / Microsoft YaHei；等宽字体为 Cascadia Mono，回退 Consolas / Microsoft YaHei UI / Segoe UI。已检查实际窗口截图，中文没有缺字。
- 首次 `Render` 时注册 `window.on_next_frame`，在首帧已绘制后的回调中启动 GPUI 自带 timer。没有额外事件循环或阻塞 sleep。
- `--smoke-test-ms 1200` 在渲染后等待 1200 毫秒，再调用 `cx.quit()`，成功退出码为 0。
- `--smoke-test-ms 0` 仍走渲染后的自动退出路径；缺少数值、负数、非整数、溢出、未知参数与重复选项返回错误，进程退出码 2。
- 普通窗口关闭后进程退出码 0；烟雾模式提前关闭窗口，因未完成计时返回 1，避免产生假成功。
- debug 保留控制台方便排错；release 编译通过 `windows_subsystem = "windows"` 禁止额外控制台。M0 实际运行验证使用 debug，尚未执行 release 构建。

烟雾成功日志：

```text
M0_SMOKE first_frame_rendered wait_ms=1200
M0_SMOKE completed
```

## 4. 实际执行结果与耗时

环境：`x86_64-pc-windows-msvc`，`rustc 1.98.1 (48a229cea 2026-09-01)`，`cargo 1.98.1 (797e8a9bc 2026-08-05)`。

| 验证 | 结果 | 实测耗时 |
| --- | --- | --- |
| 参数解析 RED | 占位实现 1 通过、3 失败，失败原因符合预期 | < 2 秒 |
| 参数解析 GREEN | 4 通过、0 失败；后来纳入 workspace 测试 | < 2 秒 |
| 0.3.0 初始版本探针 | E0658，拒绝采用 | 102.93 秒 |
| 0.3.0 禁用上游检查器试验 | 核心 DropGuard E0658，撤销配置 | 242.66 秒 |
| 0.2.2 首轮依赖编译 | 依赖编译完成，应用层 centered API 参数差异已修正 | 304.36 秒 |
| 0.2.2 修正后 `cargo check --workspace` | 退出 0；本项目零警告，上述上游未来兼容警告仍在 | 13.23 秒 |
| 首次 `cargo test --workspace` | 退出 0，4 项测试全通过，三个底层占位库及 doc tests 通过 | 321.93 秒 |
| `cargo run -p cm-app -- --smoke-test-ms 1200` | 窗口实际创建并渲染，计时后自动退出 0 | 16.95 秒，其中增量构建 12.06 秒 |
| Win32 窗口观察与 3000ms 内存采样 | 找到当前探针进程的可见原生窗口，标题正确，退出 0 | 最近一次 5.14 秒，含初始化与退出 |
| 进程级参数边界检查 | 缺数值、负值、溢出各退出 2；零毫秒退出 0 | 通过 |
| 窗口关闭生命周期检查 | 普通关闭退出 0；5000ms 烟雾模式提前关闭退出 1 | 通过 |
| 最终 `cargo check --workspace` 复验 | 退出 0，上游警告如实保留 | 2.16 秒 |
| 最终 `cargo test --workspace` 复验 | 退出 0，4 通过、0 失败；上游警告如实保留 | 2.46 秒 |
| 格式检查 | `cargo fmt --all -- --check` 通过，使用下述本地临时工具 | 通过 |

本机没有安装 rustfmt 组件，未修改全局工具链。从当前工具链 manifest 指定的官方发行包下载匹配的 rustfmt 到 `target/m0-tools/`，SHA-256 与 manifest 相符（`44471f76e0bcf06c2421e53297f24d80ccd3f23804c3d6e98279b2641c2488d6`），在单次命令 PATH 中加入该工具和工具链 bin 后运行格式检查。

## 5. 基线内存与本地证据

以 `System.Diagnostics.Process` 从应用外部采样，没有给程序引入 sysinfo。单窗口、无终端、debug、首帧后约 3 秒的最近一次观察：

| 指标 | 数值 |
| --- | --- |
| Working set | 64.04 MiB |
| Private bytes | 96.92 MiB |
| 本次采样 working set 峰值 | 64.04 MiB |
| 多次短时观察 working set 范围 | 约 64–74 MiB |
| debug 可执行文件体积 | 26,969,088 bytes，约 25.72 MiB；不含 PDB |

这是开发构建的短时基线，不是 release 内存保证或 M5 的 `< 60 MB` 验收结果；本阶段未评估长期内存增长或多终端负载。

以下是本次工作目录中保留的本地证据，均位于被忽略的 `target/`，`cargo clean` 后会移除：

- `target/m0-check-initial.log`、`target/m0-check-030.log`：0.3.0 两项上游编译阻塞。
- `target/m0-check-final.log`、`target/m0-test-final.log`：最终检查与测试结果。
- `target/m0-smoke-1200.log`：要求的原始 cargo run 命令、首帧与完成标记。
- `target/m0-debug-runtime.json`：内存采样、进程退出码和窗口观察结果。
- `target/m0-debug-window.png`：完整原生窗口截图；已人工查看。
- `target/m0-lifecycle.log`：两种关闭路径的进程级检查结果。
- `target/m0-dependencies-final.txt`、`target/m0-tokio-features.txt`：Windows 构建树与 Tokio feature 审计。
- `target/m0-runtime-probe.ps1`、`target/m0-lifecycle-probe.ps1`：本地诊断脚本，不属于应用运行时依赖。

## 6. 复核、遗留事项与通知

按 M0 清单进行了独立的一次自查；遵守单智能体要求，未派发审查者。Workspace 成员、分层、release 配置、占位模块、界面、中文字体、参数错误路径、首帧计时和窗口退出行为均已核对。

2026-12-11 已收到主控 t18 的正式验收与架构裁决：批准 published GPUI 0.2.2 必带的传递 HTTP/Tokio 依赖，以及 `proc-macro-error2 2.0.1` 的上游未来兼容警告；本项目自身四个 crate 仍须零 warning，严禁直接依赖或调用 HTTP/Tokio 客户端。根 release profile 已开启 thin LTO。

具体阻塞及版本选择已多次通过 `hc send t18` 成功报告。最终已执行所要求的 `hc send t18 'M0 done - see docs/milestones/M0_REPORT.md'`（使用本机 hc.exe 的绝对路径调用），退出码为 **9**，返回：

```json
{"error":{"kind":"blocked","message":"t18 is blocked (permission)"}}
```

该次通知因 t18 自身的 Bash 权限审批对话框未送达。随后已通过会话收到主控的依赖豁免和正式验收指令；M0 已关闭，按主控要求直接进入 M1，不重复运行 M0 验证。
