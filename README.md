# RustCleaner

A native desktop system-cleanup utility written in Rust. This is an early CCleaner-style MVP focused on transparent scans and recoverable cleanup, rather than registry tweaks or opaque one-click optimization.

> **Status:** prototype / v0.1.0. The source has not been compiled or run in this environment because the Rust toolchain is not installed here. Build and test it on your target machine before using it on important data.

## Features in this version

- **Junk Cleaner** — scans the current user's temporary directory, Windows temporary directory, Edge and Chrome default-profile cache folders, Firefox profile caches (when present), and Windows thumbnail-cache files matching `thumbcache_*.db`.
- **Large Files** — recursively finds files over a configurable threshold in a folder you choose; results are sorted by size.
- **Duplicate Finder** — narrows candidates by file size and then compares BLAKE3 content hashes. The first path in each group is protected as the reference copy. Duplicate files are not selected until you choose **Select duplicate candidates**.
- **Startup Apps** — reads the current-user and machine `Run` registry keys on Windows. The list is read-only; the application does not modify the registry.
- **Disk Overview** — displays free and used space for the first available disk (preferring `C:` on Windows).
- Background scans and background Recycle Bin operations keep the UI responsive.

## Safety model

1. No file is moved until the user selects it and confirms the action.
2. Cleanup uses the operating-system Trash / Recycle Bin API; there is no permanent-delete button.
3. The junk scan skips files modified in the last 24 hours.
4. Cleanup is restricted to fixed temporary/cache locations. It does not recursively clean arbitrary folders.
5. Large-file and duplicate scans operate only within a folder explicitly chosen by the user.
6. Directory scans do not follow symbolic links and stop after 100,000 files per operation.
7. Scanning and hashing are local. The project includes no telemetry or network client.

**Important:** close browsers and applications before cleaning their caches. A file may be in use, protected, or otherwise unavailable; failures are reported. Review all paths before confirming. The first duplicate copy is selected as a reference based on lexicographic path order, not file age or user preference.

## Not included yet

This MVP intentionally does not implement registry cleaning, application uninstall, service management, driver updates, Windows Update cleanup, startup-entry editing, browser cookies/history deletion, memory/RAM optimization, scheduled scans, automatic cleanup, or a system restore-point workflow.

## Requirements

- Rust 1.95 or newer (the `sysinfo` version used by this project requires Rust 1.95).
- Windows 10/11 recommended. The app can compile on other desktop platforms, but the startup registry inventory is Windows-only.
- On Windows, use the MSVC Rust toolchain and Visual Studio Build Tools with the C++ workload installed if native dependencies require it.

## Run from source

```powershell
# Install Rust from https://rustup.rs/ if it is not already installed.
# Open PowerShell in this directory:
cargo run
```

## Build a release executable

```powershell
cargo build --release
```

The executable will be written to:

```text
target\release\rustcleaner.exe
```

For a reproducible build, commit the generated `Cargo.lock` after the first successful `cargo build`.

## Project layout

```text
rustcleaner/
├── Cargo.toml
├── README.md
├── LICENSE
└── src/
    ├── main.rs          # Native application entry point
    ├── app.rs           # egui UI, background jobs, user confirmation
    ├── cleaner.rs       # Allowlisted temporary/cache scan targets
    ├── large_files.rs   # Large-file discovery
    ├── duplicates.rs    # Size filtering and BLAKE3 duplicate detection
    ├── startup.rs       # Read-only Windows Run-key inventory
    └── format.rs        # Byte formatting and path display helpers
```

## Dependency notes

- [eframe / egui](https://crates.io/crates/eframe) provides the native GUI.
- [walkdir](https://crates.io/crates/walkdir) performs bounded directory traversal.
- [blake3](https://crates.io/crates/blake3) hashes duplicate candidates.
- [sysinfo](https://crates.io/crates/sysinfo) reads mounted-disk information.
- [winreg](https://crates.io/crates/winreg) reads Windows startup registry entries.
- [trash](https://crates.io/crates/trash) moves selected paths to the system Trash / Recycle Bin. The upstream crate is marked unmaintained; assess replacing it with a maintained platform-specific implementation before shipping this as a production utility.

## Development checklist

- [ ] Run `cargo fmt --all`.
- [ ] Run `cargo check` on Windows 10/11.
- [ ] Add unit and integration tests using temporary test directories.
- [ ] Add a signed/verified cleanup-target manifest and exclude junctions/reparse points robustly on Windows.
- [ ] Add application-specific cache discovery for multiple browser profiles.
- [ ] Add a restore-point / undo workflow and a cleanup audit log.
- [ ] Evaluate replacing the unmaintained `trash` crate.
