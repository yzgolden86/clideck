# CLI-Manager v2（精简重构版）架构拆解与实施方案

> 上游参考仓库：`reference/CLI-Manager`（`https://github.com/dark-hxx/CLI-Manager`，已拉取至本地，仅作只读参考）
> 目标环境：Windows (`x86_64-pc-windows-msvc`，当前实测 `rustc 1.98.1` / `cargo 1.98.1`)
> 协作模式：Antigravity (`t18`) 主控设计与验收 + Codex (`t19`) 分阶段代码实现
>
> ### 已锁定产品与架构决策（用户确认）
> - **底层技术栈**：**方案 A — 纯 Rust + GPUI (`gpui = "=0.2.2"`，DirectX 11 / DirectWrite GPU 渲染，稳定版 Rust `1.98.1`) + `alacritty_terminal` + 原生 Windows ConPTY**
>   - *M0 架构裁决记录*：`gpui 0.3.0` 无条件依赖 unstable `DropGuard` 无法在稳定版编译，故锁定 published `gpui = "=0.2.2"`；批准其无法关闭的传递依赖（`gpui_http_client`/`zed-reqwest`/`tokio`）及上游 `proc-macro-error2 2.0.1` future-incompat 警告作为上游例外，要求本项目自身 4 个 crate 保持零 warning 且严禁直接依赖/调用 HTTP 或 Tokio 客户端。
> - **终端形态**：内置多 Tab + 基础左右/上下分屏终端，**同时保留外部终端（Windows Terminal / PowerShell）一键打开**
> - **数据迁移与轻量增强**：支持**一键导入原版 CLI-Manager (`cli-manager.db`)** 的分组与项目；支持极简读取 **`.git/HEAD` 显示当前分支**（零 `libgit2` 依赖）
> - **严格裁剪红线**：**彻底砍掉会话历史（Session History）**、供应商管理 / cc-switch、模型价格 / Token 统计看板、MCP / Skills / 扩展、SSH 远程主机、Web / 手机 Tap、桌面宠物、Monaco 编辑器、文件树、Worktree 冲突向导、WebDAV 同步、常驻后台 Daemon。任何阶段均不得重新引入以上模块。

---

## 1. 上游 CLI-Manager 深度诊断

### 1.1 关键事实：为什么原版这么吃内存？

经拉取并分析源码确认：**原版 `CLI-Manager` 并非 Electron，而是 `Tauri 2 + Rust + React 19 + WebView2`**。
但它在使用体感上依然“像 Electron 一样重且吃内存”，根本原因有四点：

1. **WebView2（Chromium）基础税无法消除**：Windows 上 WebView2 会拉起 4~6 个 Chromium 子进程（Browser/GPU/Renderer/Network 等），空载即占约 150~300 MB。
2. **极度臃肿的前端依赖**：`package.json` 同时引入了 `monaco-editor`、`@xterm/xterm` + `WebglAddon`（多终端产生多 WebGL 上下文）、`@mantine/core`、`recharts`、`katex`、`emoji-mart`、`@lobehub/icons`、`react-diff-view`、`react-syntax-highlighter`、`opencc-js` 等。
3. **版本演进严重膨胀**：
   - `V0.0.1`：仅 **~50 个文件**（极简 Sidebar 项目树 + TerminalTabs + SQLite + ConPTY）
   - `V0.1.0`：170 个文件
   - `V0.2.0`：373 个文件
   - `V1.0.0`：727 个文件
   - `V1.5.4 (HEAD)`：**2,364 个文件、19 个设置子页面、4 个 Rust 可执行文件**（`cli-manager`、`cli-manager-daemon`、`cli-manager-web-daemon`、`cli-manager-codex-proxy`）。
4. **后台重负载**：11 类 AI CLI 历史日志全量扫描与索引、文件系统 `notify` 监听、`libgit2`、`sysinfo`、桌面宠物悬浮窗、内嵌 Web/Tap 手机服务、SSH Agent 桥接。上游最近提交（如 `#301`）甚至专门在修 WebView2 虚拟内存耗尽崩溃和卡死恢复。

### 1.2 值得复用 / 借鉴的上游纯 Rust 资产

