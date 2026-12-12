# Milestone M6 Report — Studio UI Redesign, TermDeck Rebrand & Native Windows Icon

**Date**: 2026-12-11  
**Architect / Reviewer**: Antigravity (`t18`)  
**Implementation**: Codex (`t19`, M6 UI architecture) + Antigravity (`t18`, TermDeck rebrand, pure-Rust `.res` Windows icon embedder, micro-polish & Release verification)  
**Status**: **ACCEPTED**

---

## 1. Summary of Visual & Brand Upgrades

1. **Product Rebrand & Native Multi-Resolution Icon (`TermDeck`)**
   - Renamed binary from `cli-manager-v2.exe` to **`termdeck.exe`** (`crates/cm-app/Cargo.toml`), window title to **`TermDeck`**, default data directory to `~/.termdeck` (`termdeck.db` with seamless fallback to existing `cli-manager-v2.db` and `CLI_MANAGER_V2_DATA_DIR`), and backup filename to `termdeck-backup.json`.
   - Designed the **翡翠双区工作台徽标** (`assets/termdeck.svg`, `assets/termdeck.ico` with 16/24/32/48/64/128/256px layers, previewed in `docs/screenshots/termdeck-icon-preview.png`).
   - Added zero-dependency pure-Rust `crates/cm-app/build.rs` generating a 32-bit Windows `.res` file embedding `RT_ICON` + `RT_GROUP_ICON` at **Resource ID `1`** — matching GPUI `0.2.2`'s `LoadImageW(module, PCWSTR(1), IMAGE_ICON, ...)` so Windows Explorer, Taskbar, Alt+Tab, and window class icon all display the native TermDeck icon automatically.
   - Built matching GPUI `termdeck_emblem` component rendered at 22px in the titlebar and 56px in the empty workspace card.

2. **Seamless Custom Integrated Titlebar (`crates/cm-app/src/ui/titlebar.rs`)**
   - Enabled `TitlebarOptions { appears_transparent: true, .. }`, eliminating the jarring white OS titlebar on dark themes.
   - 36px integrated bar with TermDeck dual-zone emblem, sidebar toggle, centered `Ctrl+P` quick search pill, Settings trigger, and native Windows 11 `WindowControlArea::Min / Max / Close` controls.
   - Moved workspace `track_focus(&self.focus)` below the titlebar so GPUI never intercepts native non-client mouse messages (`HTMINBUTTON=8`, `HTMAXBUTTON=9`, `HTCLOSE=20` all verified live).

3. **Embedded Vector SVG Icon System (`crates/cm-app/src/ui/icons.rs`)**
   - Implemented `EmbeddedAssets` (`gpui::AssetSource`) with 49 font-free vector SVGs (33 UI icons, 4 thin Win11 window controls, 12 distinct AI CLI brand silhouettes) with zero `<text>` tags and explicit `.text_color(...)` tinting.
   - Eliminated all raw Unicode placeholder glyphs (`▱`, `v`, `>`, `‹`, `◧`, `⬒`, `↗`, `□`, `▣`, `⚙`, `⌘P`, `⑂`, `◆`, `☑`, `☐`, `☰`) from UI chrome.
   - Refined `SplitHorizontal` & `SplitVertical` into crisp duotone split-panel icons for instant readability at 14px.

4. **6 Curated Palettes & Live Preview (`cm-core/src/settings.rs`, `cm-app/src/ui/theme.rs`, `settings_modal.rs`)**
   - Backward-compatible `palette` field supporting 4 dark + 2 light themes derived from upstream `CLI-Manager/src/styles/themes.css`: `terminal-emerald` (default), `night-indigo`, `catppuccin-mocha`, `warm-obsidian`, `emerald-mist`, `warm-paper`.
   - Interactive 3×2 visual preview swatch grid in single-page Settings: clicking any card previews live across the entire window and all terminal tabs, `Esc`/Cancel reverts cleanly without touching disk, Save persists atomically to `settings.toml`.

