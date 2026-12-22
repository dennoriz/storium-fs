# Storium

**Storium** is a native Windows desktop disk usage analyzer written in **Rust** (`eframe` / `egui`), inspired by WinDirStat and designed around responsiveness, incremental updates, and a calm, modern interface.

![Storium Overview — Light Mode](docs/overview-light.png)

## Features

- **Non-blocking background scanning**: Enumerates files and folders in a dedicated worker thread and streams batched updates to the UI with `Pause`, `Resume`, and `Cancel` (preserving partial results).
- **Multi-disk & custom folder selection**: Scan one or multiple local drives (`C:\`, `D:\`, etc.) or custom folders from a single modal.
- **Interactive Squarified Treemap (`Space map`)**: Proportional pastel gradient tiles built from actual scanned sizes — click to inspect, double-click folders to drill down, hover for size and item counts.
- **Instant Recycle Bin cleanup without full rescan**: Moving a file or folder to the Recycle Bin immediately updates all parent folder sizes, item counts, `Largest items`, `File types`, and the treemap locally.
- **Snapshot & `Log` comparison**: Save atomic local snapshots (`%LOCALAPPDATA%\Storium\snapshots\`) and compare subsequent scans to inspect `Net change`, `Added`, `Removed`, and `Biggest changes` (`added`, `removed`, `grown`, `shrunk`).
- **Light & Dark Mode + WinDirStat-inspired Settings**: Smoothly animated Light/Dark theme switcher, configurable columns, treemap spacing/tile limits, symlink/junction loop protection, and filename exclude patterns (`*.tmp, ~$*`).
- **Borderless macOS-style window controls**: Frameless window with top-left Close/Minimize/Maximize controls, drag-to-move header, and soft drop shadows.

## Screenshots

### Dark Mode
![Storium Overview — Dark Mode](docs/overview-dark.png)

### Snapshot `Log` Comparison
![Storium Log Comparison](docs/log-view.png)

### Settings
![Storium Settings](docs/settings-dark.png)

## Build & Run (Windows)

Requires the Rust toolchain (`rustc` / `cargo`).

```powershell
# Run unit tests
cargo test

# Build and run debug
cargo build
.\target\debug\storium.exe

# Build and run optimized release
cargo build --release
.\target\release\storium.exe
```

## Architecture

- `src/main.rs` — Native `eframe` window setup and CLI options
- `src/app.rs` — UI state, `Overview` & `Log` views, modals, theme & animations
- `src/scanner.rs` — Batched background directory walker with pause/cancel, symlink skip, and glob filtering
- `src/treemap.rs` — Squarified treemap layout and rounded gradient mesh renderer
- `src/snapshot.rs` — Atomic snapshot persistence and diff computation for `Log`
- `src/icons.rs` — Custom vector icon renderer
- `src/model.rs` — Core data structures, settings, and formatting helpers