原版 `src-tauri/src/` 中有不少已踩过 Windows 坑的纯 Rust 底层代码可直接参考/移植：

| 上游路径 | 可复用内容 |
|---|---|
| `src-tauri/src/infrastructure/pty/platform/windows.rs` | 原生 `windows-sys` Windows ConPTY 创建、Resize、DLL 侧载与句柄安全回收 |
| `src-tauri/src/infrastructure/process/shell_resolver.rs` | PowerShell 7 (`pwsh`) / Windows PowerShell / CMD / Git Bash / WSL 自动探测 |
| `src-tauri/src/infrastructure/process/git_bash_paths.rs` & `wsl.rs` | Windows 下 Git Bash 与 WSL 路径解析 |
| `src-tauri/src/features/terminal/external_console.rs` | Windows 外部交互控制台启动（不继承日志管道、正确处理环境块与 `CREATE_NEW_CONSOLE`） |
| `src/shared/lib/cliTools.ts` | AI CLI 工具预设清单（Claude / Codex / Gemini / Antigravity / OpenCode / Kimi / Qwen / Pi 等）与命令规范 |
| `src/shared/types/index.ts` & `src-tauri/src/infrastructure/storage/app_paths.rs` | `groups` / `projects` 原始表结构与 `~/.cli-manager/cli-manager.db` 路径（便于一键迁移旧数据） |

---

## 2. 功能裁剪矩阵（聚焦「多项目 + 多终端/CLI 智能体分类管理」）

### 2.1 保留与强化（核心 20% 能力）

| 模块 | 核心功能 | 说明 |
|---|---|---|
| **多级分组与项目树** | 多层级嵌套分组、折叠/展开、项目计数、拖拽排序与跨组移动、分组绑定默认路径（子项目可继承）、置顶（Pin）、图标/颜色标记 | 还原 `V0.0.1 ~ V0.1.0` 左侧树清爽体验；支持同一物理目录建立多个 CLI 入口（如 `Project [Claude]` / `Project [Codex]` / `Project [Shell]`） |
| **多 CLI 智能体与 Shell 管理** | 内置预设（Claude Code、Codex、Gemini CLI、Antigravity CLI、OpenCode、Kimi、Qwen、Pi、普通 Shell、自定义命令）；支持项目级 Shell（Pwsh/PowerShell/CMD/WSL/Git Bash）、启动参数 `cli_args`、启动命令 `startup_cmd`、项目级环境变量 `env_vars` | 解决在 PowerShell 里开一堆窗口乱且难找项目的核心痛点 |
| **高效检索与过滤** | 侧边栏即时搜索（项目名/CLI 类型/分组名）、`全部 / 运行中 / 已置顶` 三态筛选、全局命令面板 `Ctrl+P` 秒搜秒启 | 项目一多时快速定位同类项目与已运行终端 |
| **轻量终端工作区** | 内置多 Tab 终端 + 基础左右/上下分屏 + 外部终端（Windows Terminal / PowerShell）一键打开；状态指示点（运行中/已退出）；路径失效检测 | 支持在单窗口内统一管理，也保留外部终端零负担模式 |
| **数据存储与旧库导入** | 本地轻量 SQLite（`rusqlite` bundled，仅 `groups` / `projects` 两张核心表）+ `settings.toml`；支持一键从原版 `cli-manager.db` 导入分组与项目 | 单文件、零外置服务、低内存、无缝平滑迁移 |
| **极简设置（单页）** | 默认 Shell、终端字体/字号、深浅主题、默认打开方式（内置 / 外部终端）、导入/导出 JSON 或旧库 | 彻底告别原版 19 页设置迷宫 |

### 2.2 坚决砍掉（原版 80% 冗余模块）

