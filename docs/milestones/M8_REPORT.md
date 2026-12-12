# Milestone M8 Report — Full-Width ConPTY Fix, Drag-to-Split Tabs, Custom GPU Wallpaper & AI Agent/Subagent Monitor

**Date**: 2026-12-11  
**Author & Reviewer**: Antigravity  
**Status**: **ACCEPTED**

---

## 1. Root-Cause Fixes & Feature Upgrades

1. **Fixed Claude Code / Codex Startup Stall & `80×24` Trapped Viewport (`conpty.rs`, `session.rs`, `terminal_view.rs`, `workspace/mod.rs`)**
   - **Root Cause A**: `TerminalView::new` spawned ConPTY asynchronously at `80×24`; Frame 1 painted while `self.session` was `None` and overwrote `self.metrics` with the real pane size, so when `self.session` arrived on Frame 2, `metrics != self.metrics` was `false` permanently — `session.resize()` was never called until the user manually resized the window.
   - **Root Cause B**: `CreatePseudoConsole` passed undocumented flag `0x2` instead of documented Win32 flag `0`, causing startup negotiation stalls with TUI apps before an explicit resize arrived.
   - **Fix**: Computed real initial `(cols, rows)` from live `pane_bounds`/viewport before spawning ConPTY; introduced separate `synced_size: Option<(u16, u16)>` tracking so every spawn completion, split, maximize, and tab switch guarantees ConPTY sync; switched `CreatePseudoConsole` to documented flag `0`, added `TERM_PROGRAM=CliDeck`, flushed PTY write replies, and wired real active theme foreground/background RGB into `OSC 10/11` responses.
   - **Verified Live**: Freshly launched terminal in a `1260×780` window immediately reported **`118 × 37`** (`[Console]::WindowWidth` / `WindowHeight`) with zero window dragging.

2. **Drag-a-Tab-to-Split, Reorder & Merge (`cm-terminal/src/manager.rs`, `cm-app/src/workspace/mod.rs`)**
   - Added `DropEdge`, `split_existing_tab_to_edge`, `reorder_tab_in_pane`, and `unsplit_pane_merge` with full unit test coverage.
   - Implemented GPUI `.on_drag(TabDrag)` capsule pills, glowing edge/center drop-zone overlays (`向左分屏 / 向右分屏 / 向上分屏 / 向下分屏 / 合并到此窗格`), same-bar tab reordering, pane merge toolbar button, and Tab Right-Click context menu.
   - **Verified Live**: Real mouse drag of Tab 2 (`Codex CLI`) onto the right half of Pane 1 split existing running `Claude Code` (left) and `Codex CLI` (right) side-by-side without spawning extra shells.

3. **Native AI Agent & Subagent Runtime Monitor (`crates/cm-app/src/workspace/agent_monitor.rs`)**
   - **Layer 1 (Zero-Config Telemetry)**: Inspects OSC title spinners, BEL notifications, output bursts, permission prompts, and Claude/Codex subagent lines (`← 2 local agents`, `Task(...)`) with zero config modification.
   - **Layer 2 (Zero-Dep Local Hook Server)**: Pure-stdlib `TcpListener` on `127.0.0.1:<ephemeral>` with per-launch Bearer token auth, injecting `CLIDECK_*` and compatible `CLI_MANAGER_NOTIFY_*` env vars to receive `SubagentStart/Stop`, `ToolStart/Stop`, `PermissionRequest`, `Stop`, and `StopFailure`.
   - Deduplicates screen-detected entries cleanly upon hook takeover; displays color-coded status dots (`运行中 / 待确认 / 已完成 / 异常`) and `⚡ N` subagent pills across tabs, left sidebar project rows, smart bottom status bar, and an interactive **Subagent Activity Drawer**.

4. **16 Curated UI Palettes, 12 ANSI Terminal Schemes & Custom GPU Wallpaper (`settings.rs`, `theme.rs`, `settings_modal.rs`, `terminal_view.rs`)**
   - Expanded UI palettes from 10 to **16** (10 dark + 6 light) and added **12 independent 16-color ANSI terminal schemes** (`Tokyo Night`, `Emerald Obsidian`, `Catppuccin Mocha`, `Dracula`, `Nord`, `One Dark Pro`, `Gruvbox Dark`, `Rosé Pine`, `GitHub Dark`, `Monokai Pro`, `GitHub Light`, `Solarized Light`), replacing harsh raw VGA colors.
   - Added **Cursor Style (`Block / Beam / Underline`)** and **Line Height (`1.10× / 1.22× / 1.38× / 1.55×`)** controls.
   - Added **Custom GPU Wallpaper** tab (`背景壁纸`): native local image picker (`PNG/JPG/WebP/GIF`), managed storage in `~/.clideck/backgrounds/` with automatic stale file cleanup, pane-only vs full-workspace toggle, `Cover/Contain` fit, opacity & readability scrim steppers, and live preview.

5. **UX Micro-Polish (`ui/mod.rs`, `sidebar/mod.rs`, `workspace/mod.rs`, `terminal_view.rs`)**
   - Replaced sticky `"设置已保存"` banner with an auto-dismissing floating Toast pill (`2.2s` success / `4.5s` error, click to dismiss).
   - Replaced redundant bottom shortcut hint with a **practical interactive status bar** (clickable CWD -> Explorer, live Git branch, live Agent/Subagent chips, live `cols×rows`, clickable zoom reset, wallpaper indicator, clickable theme badge).
   - Simplified bottom-left sidebar footer to an **icon-only dock** (`⌘` Command Palette + `☀/🌙` Theme Toggle + `⚙` Settings).
   - Fixed right-click inside terminal accidentally pasting clipboard text while opening the context menu.

---

## 2. Independent Verification Results

| Check | Result |
| --- | --- |
| `cargo test --workspace` | **129 / 129 passed** (`cm-app` 32, `cm-core` 75, `cm-pty` 10, `cm-terminal` 11, doctest 1), **0 project warnings** |
| New Cargo dependencies | **0** (strictly within M0 lockfile) |
| `reference/CLI-Manager` `git status --short` | Clean (empty — strictly read-only) |
| Release binary | `target/release/clideck.exe` — **11,538,432 bytes (11.00 MiB)**, SHA-256 `cfd8e93420b285c45930dd007909ba8696ebe02d00fde9a32cb128d746144648` |
| PE Subsystem & Icon ID `1` | PE32+ AMD64 GUI (`2`), embedded multi-res icon Resource ID `1` verified (`true`) |
| Initial ConPTY Size Probe (no resize) | **`118 × 37`** immediately on first launch |
| Local Hook Delivery (`SubagentStart` ×2) | Verified `HTTP 200 OK` + deduplicated `⚡ 2` badge + Subagent Drawer |
| Release Memory — Idle | **65.96 MiB** Working Set (Peak 65.96 MiB) |
| Release Memory — 2 Drag-Split Panes | **79.45 MiB** Working Set |
| Clean Close & Exit | **0** child PIDs after close, exit code **`0`**, **0** orphan processes |
