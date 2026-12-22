# Storium

**Storium** is a native Windows desktop disk usage analyzer & smart cleaner written in **Rust** (`eframe` / `egui`), inspired by WinDirStat and designed around speed, safety, and a calm, modern interface.

![Storium Overview — Light Mode](docs/overview-light.png)

## Download & Install (Windows x64)

Grab the latest release from **[GitHub Releases](https://github.com/dennoriz/storium-fs/releases/latest)**:

- **Windows Installer (`Storium-Setup-0.3.0.exe`)**: Native Rust installer matching Storium's UI — supports custom install folder, Desktop/Start Menu shortcuts, and Windows Settings uninstaller.
- **Portable (`storium.exe`)**: Single-file standalone executable (~5.8 MB), zero dependencies, run from anywhere.

## Features

- **Non-blocking background scanning**: Enumerates files and folders in a dedicated worker thread and streams batched updates to the UI with `Pause`, `Resume`, and `Cancel` (preserving partial results).
- **Multi-disk & custom folder selection**: Scan one or multiple local drives (`C:\`, `D:\`, etc.) or custom folders from a single modal, with drive free-space & health bars (`Healthy`, `Getting full`, `Low space`).
- **Smart Cleanup & Delete Safety Ratings**:
  - Automatic cleanup categories (`Temp & Cache`, `Dev / Build Artifacts`, `Crash Dumps & Logs`, `Archives & Installers`).
  - Color-coded safety pills (`SAFE`, `CAUTION`, `RISKY`, `SYSTEM`, `INSPECT`) on hover and in the details pane, extensible via `%LOCALAPPDATA%\Storium\safety_rules.json`.
- **Sortable Table, Path Breadcrumbs & Multi-Select**:
  - Click `Name`, `Size`, `Items`, or `Modified` column headers to sort ascending/descending.
  - Click any folder segment in the top path bar to jump back instantly.
  - `Shift+Click`, `Ctrl+Click`, and `Ctrl+Shift+Click` multi-selection with `Del` (Recycle Bin) and `Shift+Del` (Permanent Delete).
- **Async Cleanup with Fluid Spinner**: Moving items to the Recycle Bin or permanently deleting runs asynchronously on a background thread with a fluid rotating loading overlay and instant local tree/cache updates without full rescanning.
- **Interactive Squarified Treemap (`Space map`)**: Proportional pastel gradient tiles built from actual scanned sizes — collapsible, hoverable, and clickable.
- **Snapshot & `Log` Comparison**: Save atomic local snapshots (`%LOCALAPPDATA%\Storium\snapshots\`) and compare subsequent scans to inspect `Net change`, `Added`, `Removed`, and `Biggest changes` (`added`, `removed`, `grown`, `shrunk`).
- **Bilingual (`English` & `Indonesia (Gaul)`) + Onboarding Tour**: Built-in welcome language picker and 5-step interactive spotlight tutorial, plus Dark/Light mode and WinDirStat-inspired Settings.

## Screenshots

### Onboarding & Language Picker
![Storium Onboarding](docs/onboarding.png)

### Native Windows Installer
![Storium Setup Installer](docs/installer.png)

### Dark Mode
![Storium Overview — Dark Mode](docs/overview-dark.png)

### Snapshot `Log` Comparison
![Storium Log Comparison](docs/log-view.png)

### Settings
![Storium Settings](docs/settings.png)

## Build & Run (Windows)

Requires the Rust toolchain (`rustc` / `cargo`).

```powershell
# Run unit tests
cargo test

# Build and run release
cargo build --release
.\target\release\storium.exe
```

## Architecture

- `src/main.rs` — Native `eframe` window setup, DWM shadow/rounded corners, embedded taskbar icon, and CLI flags
- `src/app.rs` — UI state, `Overview` & `Log` views, breadcrumbs, sorting, multi-select, async delete, and onboarding tour
- `src/scanner.rs` — Batched background directory walker with pause/cancel, symlink skip, and glob filtering
- `src/safety.rs` — Rule-based delete safety classifier and Smart Cleanup categorization
- `src/treemap.rs` — Squarified treemap layout and rounded gradient mesh renderer
- `src/snapshot.rs` — Atomic snapshot persistence and diff computation for `Log`
- `src/icons.rs` — Custom vector icon renderer
- `src/model.rs` — Core data structures, settings, drive space queries, and formatting helpers
- `installer-ui/` — Standalone native Rust Windows installer & uninstaller (`Storium-Setup`)