- ❌ **多供应商管理 / `cc-switch` 集成 / 模型价格与费用估算**（已有 Magpie 替代）
- ❌ **MCP / Skills / 扩展插件管理**
- ❌ **SSH 远程主机 / `cli-manager-ssh-agent` / 跳板机 / 代理诊断**
- ❌ **Web 管理服务 / `cli-manager-web-daemon` / 手机 Tap 工作台 / 扫码配对**
- ❌ **桌面宠物（Desktop Pet / `.clipet` / Codex Pets）**
- ❌ **11 来源历史会话全量扫描 / 历史 Diff 回看 / 会话编辑互转 / Prompt Library**
- ❌ **Token 用量分析看板 / ECharts / Recharts / 实时统计右栏 / Hook 通知与子 Agent 分屏**
- ❌ **内置 Monaco 代码编辑器 / 文件浏览器树 / 复杂 Git Diff 与 Worktree 冲突合并向导**
- ❌ **WebDAV 云同步 / 独立常驻 `cli-manager-daemon`**（单进程即开即用，关窗口即彻底释放内存）

### 2.3 可选轻量加分项（P2，零重依赖）

- 🔸 极简 Git 分支标签：直接读取 `.git/HEAD` 文本（<1ms，**不引入 `libgit2`**）
- 🔸 轻量常用命令片段：按项目或全局保存的短命令，一键发送到当前终端
- 🔸 文件夹右键菜单集成（Windows Explorer）

---

## 3. 底层技术架构选型对比

> 核心挑战：左侧项目管理树对任何 Rust GUI 都很容易，**真正的架构分水岭在于右侧「内置终端渲染」**——现代 AI CLI（Claude Code / Codex / OpenCode 等）重度依赖全屏 TUI、TrueColor、CJK 双宽字符、Box Drawing、Bracketed Paste 与 Windows 中文输入法（IME）。

| 维度 | 方案 A：Rust + **GPUI** (+ `gpui-component`) + `alacritty_terminal` + ConPTY（⭐ 推荐） | 方案 B：Rust + **egui / iced** (`wgpu`) + `alacritty_terminal` + ConPTY | 方案 C：纯 Rust GUI 项目管理器 + **外部 Windows Terminal**（极致轻量） | 方案 D：Tauri 2 极简裁剪版（对照组，不推荐） |
|---|---|---|---|---|
| **渲染底座** | DirectX 11 + DirectWrite 原生 GPU 渲染（Zed / Herdr 同款） | `wgpu` 原生 GPU 渲染 | 同 A/B，仅渲染侧边栏与弹窗，终端交由原生 Windows Terminal | Edge WebView2 (Chromium) |
| **空载 / 5 终端内存** | **~30–50 MB / ~70–120 MB** | **~20–45 MB / ~60–100 MB** | **~15–30 MB**（极低） | ~160–220 MB / ~320–500 MB |
| **单文件体积** | ~15–25 MB | ~10–18 MB | ~8–15 MB | ~10 MB (+ 系统 WebView2 运行时) |
| **界面视觉质感** | ★★★★★（现代极简桌面级，亚像素字体极清晰） | ★★★☆☆（egui 偏工具风；iced 较清爽但复杂控件需自绘） | ★★★★★ | ★★★★☆ |
| **内置终端 & 中文 IME** | 需封装 `alacritty_terminal` GPU Grid + IME 定位（可控，约中等工作量） | 同左，egui 下 Windows IME 需额外打磨 | ★★★★★（Windows Terminal 原生满分支持） | ★★★★☆（直接复用 xterm.js） |
| **开发周期与风险** | 中等；GPUI 0.x API 较新，建议分阶段先跑通骨架再攻克终端 View | 较快（egui API 稳定、Codex 最熟悉） | 最快、风险最低 | 最快，但无法根治 WebView2 内存底噪 |

### 推荐落地路径：**方案 A 的渐进式演进（GPUI + ConPTY + `alacritty_terminal`）**

采用 **两阶段渐进交付** 兼顾速度、颜值与零风险：
- **阶段 1（立即可用的轻量 v2）**：用 `Rust + GPUI` 实现完整的**侧边栏多级分组项目管理 + 搜索/筛选 + 配置弹窗 + `Ctrl+P` 面板 + 一键导入旧库 + 外部终端（Windows Terminal / PowerShell）拉起**。此阶段即可获得一个 ~25MB 内存的日常可用工具。
- **阶段 2（内置 GPU 终端工作区）**：在同一 GPUI 窗口右侧接入 **`alacritty_terminal` + 原生 ConPTY** 的多 Tab & 水平/垂直分屏终端，彻底替代多窗口 PowerShell，同时保留右键「在外部终端打开」作为兜底。

