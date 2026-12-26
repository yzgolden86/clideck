# CliDeck

<p align="left">
  <img src="assets/clideck-256.png" width="72" height="72" alt="CliDeck Icon" />
</p>

**CliDeck** 是一款基于 **Pure Rust + GPUI（DirectX 11 / DirectWrite）+ 原生 Windows ConPTY** 构建的超轻量、高性能多项目与多 AI CLI 终端工作台（借鉴 [CLI-Manager](https://github.com/dark-hxx/CLI-Manager) 的项目管理理念，彻底以原生 Rust 架构重新打造）。

它零依赖 Electron、零 WebView2、零后台常驻守护进程，专注于 AI 编程与科研工作流中最高频的核心体验：**多级树状项目管理、跨项目关联文件夹、一标签一独立工作区分屏、Herdr 多智能体编排、可调宽「文件｜时间轴」抽屉与原生 Markdown/图片预览、Prompt 片段库、四语即时切换、16 套精选明暗主题 + 12 套 ANSI 终端色板 + 自定义 GPU 壁纸**。

![CliDeck Independent Workspace Split](docs/screenshots/v030-split-workspace.png)

## 实测轻量指标（`v0.4.0` Release `clideck.exe`）

| 指标 | 实测结果 |
| --- | --- |
| Windows 安装包 | Inno Setup 原生安装程序 `CliDeck-Setup-0.4.0-x64.exe`（纯用户态 `PrivilegesRequired=lowest` + `restartreplace` + `RedirectionGuard=no`，支持应用内 `SHA256SUMS.txt` + Windows CNG 流式 SHA-256 完整性校验与无缝覆盖升级） |
| 单文件 Release 体积 | **14.58 MiB**（`15,291,904` 字节，PE32+ AMD64 原生 Windows GUI，无控制台黑框，内嵌原生 `VS_VERSION_INFO` 版本元数据、无锯齿 3D 玻璃主 Logo 三档 LOD、47 枚零光晕超清 3D Fluent 图标 + 11 套多色智能体徽标 DPI 自适应三档 LOD `16/32/64px` 与四语词库） |
| 冷启动实测内存（Working Set） | 干净便携目录冷启动峰值 **~74.1 MiB**（单一原生进程，零 WebView2 / 零 Chromium / 零 V8 内存膨胀；按当前窗口 DPI 仅加载单档图集，100% DPI 全部 47 枚 UI 图标仅占约 64 KiB 显存） |
| 拖动渲染与 TUI 防清屏 | DirectWrite 帧级 `ShapedLine` 排版缓存 + `WM_EXITSIZEMOVE` 即时唤醒 + TUI 原子过渡 `ResizeHold` + 110ms 非同步 `2J/3J` 清屏护盾 + `ResizeSync` 失败回滚，彻底治理 `agy` / Herdr 分屏缩放半宽卡死、双 Logo 错位与闪黑 |
| 关闭终端与退出残留进程 | **0**（Windows Job Object `KILL_ON_JOB_CLOSE` 原子托管；单实例互斥防多开数据竞争；Herdr 编排模式重启原位重连） |
| 自动化测试 | **313 / 313** 工作区测试 + **2** 项 `build.rs` 资源测试全量通过，`-Dwarnings` 零警告（含全 16 套主题 WCAG-AA 对比度与四语覆盖率自动化断言） |

---

## 核心功能

### 1. 树状项目管理、CLI 卡片编排与跨项目「关联文件夹」
- **多级分组与路径继承**：支持无限层级分组、分组默认目录绑定与子项目「继承分组路径」、拖拽排序与移动、置顶与状态筛选（全部 / 运行中 / 置顶）、左下角极简纯图标工具栏（命令面板 `⌘` / 明暗切换 `☀🌙` / Prompt 片段库 / 设置 `⚙`）。
- **12+ 主流 AI CLI 预设 & 官方专属智能体 Logo**：内置 `Claude Code`（像素小人 Clawd）、`Codex CLI`（蓝紫 `>_` 六边形，自动注入 `--no-daemon`）、`Antigravity CLI`、`WorkBuddy Code`（腾讯翡翠绿双耳小助手）、`Hermes`（Nous Research 官方徽标）、`OpenCode`、`Kimi`、`Qwen Code`（蓝紫渐变）、`Pi Coding Agent`（官方彩色像素 `Pi`）、`Copilot`、`Grok`、`DeepSeek` 及自定义命令；全应用项目树/标签栏/状态栏自动联动统一，3 列品牌卡片支持**鼠标拖拽自定义排序并持久化**。
- **跨项目关联文件夹（Linked Folders）**：
  - 无需重复拷贝参考资料，可在新建/编辑项目、项目右键菜单、右侧「文件」抽屉顶部 `🔗` 随时**添加 / 更换 / 移除**多个关联目录。
  - **默认零磁盘入侵（方案 A）**：启动 `Claude Code` / `Codex CLI`（自动补齐 `--sandbox workspace-write`）/ `Antigravity CLI` / `WorkBuddy Code` 时按目标 Shell（PowerShell / cmd / POSIX）安全转义并自动追加 `--add-dir`，同步注入 `CLIDECK_LINKED_DIRS` 环境变量，并在右侧「文件」抽屉后台异步加载浏览、预览与一键 `@` 插入路径。
  - **可选子目录挂载（`.clideck-links`）**：按需开启后通过原生 Win32 `DeviceIoControl` (`FSCTL_SET_REPARSE_POINT`) 免管理员权限且零 `cmd.exe` 调用创建 NTFS 目录联接点，自动写入本地私有 `.git/info/exclude`（含 Git worktree 兼容，绝不污染 `.gitignore`），兼容任意不支持 `--add-dir` 的 CLI 工具；解绑前严格校验联接点边界，绝不删除原目录文件。

### 2. 独立工作区标签、多智能体半重叠 Logo 与自由拖拽分屏
- **一标签一独立工作区 + 精准品牌图标**：每个顶部主标签拥有独立的分屏布局树，切换不同项目时完整占据工作区；单窗格精准显示实际运行的 CLI / Herdr 智能体品牌图标，多智能体协同分屏与底部运行态栏自动聚合展示**半重叠多智能体品牌 Logo 堆叠**，一眼看清正在协同工作的全部智能体。
- **全自由分屏编排与一键还原**：
  - 拖拽标签或已有分屏的迷你顶栏到任意窗格的上 / 下 / 左 / 右热区即可拆分或重排位置；
  - 支持 **`Ctrl+Shift+I` 分屏同步输入**（窗格顶栏显示琥珀色「同步输入」标识，可一键向全部分屏广播命令）；
  - 将分屏顶栏拖回顶部主标签栏，或在窗格 `···` 菜单点击 **「拆出为独立标签」 / 「还原全部分屏为独立标签」** 即可恢复为独立标签；
  - 点击主标签或本地分屏 `×` 弹出**原位轻量二次确认气泡**，防止误关运行中的终端。
- **工作区会话持久化（v2）**：自动记录并可在欢迎页一键恢复上次打开的全部独立标签、分屏比例、焦点窗格及侧边栏折叠状态，也可在设置中开启启动自动恢复。

### 3. 原生 GPU 终端、深度中文 IME 加固与专业操作套件
- **高性能 ConPTY、120 FPS 帧缓存与 TUI 防清屏/防半宽**：基于 `alacritty_terminal` + 原生 Windows ConPTY，采用 **DirectWrite 帧级 `ShapedLine` 排版缓存**、`WM_EXITSIZEMOVE` 即时唤醒、TUI 原子过渡 `ResizeHold` 与 110ms 非同步 `2J/3J` 防黑护盾，窗口拖动与分屏丝滑不闪黑、松手即满宽；网格字号整数像素对齐，内置 `HarmonyOS Sans` / `Noto Sans SC` / `MiSans` 中文回退链与 4,000 行低内存回滚缓冲。
- **深度 Windows 中文 IME 与 ConPTY 排版标点全链路加固**：底层修复 GPUI 0.2.2 `VK_PACKET` KeyUp 二次翻译、`WM_IME_CHAR` 转发与空结果回退，同时在 ConPTY 写入层对 `“”`、`‘’`、`—`、`…`、`°` 等 161 个易被 `conhost.exe` 吞掉的排版标点自动采用 Win32 Input Mode + 括号粘贴安全编码，确保在 `agy`、`Herdr -> agy`、`Codex`、`pwsh`、`PowerShell 5.1`、`cmd`、`Git Bash` 中使用豆包 / 微软拼音 / 微信 / 搜狗输入法或粘贴均可 100% 稳定上屏。
- **原生 Windows 触控滚动（零开销平板远程友好）**：在原生 Win32 窗口子类中监听 `WM_POINTER*`（仅拦截 `PT_TOUCH` 触控手指，零额外依赖、鼠标键盘空载 0% 开销）及 `WM_GESTURE(GID_PAN)` 兜底，支持触控屏和平板远程桌面单指自然滑动滚动终端历史、TUI 界面、项目树、文件预览与弹窗，轻点正常点击，完全不影响实体鼠标框选与拖拽。
- **专业终端交互与操作套件**：支持跨 Shell `Ctrl+Backspace` 删词、`Ctrl+滚轮` 缩放字号、`Shift+PageUp/PageDown/Home/End` 回滚导航、`Ctrl+Shift+A` 全选输出、`Ctrl+Shift+K` 清空回滚、`Shift+左键` 扩展选区、拖选边缘自动滚动、右键 **「查找选中文本」**、一键 **「导出终端输出」**（UTF-8 日志）、一键 **「重置终端状态」**、`Shift+Enter` 多行软换行与 `Ctrl+Click` 打开 URL / 本地文件。
- **终端点击定位输入光标（支持跨行多段瞬时跳转）**：在单行、自动折行或 `Shift+Enter` 多段落输入区内**左键轻点**即可直接定位光标（TUI 多行输入框内采用 24 键分块串行 `ArrowBurst` + 末段精准列校正，带失焦/全屏/裸 Shell 护栏与 TUI 拖出窗口鼠标释放兜底，彻底消除跨段逐行慢爬、冲过头与键位失锁；精准识别中文双宽字符），支持在设置中切换为 `左键点击`（默认）/ `Alt + 左键` / `禁用`。
- **终端历史指令隔离 & 剪贴板图片直贴**：支持按标签页 / 按项目 / 系统全局隔离 PowerShell / Git Bash 的 `↑` 历史命令；`Ctrl+V` / `Alt+V` 原生粘贴剪贴板图片（带解码前分辨率与体积上限保护）并自动记录到会话素材；支持原生 `Ctrl+\` / `Ctrl+^` 控制序列、4,000+ 行淘汰后时间轴锚点校正与可见区优先搜索。

### 4. 可调宽右侧「文件｜时间轴」抽屉 & 原生预览
- **项目文件树与会话素材**：按需懒加载当前项目目录与全部关联文件夹，支持悬停复制路径与一键 `@` 插入终端；实时归档粘贴进会话的截图与图片素材，支持原生 `CF_DIB + PNG` 剪贴板图片复制。
- **纯 Rust 原生 Markdown / 代码 / 图片预览**：无需 WebView2，默认在右侧抽屉边看边聊（独立记忆树宽与预览宽，拖动分隔线自由缩放），支持一键弹出大窗预览、源码/渲染切换、UTF-8 BOM、4+ 反引号/波浪线围栏、链接配对括号、相对路径 `#anchor`/`%20` 规范化及多级嵌套混合列表渲染。
- **AI 智能体运行态、子代理监测 & 实时/近期时间轴**：
  - 自动监听本地临时端口并注入 `CLIDECK_*` / `CLI_MANAGER_NOTIFY_*` Hook 环境变量，结合零配置终端识别，实时展示运行状态、耗时统计与 `⚡ N` 子代理列表（上限 24 条并自动清理过期提醒），后台完成或待审批时自动高亮 Windows 任务栏。
  - 时间轴支持纯内存实时节点追踪（点击跳转回滚行并高亮，4,000 行回滚淘汰后自动偏移校准），并可按需读取 Codex（支持显式 `--resume` 跨 365 日扫描与非 UTC 时区解析）/ Claude Code 会话尾部 3MB「近期历史」提问。

### 5. Herdr Core 多智能体编排 & Prompt 片段库
- **Herdr Core 按需集成、重启原位重连与极简图标分类**：支持项目级开关或右键以 Herdr 编排模式启动，关闭标签仅断开视图、后台持续运行，且重启恢复工作区时自动原位重连所有活跃 Herdr 会话（保留分屏结构、品牌图标与地址徽章，不再退化为 Shell）；侧边栏「Herdr 活跃会话」标题栏内嵌极简无边框图标切换按钮（窄侧栏亦不截断标题），点击悬浮菜单即时切换**按项目分类（默认）/ 按智能体分类**，支持子分组折叠与客户端内一键热更新 `herdr-core`。
- **Prompt 片段库（`Ctrl+Shift+P`）**：支持分类筛选、置顶、关键词搜索、一键填入当前终端或**群发同步填入当前可见的全部分屏**。

### 6. 四语即时切换 & 4 栏导航式设置中心（`Ctrl+,`）
- **多语言零分配切换**：内置 **简体中文 / English / 繁體中文 / 日本語** 静态词库，在设置中心即时生效。
- **4 栏清晰导航**：
  - **外观与壁纸**：界面语言（全量四语静态词库，覆盖 16 套主题、12 套终端配色与全部动态提示）、深浅模式、**16 套 WCAG-AA 对比度校验精选主题**（深色 10 套 + 浅色 6 套，实时预览）、本机清晰字体推荐下拉与自定义 GPU 壁纸异步安全复制预览（取消编辑零误删）。
  - **终端设置**：默认打开方式、Shell/外部终端、右键行为、点击定位输入光标、选中自动复制、历史指令隔离、**12 套独立 ANSI 配色**、字体/字号/行高/光标实时预览。
  - **工作区与智能体**：AI Hook 监听、任务栏提醒、Git 分支显示、自动恢复工作区、侧边栏宽度、防误关策略、Herdr Core 状态与快捷键速查。
  - **备份与关于**：JSON 原子备份与恢复、损坏配置/片段自动 `.corrupt` 备份与无损降级启动、本地数据目录快捷打开、GitHub Releases 客户端内一键检查更新与 `SHA256SUMS.txt` + Windows CNG 流式 SHA-256 校验后台下载安装。

---

## 刻意保持轻量的边界

为坚守原生低内存与纯净交互原则，CliDeck **不包含**：完整代码编辑器/LSP、多供应商代理网关（`cc-switch`）、模型账单统计、MCP/Skills 扩展市场、SSH 远程主机管理、Web/移动端服务、桌面宠物与常驻后台守护进程（Herdr Core 仅按需拉起，右侧抽屉与弹窗关闭后立即释放缓存）。

---

## 构建与自动发布

前置环境：Windows 10/11 + Rust `1.98+`（MSVC 工具链）。

```powershell
# 运行全量测试（313 项，-Dwarnings 零警告）
$env:RUSTFLAGS='-Dwarnings'
cargo test --workspace --locked

# 构建单文件 Release 版本（输出至 target\release\clideck.exe）
Remove-Item Env:RUSTFLAGS -ErrorAction SilentlyContinue
cargo build --release --locked -p cm-app

# 启动 CliDeck（默认数据目录 ~/.clideck，支持 --data-dir 或 CLIDECK_DATA_DIR 便携模式）
.\target\release\clideck.exe
```

### 发布新版本（GitHub Actions 全自动构建与发版）

仓库已配置 [release.yml](.github/workflows/release.yml)。发布新版本只需 3 步：

1. 修改根目录 `Cargo.toml` 中 `[workspace.package]` 的 `version`（例如改为 `"0.4.0"`）。
2. 提交并推送与版本号一致的 `v*` 标签：
   ```powershell
   git add Cargo.toml Cargo.lock
   git commit -m "release: v0.4.0"
   git tag -a v0.4.0 -m "CliDeck v0.4.0"
   git push origin main --tags
   ```
3. GitHub Actions 将自动运行全量测试、编译 `clideck.exe`、使用 Inno Setup 打包 `CliDeck-Setup-0.4.0-x64.exe`、生成 `SHA256SUMS.txt` 并发布到 GitHub Releases；已安装的客户端将自动收到新版本更新提醒。
   - 如后续配置了代码签名证书，只需在仓库 Secrets 中添加 `WINDOWS_SIGN_PFX_BASE64` 与 `WINDOWS_SIGN_PASSWORD`，工作流会自动对主程序和安装包进行 Authenticode 签名。

---

## 界面预览

| 居中磨砂欢迎页 & 一键恢复上次工作台 | 独立工作区标签 & 分屏终端 |
| --- | --- |
| ![Welcome & Session Restore](docs/screenshots/v030-welcome-and-restore.png) | ![Split Workspace](docs/screenshots/v030-split-workspace.png) |

| 右侧可调宽文件抽屉 & 原生 Markdown 预览 | 跨项目关联文件夹管理 |
| --- | --- |
| ![Inline Markdown Preview](docs/screenshots/v030-inline-markdown-preview.png) | ![Linked Folders](docs/screenshots/v030-linked-folders.png) |

| 项目配置（关联文件夹 + 可拖拽 CLI 品牌卡片） | 快捷 Prompt 片段库（支持群发分屏） |
| --- | --- |
| ![Project CLI Cards](docs/screenshots/v030-project-cli-cards.png) | ![Prompt Snippets](docs/screenshots/v030-snippets-library.png) |

| 设置中心 · 多语言、16 套精选主题与壁纸预览 | 设置中心 · 终端交互与点击定位光标 |
| --- | --- |
| ![Settings Appearance & i18n](docs/screenshots/v030-settings-appearance-i18n.png) | ![Settings Terminal](docs/screenshots/v030-settings-terminal.png) |
