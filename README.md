<div align="center">

<img src="assets/logo.svg" width="76" height="76" alt="Ferram logo" />

# Ferram

Lightweight native Rust RAM optimizer for Windows x64 and ARM64

**English** · [Tiếng Việt](README.vi.md) · [简体中文](README.zh-CN.md) · [Русский](README.ru.md)

</div>

Ferram is a native Windows memory cleaner written in Rust for both x64 and ARM64 devices. It renders directly with Win32 and DirectWrite instead of Electron, WebView2, or heavy GPU runtimes, keeping the binary around 750 KB and background tray usage near 0.23 MB of RAM.

## Features

* **Low resource footprint**: Standalone executable under 1 MB, using roughly 4.6 MB while the window is open and around 0.23 MB when minimized to the system tray with 0% idle CPU.
* **Windows x64 and ARM64 support**: Architecture neutral Rust code with 64 bit NT structures and universal manifest support for both x64 and Windows on ARM64.
* **Deep Windows Memory API support**: Trims process working sets while respecting exclusions, purges full or low priority standby lists, flushes the modified page list, clears the system file cache, combines duplicate physical pages on Windows 10 and 11, and reconciles registry cache.
* **Native Windows 11 interface**: Clean light and dark themes synced with DWM titlebars and rounded corners, crisp DirectWrite typography, a custom geometric logo, vector Hugeicons, single instance window activation, and a matching popup menu in the system tray.
* **Built in localization**: Instant switching between English, Vietnamese, Simplified Chinese, and Russian across the interface, tray menu, and CLI output.
* **Automation and startup**: Automatically optimizes memory when usage passes a set percentage threshold with hysteresis and cooldown backoff, or on a recurring schedule. Supports starting with Windows via an elevated Task Scheduler entry (when installed in a protected folder such as `Program Files`) or the user registry Run key.
* **Desktop GUI and CLI**: Includes `ferram.exe` for desktop and tray use, alongside `ferram-cli.exe` for scripting, JSON output, process inspection, targeted trimming, and headless monitoring.

## Build from source

Install the Rust toolchain with the Windows MSVC target, then build for x64:

```powershell
cargo build --release
```

To build a native Windows ARM64 binary:

```powershell
rustup target add aarch64-pc-windows-msvc
cargo build --release --target aarch64-pc-windows-msvc
```

Compiled executables are placed inside `target\release\` or `target\aarch64-pc-windows-msvc\release\`:

* `ferram.exe` for the desktop interface and system tray
* `ferram-cli.exe` for terminal commands and automation

## Usage

### Desktop app

```powershell
.\target\release\ferram.exe
```

To launch directly into the system tray:

```powershell
.\target\release\ferram.exe --minimized
```

Standard user privileges allow reading memory metrics and trimming user processes. Click **Run as Admin** in the top bar to unlock kernel level cleaning for standby lists, modified pages, file cache, memory combining, and silent elevated startup.

### Command line

```powershell
# Inspect physical RAM, commit charge, standby lists, modified pages, and cache
.\target\release\ferram-cli.exe status
.\target\release\ferram-cli.exe status --json

# Run optimization with a preset: gentle, balanced, or deep
.\target\release\ferram-cli.exe clean --preset balanced
.\target\release\ferram-cli.exe clean --preset deep

# Run custom memory targets explicitly (including global --kernel-ws)
.\target\release\ferram-cli.exe clean --working-sets --standby-low
.\target\release\ferram-cli.exe clean --working-sets --kernel-ws --standby --cache

# List top memory consuming apps grouped by executable name
.\target\release\ferram-cli.exe top --group --limit 10

# Trim a specific process or app group
.\target\release\ferram-cli.exe trim --name chrome.exe
.\target\release\ferram-cli.exe trim --pid 1234

# Monitor RAM in the terminal and clean automatically above 80%
.\target\release\ferram-cli.exe watch --threshold 80 --cooldown 60

# Override output language for a command
.\target\release\ferram-cli.exe --lang en status
```

## Optimization modes

| Mode | What it cleans | Recommended use |
| :--- | :--- | :--- |
| **Gentle** | Process working sets (respecting exclusions) and low-priority standby list | Smooth daily multitasking with minimal CPU and zero app stutter |
| **Balanced** | Process working sets (respecting exclusions), low-priority standby list, system file cache, and registry cache | General everyday memory recovery without disk thrashing (Recommended) |
| **Deep** | Everything in Balanced plus full standby list purge, duplicate physical page combining, flushing the modified page list, and global kernel working sets (ignores process exclusions) | Reclaiming maximum RAM before heavy workloads or games |

## Configuration

Settings and history are saved under `%APPDATA%\ferram\config.json` and `history.json`. Place a `config.json` file next to `ferram.exe` to run in portable mode.