> 备选：如果更看重编译速度与极高稳定性（不追 GPUI 的 Zed 质感），可将方案 A 中的 `GPUI` 无缝替换为 `egui (eframe + wgpu)`，底层 `core` / `pty` / `terminal` 三个 crate **100% 复用不变**！

---

## 4. 目标工程目录与 Crate 分层设计

```text
E:\Dev\tools\cli-managerv2\
├── Cargo.toml                      # Rust Workspace 根配置
├── docs/
│   └── ARCHITECTURE_PLAN.md        # 本架构与拆解文档（主控与 Codex 共享规范）
├── reference/
│   └── CLI-Manager/                # 上游参考源码（只读，不加入 workspace）
└── crates/
    ├── cm-core/                    # 纯领域与存储层（零 GUI 依赖）
    │   ├── model.rs                # Group, Project, CliPreset, AppSettings, TreeNode
    │   ├── db.rs                   # rusqlite (bundled) schema & CRUD / 排序 / 事务
    │   ├── import_v1.rs            # 从原版 ~/.cli-manager/cli-manager.db 一键导入
    │   ├── presets.rs              # AI CLI 工具预设与图标/命令定义
    │   └── git_head.rs             # 极简读取 .git/HEAD（无 libgit2）
    ├── cm-pty/                     # 终端进程与 Shell 层（借鉴上游纯 Rust 实现）
    │   ├── conpty.rs               # Windows ConPTY 封装（参考上游 windows.rs）
    │   ├── shell.rs                # Pwsh / PowerShell / CMD / Git Bash / WSL 探测与命令组装
    │   └── external.rs             # 外部终端（wt.exe / pwsh / cmd）拉起器
    ├── cm-terminal/                # 终端状态机层（仅依赖 alacritty_terminal + cm-pty）
    │   ├── session.rs              # 单个终端会话（读写线程、resize、滚动、选区、退出态）
    │   └── manager.rs              # 多 Tab 与分屏树（SplitNode: Leaf / Horizontal / Vertical）管理
    └── cm-app/                     # GPU GUI 应用入口（GPUI 或 egui，仅依赖上述 3 个 crate）
        ├── main.rs                 # 应用启动、窗口管理、主题与全局快捷键
        ├── state.rs                # 全局 UI 状态与事件驱动
        ├── sidebar/                # 侧边栏：搜索、筛选、多级树、拖拽排序、右键菜单
        ├── modals/                 # 新建/编辑项目弹窗、分组弹窗、极简设置页、Ctrl+P 命令面板
        └── workspace/              # 右侧多 Tab 栏、分屏容器、GPU 终端网格渲染器 + IME 输入处理
```

---

## 5. 核心数据模型（精简版 SQLite Schema）

仅保留 **2 张核心表**（相比原版 20+ 次迁移、十余张业务表大幅减负）：

```sql
CREATE TABLE IF NOT EXISTS groups (
    id          TEXT PRIMARY KEY,
    name        TEXT NOT NULL,
    parent_id   TEXT REFERENCES groups(id) ON DELETE CASCADE,
    sort_order  INTEGER NOT NULL DEFAULT 0,
    icon        TEXT NOT NULL DEFAULT '',
    color       TEXT NOT NULL DEFAULT '',
    bound_path  TEXT NOT NULL DEFAULT '',
    collapsed   INTEGER NOT NULL DEFAULT 0,
    created_at  TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS projects (
    id          TEXT PRIMARY KEY,
    name        TEXT NOT NULL,
    path        TEXT NOT NULL DEFAULT '',
    path_mode   TEXT NOT NULL DEFAULT 'custom', -- 'custom' | 'inherit'
    group_id    TEXT REFERENCES groups(id) ON DELETE SET NULL,
    sort_order  INTEGER NOT NULL DEFAULT 0,
    cli_tool    TEXT NOT NULL DEFAULT '',       -- 'claude' | 'codex' | 'gemini' | 'agy' | 'opencode' | '' (shell) ...
    cli_args    TEXT NOT NULL DEFAULT '',
    startup_cmd TEXT NOT NULL DEFAULT '',
    shell       TEXT NOT NULL DEFAULT '',       -- '' = global default | 'pwsh' | 'powershell' | 'cmd' | 'wsl' | 'git-bash'
    env_vars    TEXT NOT NULL DEFAULT '{}',     -- JSON object string
    icon        TEXT NOT NULL DEFAULT '',
    color       TEXT NOT NULL DEFAULT '',
    pinned      INTEGER NOT NULL DEFAULT 0,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);
```

