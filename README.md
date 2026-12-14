# CliDeck

<p align="left">
  <img src="assets/clideck.svg" width="64" height="64" alt="CliDeck Icon" />
</p>

**CliDeck** 是一款基于 **Pure Rust + GPUI（DirectX 11 / DirectWrite）+ 原生 Windows ConPTY** 构建的超轻量多项目与多 AI CLI 终端工作台（借鉴 [CLI-Manager](https://github.com/dark-hxx/CLI-Manager) 的核心项目管理、终端美学与智能体运行态体验，彻底重构为原生 Rust 架构）。

它剥离了 Electron / WebView2 运行时与臃肿外围功能，专注打磨开发者日常最高频的核心体验：**多级树状项目管理、满屏零卡顿 ConPTY 终端、标签拖拽自由分屏/合并、AI 智能体与子代理实时监测、16 套精选明暗主题 + 12 套 ANSI 终端色板 + 自定义 GPU 壁纸**。

![CliDeck Drag-Split & Subagent Monitor](docs/screenshots/02-drag-split-and-subagents.png)

## 实测轻量指标（Release `clideck.exe`）

| 指标 | 实测结果 |
| --- | --- |
| Windows 安装包体积 | **5.16 MiB**（Inno Setup 7 原生安装程序 `CliDeck-Setup-x64.exe`，免管理员权限，支持覆盖升级） |
| 单文件 Release 体积 | **11.19 MiB**（PE32+ AMD64 Windows GUI，无控制台黑框，内嵌多分辨率原生 `.ico`） |
| 空载常驻内存（Working Set） | **~66 MiB**（单一原生进程，零 WebView2 / 零 Chromium / 零 V8 内存膨胀） |
| 双分屏 AI CLI 实时终端内存 | **~80 MiB**（含 2 个实时 ConPTY 会话与本地 Hook 监听） |
| 初始终端满屏尺寸验证 | 启动首帧即匹配实际窗格尺寸，无需拖动缩放窗口 |
| 关闭终端与退出残留进程 | **0**（Windows Job Object `KILL_ON_JOB_CLOSE` 原子托管，退出码 `0`） |
| 自动化测试 | **132 / 132** 通过，自研 4 个 crate 零 warning |

## 核心功能

- **树状项目与多级分组管理**：支持无限层级分组、分组默认目录绑定与子项目路径继承、同目录绑定多个 AI CLI（`Claude Code` / `Codex CLI` / `Gemini CLI` / `Antigravity` / `OpenCode` / `Kimi` / `Qwen` / `Pi` / `Copilot` / `Grok` / `DeepSeek` / 自定义命令）、拖拽排序移动、置顶与状态筛选，左下角极简纯图标工具栏（`⌘` / `☀🌙` / `⚙`）。
- **满屏零卡顿原生 GPU 终端 + 拖拽自由分屏**：
  - 基于 `alacritty_terminal` + 原生 Windows ConPTY，启动瞬间按实际窗格宽高创建 ConPTY，支持 **10,000 行环形回滚缓冲 + 悬浮回底按钮**、终端内查找（`Ctrl+Shift+F`）、**`Ctrl+Click` 打开 URL 与本地路径**以及**选中文本自动复制**。
  - 支持**直接拖拽已有运行中的标签**到窗格左/右/上/下边缘即刻分屏（带高亮落点预览），拖到另一窗格中心或标签栏即可合并，也支持标签右键拆分与一键合并窗格。
- **AI 智能体运行态、子代理与实时内存时间轴（双层零 Daemon 架构）**：
  - **零配置终端遥测 + 本地 Hook 监听**：自动监听 `127.0.0.1` 临时端口并注入 `CLIDECK_*` 及兼容 `CLI_MANAGER_NOTIFY_*` 环境变量，原生接收 `SubagentStart/Stop`、`PermissionRequest`、`ToolStart`、`Stop` 等事件。
  - **纯内存实时时间轴**：右侧可折叠侧边栏记录当前会话的提问、工具调用、子代理、待确认与完成节点（上限 200 条，不写盘），支持分类筛选与点击跳转回滚行。
  - 标签页、左侧项目树与底部状态栏同步展示状态色点及 `⚡ N` 子代理实时徽章，并在智能体运行中关闭窗口时提供防误触确认。
- **客户端内更新**：启动后后台静默检查 GitHub Releases 新版本，支持在客户端内查看简要更新日志并一键下载安装升级包。
- **实用交互式底部状态栏 + 自动消失悬浮 Toast**：
  - 底部状态栏展示当前终端工作目录（点击直达资源管理器）、Git 分支、智能体与子代理实时计数（点击跳转或展开）、实时终端网格行列数（如 `56×37`）、字号缩放（点击重置）与当前主题徽章（点击直达主题设置）。
  - 保存设置等提示改为右下角悬浮胶囊 Toast，2.2 秒自动淡出，不再占据底部空间。
- **5 栏导航式设置中心（`Ctrl+,`）· 零手填体验**：
  - **外观与主题**：16 套精选明暗主题（深色 10 套 + 浅色 6 套，实时预览）与系统字体自动枚举下拉。
  - **终端与配色**：默认打开方式、Shell/外部终端下拉、**12 套独立 ANSI 16 色终端配色方案**、等宽字体、字号步进器、行高下拉、光标样式（方块/竖线/下划线）及实时彩色预览。
  - **背景壁纸**：原生 GPU 自定义本地壁纸（PNG/JPG/WebP/GIF），支持窗格内/整区铺满、Cover/Contain 适配、透明度与文字可读性遮罩步进调节及实时预览。
  - **工作区与智能体**：本地 Hook 监听开关、Git 分支开关、侧边栏宽度预设与快捷键速查。
  - **备份与关于**：JSON 备份/原子恢复、本地数据目录快捷入口与版本信息。

## 刻意裁剪的冗余功能

为确保低内存与纯净交互，CliDeck **不包含**：会话历史存储/回放、多供应商切换（`cc-switch`）、模型价格与 Token 统计、MCP/Skills 扩展市场、SSH 主机管理、Web/移动端远程服务、桌面宠物、代码编辑器、文件树与后台常驻守护进程。

## 构建与自动发布

前置环境：Windows 10/11 + Rust `1.98+`（MSVC 工具链）。

```powershell
# 运行全量测试（132 项）
cargo test --workspace

# 构建单文件 Release 版本（输出至 target\release\clideck.exe）
cargo build --release -p cm-app

# 启动 CliDeck（默认数据目录 ~/.clideck，也支持 --data-dir 或 CLIDECK_DATA_DIR 便携模式）
.\target\release\clideck.exe
```

### 发布新版本（GitHub Actions 全自动构建与发版）

仓库已配置 [release.yml](.github/workflows/release.yml)。发布新版本只需 3 步：

1. 修改根目录 `Cargo.toml` 中 `[workspace.package]` 的 `version`（例如改为 `"0.1.1"`）。
2. 提交并推送与版本号一致的 `v*` 标签：
   ```powershell
   git add Cargo.toml Cargo.lock
   git commit -m "chore: bump version to 0.1.1"
   git tag -a v0.1.1 -m "CliDeck v0.1.1"
   git push origin main --tags
   ```
3. GitHub Actions 将自动运行全量测试、编译 `clideck.exe`、使用 Inno Setup 打包 `CliDeck-Setup-0.1.1-x64.exe`、生成 `SHA256SUMS.txt` 并发布到 GitHub Releases；已安装的客户端将自动收到新版本更新提醒。
   - 如后续配置了代码签名证书，只需在仓库 Secrets 中添加 `WINDOWS_SIGN_PFX_BASE64` 与 `WINDOWS_SIGN_PASSWORD`，工作流会自动对主程序和安装包进行 Authenticode 签名。

## 界面预览

| 主工作区（纯图标底栏 + 极简状态条） | 标签拖拽分屏 + 子代理实时抽屉 |
| --- | --- |
| ![Main Workspace](docs/screenshots/01-main-workspace.png) | ![Subagent Drawer](docs/screenshots/09-subagent-drawer.png) |

| 设置中心 · 16 套精选主题 | 设置中心 · 终端与 12 套 ANSI 配色 |
| --- | --- |
| ![Settings Appearance](docs/screenshots/04-settings-appearance.png) | ![Settings Terminal](docs/screenshots/05-settings-terminal.png) |

| 设置中心 · 自定义 GPU 壁纸 | 实时壁纸叠加 + 自动消失悬浮 Toast |
| --- | --- |
| ![Settings Wallpaper](docs/screenshots/06-settings-wallpaper.png) | ![Live Wallpaper & Toast](docs/screenshots/08-live-wallpaper-and-toast.png) |
