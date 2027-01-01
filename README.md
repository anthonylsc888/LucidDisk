# LucidDisk

A fast, lightweight, open-source disk space analyzer and cleaner for Windows built with **Rust**, **Tauri v2**, **React**, and **WebGL2**.

LucidDisk combines a **raw NTFS `$MFT` scanner** (~**1.9 s** for **425,000+ files / 544 GB** on NVMe, **0 ms** USN rescan) with a synchronized WinDirStat-style 3-pane interface (**Directory Tree**, **Extensions**, **WebGL2 Treemap**) inside a minimal native desktop app matching the **Lucid** ecosystem.

## Features

- **Ultra-Fast Scanning Engine**
  - Direct **raw NTFS `$MFT` reader** in pure Rust (`FSCTL_GET_NTFS_VOLUME_DATA`, USA fixup, fragmented data runs, zero `stat` syscalls)
  - Automatic fallback to `FSCTL_ENUM_USN_DATA` and parallel work-stealing `FindFirstFileExW` (`rayon`) for exFAT, ReFS, network shares, and individual folders
  - **USN Journal** delta check for instant sub-second re-scans
  - Compact flat memory arena (`Vec<FileNode>`) + string interning
- **Synchronized 3-Pane Explorer**
  - Virtualized **Directory Tree** (`@tanstack/react-virtual`) with **real native Windows shell icons** (`SHGetFileInfoW` + alpha-preserved `BITMAPV4HEADER` cache)
  - **Extensions** breakdown with proportional bars and click-to-filter
  - **WebGL2 Treemap** fed by zero-JSON binary IPC buffers (`Float32Array`), O(1) GPU hover highlight, live morph transitions, and direct DOM tooltip
  - Two-way sync (**Treemap ⇄ Tree**), resizable splitters, right-click Lucid **ContextMenu**, instant search (`Ctrl+F`), quick filters (`Top 100 files`, `> 100 MB`, `> 1 GB`, `> 1 year`, `Empty folders`)
- **Smart Cleanup & Diagnostics**
  - **Duplicates** finder with a 3-stage **BLAKE3** pipeline (size → 8 KB head/tail → full SIMD hash)
  - **Dev Caches** detector (`node_modules`, Rust `target`, `.venv`, `__pycache__`, `.gradle`, `.next`, browser caches, stale downloads)
  - **Ghost Space** reconciliation (allocated vs logical, NTFS compression, sparse files, unattributed/system space)
  - **Dry-Run preview** before every cleanup, Windows **Recycle Bin** by default, critical system path protection, and audit **History** log
  - **Exports**: CSV, JSON, and standalone SVG treemap
- **Polish & Windows Integration**
  - Custom **LucidDisk Setup** installer (one-time UAC option via Scheduled Task + optional *"Analyze with LucidDisk"* Windows Explorer context menu enabled by default)
  - **8 languages**: English (default), Français, Español, Deutsch, Português, Italiano, 日本語, 简体中文
  - **2 semantic themes**: Graphite (dark) & Light
  - Keyboard shortcuts: `Ctrl+F` (search), `Backspace` (parent folder), `Esc` (clear/close) — intentionally **no `Delete` shortcut** to avoid accidental deletions

## Installation

Download **`LucidDisk-Setup.exe`** from the [Releases](https://github.com/anthonylsc888/LucidDisk/releases) page.

## Build from Source

### Prerequisites

- [Node.js](https://nodejs.org/) 20+
- [Rust](https://www.rust-lang.org/tools/install) (stable, MSVC toolchain on Windows)
- Visual Studio Build Tools 2022 (C++ Desktop workload)
- WebView2 Runtime (pre-installed on Windows 10/11)

### Commands

```bash
npm install
.\dev.cmd
```

To build the production Windows binary:

```bash
npm run build
cargo build -p luciddisk-desktop --release --features tauri/custom-protocol
```

## Project Structure

```
crates/
  luciddisk-core/         Compact flat arena, interner, squarified treemap, exports
  luciddisk-index/        Persistent LDK1 binary cache (LZ4 + BLAKE3)
  luciddisk-scanner-win/  Raw NTFS $MFT, USN delta, parallel Win32 fallback, VSS
  luciddisk-cleaner/      3-stage BLAKE3 duplicates, dev caches, safety & Recycle Bin
src/                      React 19 + TypeScript + Tailwind v4 + WebGL2 frontend
src-tauri/                Tauri v2 shell, binary IPC & native Windows shell icons
installer/                Standalone custom LucidDisk Setup installer
```

## License

Released under the [MIT License](LICENSE).