---

## 6. 多智能体分工协作流程（Antigravity 主控 + Codex 执行）

当前运行环境已确认两个终端协同就绪：
- **主控大脑 — Antigravity (`t18`)**：
  1. 维护架构契约（`docs/ARCHITECTURE_PLAN.md`）与每个 Milestone 的接口定义、验收标准；
  2. 通过 `hc send t19 "<精准任务单>"` 将边界清晰的编码任务派发给右侧面板的 Codex；
  3. Codex 完成后，主控执行独立复核：阅读 diff、运行 `cargo check` / `cargo test` / `cargo clippy`、排查架构越界或内存泄漏隐患、实测内存与功能，不通过则发回修改，通过后再汇总向用户汇报。
- **核心开发 — Codex (`t19`)**：
  1. 严格按主控下发的 Milestone 范围编写代码与单元测试（不擅自引入裁剪列表中的冗余功能或重依赖）；
  2. 完成后通过 `hc send t18` 汇报改动文件清单、编译测试结果与遗留问题。

### 分阶段里程碑（Milestones）

| 阶段 | 交付内容 | Codex 任务边界 | 主控验收标准 |
|---|---|---|---|
| **M0：技术探针与脚手架** | 建立 Cargo Workspace，验证选定 GPU UI 框架（GPUI / egui）在当前 Windows 环境 0 警告编译并弹出空白窗口 | 初始化 `Cargo.toml` 与 4 个 crate 骨架 | `cargo check` / `cargo run` 正常拉起原生 GPU 窗口，记录基线内存 |
| **M1：核心数据层 (`cm-core`)** | `Group` / `Project` 模型、SQLite CRUD、树构建与排序、路径健康检测、`.git/HEAD` 读取、原版 `cli-manager.db` 导入器 | 实现 `crates/cm-core` + 完整单元测试 | `cargo test -p cm-core` 全绿；支持模拟旧库迁移测试 |
| **M2：终端与 Shell 引擎 (`cm-pty` + `cm-terminal`)** | 移植 Windows ConPTY、Shell 自动探测、外部终端启动器、`alacritty_terminal` 会话封装与分屏树模型 | 实现 `crates/cm-pty` 与 `crates/cm-terminal` + 集成测试 | 能启动 `pwsh` / `cmd` 执行命令并正确回读 ANSI 网格与退出码 |
| **M3：项目管理 UI（侧边栏 + 弹窗 + 命令面板）** | 左侧多级分组树、搜索/筛选、新建/编辑/克隆项目与分组弹窗、右键菜单、拖拽排序、`Ctrl+P` 快捷面板、极简设置 | 实现 `crates/cm-app` 侧边栏与弹窗 + 接入外部终端拉起 | 完整项目管理闭环可用，UI 流畅无卡顿，支持导入旧数据 |
| **M4：内置 GPU 终端工作区** | 右侧多 Tab 栏、左右/上下分屏拖拽、GPU 终端网格渲染、复制/粘贴、滚动条、字体回退（含中文）与 Windows IME 输入 | 实现 `crates/cm-app/src/workspace` | 在内置终端中流畅运行 `pwsh`、`claude`、`codex`，中文输入与 TUI 渲染正常 |
| **M5：性能打磨与发布验收** | Release 构建体积优化（LTO/strip）、内存实测对比（空载 & 5 终端）、快捷键完善、打包单 exe | 性能调优与最终修复 | 空载内存 < 60 MB，无明显内存增长，功能核对清单全项通过 |