5. **Floating Rounded Pane Stage, Compact Tree & Raycast Command Palette**
   - Outer deep stage (`t.stage`) with `8px` padding, `10px` rounded floating terminal pane cards (`t.pane`), subtle `t.accent.opacity(0.55)` focus outline (replacing the harsh top stripe), `8px` split gaps with hover-glow drag pills, and 38px pane headers with pill tabs (`rounded(7px)`).
   - Compact `CLI-Manager`-inspired sidebar: single-row `Projects` header, icon-prefixed borderless search pill, segmented filter control, 34px single-line project rows with 2.5px left accent selection bar, vertical indent guide lines, brand SVG tiles, green Git branch pills, and hidden-until-drag root drop target.
   - Frameless top-anchored Raycast-style `Ctrl+P` command palette with `项目` / `快捷操作` sections, left accent indicator, and styled `<kbd>` badges.
   - Refined modals, context menus with leading SVG icons and section dividers, sleek `toggle_switch` controls, and circular color swatches.

---

## 2. Independent Verification Results

| Check | Result |
| --- | --- |
| `cargo test --workspace` | **123 / 123 passed** (`cm-app` 27, `cm-core` 75, `cm-pty` 10, `cm-terminal` 10, doctest 1) |
| Workspace compiler warnings | **0** across all 4 crates (only M0-approved upstream `proc-macro-error2 2.0.1` future-incompat note) |
| `Cargo.toml` / `Cargo.lock` dependency audit | **0 new Cargo dependencies added** |
| `reference/CLI-Manager` `git status --short` | Clean (empty — strictly read-only) |
| `cargo build --release -p cm-app` | `target/release/termdeck.exe` — **10,872,832 bytes (10.37 MiB)**, SHA-256 `96967b19d10470c31dd16252de9f77aa4ca15d9c827ecee99daf55c9729141e3` |
| PE Subsystem & Architecture | PE32+ (`0x20b`), AMD64 (`0x8664`), `IMAGE_SUBSYSTEM_WINDOWS_GUI` (`2`) |
| Embedded Native Windows Icon (Resource ID `1`) | Verified via `LoadLibraryExW(LOAD_LIBRARY_AS_DATAFILE)` + `LoadImageW(1, IMAGE_ICON)` at 32×32 and 256×256 (`true`) |
| Native Titlebar Hit-Tests | `HTMINBUTTON = 8`, `HTMAXBUTTON = 9`, `HTCLOSE = 20` |
| Release Memory — Idle | **65.42 MiB** Working Set (Peak 65.42 MiB) |
| Release Memory — 3 Split ConPTY Panes | **74.89 MiB** Working Set (+9.47 MiB for 3 live PowerShell/ConPTY panes) |
| Release Memory — 5s Post-Close & Exit | **73.23 MiB** WS / **90.85 MiB** Private, **0** child PIDs, exit code **`0`**, **0** orphans |

---

## 3. Verified Showcase Screenshots (`docs/screenshots/`)

- `docs/screenshots/termdeck-icon-preview.png` — Multi-resolution TermDeck icon preview (256..16px on dark & light backgrounds)
- `docs/screenshots/01-main-workspace.png` — Default `终端翡翠` (`terminal-emerald`) workspace
- `docs/screenshots/02-three-pane-split.png` — 3-pane floating split terminals with ANSI colors & Chinese ConPTY output
- `docs/screenshots/03-command-palette.png` — Raycast-style `Ctrl+P` Command Palette
- `docs/screenshots/04-settings-palettes.png` — Single-page Settings with 6 interactive visual palette swatches
- `docs/screenshots/05-light-theme-preview.png` — Live light theme preview (`翡翠薄雾 / emerald-mist`)
- `docs/screenshots/06-project-modal.png` — New Project modal with 2-column form, toggle switch & command preview
