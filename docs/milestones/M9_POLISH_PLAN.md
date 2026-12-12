# Milestone M9 Plan — Upstream Aesthetic Craft, Unified 4-Tab Settings & Lightweight Daily Polish

**Architect & Reviewer**: Antigravity  
**Guiding Principle**: *Learn from `reference/CLI-Manager`'s fine visual restraint and tactile detail; keep CliDeck strictly lightweight (zero new Cargo dependencies, zero daemon, zero session history/providers/MCP/SSH bloat).*

---

## 1. Settings Center Consolidation (4-Tab Navigation Rail)
- **Merge Background Wallpaper into `终端设置` (`SettingsTab::Terminal`)** — remove the standalone `背景壁纸` nav item so Settings stays compact with 4 balanced tabs:
  1. `外观与主题` — Dark/Light mode, 16 curated palettes with live preview, OS UI font dropdown.
  2. `终端设置` — Launch mode & Shell, 12 ANSI color schemes, monospace font, font size/line-height, cursor style, **and an integrated `终端背景壁纸` section** with a unified live terminal + wallpaper preview card.
  3. `工作区与智能体` — AI Agent/Subagent monitor, Git branch display, sidebar width preset, keyboard shortcuts.
  4. `备份与关于` — JSON backup/restore, local data directory, CliDeck About card.

## 2. Upstream Aesthetic Craft Upgrades (`reference/CLI-Manager` Parity)
- **Sidebar Project Tree (`project-tree.css`)**:
  - Replace the heavy bordered selection box with upstream's **2.5px left pill accent bar + soft primary tint (`0.11` alpha)** — zero outer border box.
  - Add **hover-revealed quick external-terminal launch icon** on project rows (`opacity: 0` at rest, smooth reveal on row hover).
  - Add subtle hairline `border_r_1` on sidebar shell and `border_t_1` on the icon-only bottom dock.
  - Refine filter chips into a clean recessed segmented track (`bg(t.input_bg)` + `p(2px)`).
- **Terminal Capsule Tabs (`terminal-empty-tabs.css`)**:
  - **Hide `×` close button on inactive tabs until hover**, keeping multi-tab bars airy and calm.
  - Add a **soft halo ring** around the live agent status dot (`10px` soft glow wrapping `6px` core dot).
  - Calm active tab styling (crisp `t.surface` + subtle `t.border_strong.opacity(0.65)` instead of loud accent outline).
- **Empty Workspace Polish**:
  - Soft ambient border & elevated icon badge with refined typography hierarchy.

## 3. High-Value Lightweight Functional Improvements (Zero New Crates)
- **In-Terminal Quick Search (`Ctrl+F`)**:
  - Lightweight floating search overlay in the top-right of the active terminal pane (`Enter` next, `Shift+Enter` prev, `Esc` close, live `current / total` counter, scrollback-aware jump, and amber/accent cell highlights on canvas).
- **Power-User Tab Jumping (`Ctrl+1` .. `Ctrl+9`)**:
  - Instant tab switching inside the focused pane.
- **Status Bar & Tab Convenience**:
  - Right-click CWD in bottom status bar to copy path to clipboard; left-click opens Explorer.
  - Add `"复制工作目录"` and `"查找输出 (Ctrl+F)"` to the terminal tab context menu.

## 4. Verification & Acceptance Criteria
- `cargo test --workspace` 100% pass, **0 project warnings**, **0 new Cargo dependencies**.
- `reference/CLI-Manager` strictly untouched (`git status --short` empty).
- Release `target/release/clideck.exe` verified on real Windows desktop:
  - 4-tab Settings Center with Wallpaper embedded inside `终端设置`
  - Refined sidebar selection bar & hover-quiet tabs
  - Live `Ctrl+F` terminal search with highlighted matches
  - Memory footprint stays lightweight (~65–80 MiB WS), 0 orphan processes.
