# M3 实施与验收报告

实施日期：2026-12-11（Asia/Shanghai）。执行：Codex (`t19`)；独立复核与签收：主控 Antigravity (`t18`)。

**状态：已由主控 t18 独立复核验收通过。**

## 1. 已交付能力

- **纯 GPUI 轻量基础组件（`crates/cm-app/src/ui/components/`）**：自建 `TextInput`（含多行模式、UTF-16/UTF-8 偏移安全转换、字素簇导航删除、Windows 中文 IME `EntityInputHandler`）、`Button`、`Select`、`Modal`、`ContextMenu`；未引入任何第三方重型 UI 组件库（仅新增 `serde_json`、`unicode-segmentation`）。
- **左侧多级项目与分组管理（`crates/cm-app/src/sidebar/mod.rs`）**：暖炭暗色 / 浅色双主题、可折叠与可拖拽调宽侧栏、即时模糊搜索、`全部 / 运行中 / 置顶` 三态筛选、嵌套分组折叠持久化、分组绑定默认路径继承提示、CLI 预设彩色徽标、极简 `.git/HEAD` 分支胶囊、路径失效告警、拖拽排序与跨组/根级拖放、完整右键菜单。
- **表单、快捷面板与单页设置（`crates/cm-app/src/modals/`）**：新建/编辑/克隆项目（含命令预览与多行环境变量校验）、分组编辑（防环）、`Ctrl+P` 全局快捷面板、极简单页设置（含一键探测/导入原版 `cli-manager.db` 与原子 JSON 备份恢复）。
- **外部终端启动与 M4 接缝（`crates/cm-app/src/workspace/mod.rs`、`state.rs`）**：一键通过 `cm-pty` 启动 Windows Terminal / PowerShell / CMD 与资源管理器，同时暴露 `OpenEmbeddedTerminal` 事件接缝供 M4 无缝接入内置终端。
- **裁剪红线遵守**：界面与代码中零会话历史、零供应商/cc-switch、零 MCP/Skills、零 SSH、零 Web/Tap、零桌宠、零 Token 看板。

## 2. 主控独立验证结果

- `cargo test --workspace`：**104 / 104 全绿**（`cm-app` 15 + `cm-core` 73 + `cm-pty` 9 + `cm-terminal` 7），本项目 4 个 crate 零 warning（仅保留 M0 批准的上游 `proc-macro-error2 2.0.1` 提示）。
- `cargo run -p cm-app -- --data-dir target/m3-demo-data --smoke-test-ms 800`：最新多行编辑器改动后重新编译并启动真实 GPUI 窗口，`M3_SMOKE first_frame_rendered` / `M3_SMOKE completed` 退出码 0。
- 实机窗口截图检查：`target/m3-window.png` 与 `target/m3-settings-shortcut.png` 均已人工审查，暖炭暗色/陶土橙视觉层级、中文字体、分支胶囊、实时搜索与路径告警均达标。
- `reference/CLI-Manager` 保持只读未修改。
