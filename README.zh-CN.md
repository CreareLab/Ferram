<div align="center">

<img src="assets/logo.svg" width="76" height="76" alt="Ferram logo" />

# Ferram

基于 Rust 构建的 Windows x64 与 ARM64 超轻量内存优化工具

[English](README.md) · [Tiếng Việt](README.vi.md) · **简体中文** · [Русский](README.ru.md)

</div>

Ferram 是一款使用 Rust 编写的 Windows 原生内存优化工具，同时支持 x64 与 ARM64 设备。它直接基于 Win32 与 DirectWrite 渲染界面，不依赖 Electron、WebView2 或重型 GPU 运行库，编译后的单文件体积约 750 KB，隐藏到系统托盘后常驻内存仅约 0.23 MB。

## 主要特性

* **极致轻量**：独立可执行文件不足 1 MB，打开主窗口时占用约 4.6 MB 内存，最小化至系统托盘后降至约 0.23 MB，空闲时 CPU 占用为 0%。
* **支持 Windows x64 与 ARM64**：采用与架构无关的 64 位 Rust 代码与通用清单配置，原生支持传统 x64 电脑与 Windows on ARM64 设备。
* **全面支持 Windows 内存接口**：按排除列表清理进程工作集，释放完整或低优先级备用列表，刷新已修改页面列表，清理系统文件缓存，在 Windows 10 与 11 上合并重复物理内存页，并整理注册表缓存。
* **原生 Windows 11 视觉体验**：提供浅色与深色主题，自动同步 DWM 标题栏与窗口圆角，采用 DirectWrite 清晰字体、专属几何品牌标识、矢量 Hugeicons 图标、单实例防多开唤醒机制以及风格统一的系统托盘悬浮菜单。
* **内置多语言支持**：支持简体中文、英文、越南语和俄语一键切换，覆盖界面文本、托盘菜单与命令行输出。
* **智能自动化与开机自启**：支持在内存超过设定百分比阈值时自动优化（内置防抖与退避保护，避免频繁读写 SSD），或按固定周期定时清理。当安装于 `Program Files` 等受保护目录时可通过管理员任务计划实现免 UAC 弹窗自启，便携模式则自动使用当前用户注册表启动项。
* **图形界面与命令行双模式**：提供面向桌面的 `ferram.exe` 与适合脚本集成的 `ferram-cli.exe`，支持 JSON 输出、进程排行、定向清理及后台监控。

## 从源码编译

在 Windows 上安装带有 MSVC 工具链的 Rust 环境，随后编译 x64 版本：

```powershell
cargo build --release
```

如需编译原生 Windows ARM64 版本：

```powershell
rustup target add aarch64-pc-windows-msvc
cargo build --release --target aarch64-pc-windows-msvc
```

编译完成的可执行文件位于 `target\release\` 或 `target\aarch64-pc-windows-msvc\release\` 目录：

* `ferram.exe` 用于桌面界面与系统托盘
* `ferram-cli.exe` 用于终端命令与自动化脚本

## 使用方式

### 桌面应用

```powershell
.\target\release\ferram.exe
```

启动时直接隐藏到系统托盘：

```powershell
.\target\release\ferram.exe --minimized
```

普通用户权限即可查看内存指标并清理用户进程工作集。点击顶部栏的 **管理员权限** 按钮后，可解锁备用列表、已修改页面列表、系统文件缓存、内存页合并以及免 UAC 弹窗的管理员自启。

### 命令行工具

```powershell
# 查看物理内存、已提交内存、备用列表、已修改页面与缓存状态
.\target\release\ferram-cli.exe status
.\target\release\ferram-cli.exe status --json

# 使用预设模式立即优化：gentle、balanced 或 deep
.\target\release\ferram-cli.exe clean --preset balanced
.\target\release\ferram-cli.exe clean --preset deep

# 按需组合单项内存清理目标（含全局 --kernel-ws）
.\target\release\ferram-cli.exe clean --working-sets --standby-low
.\target\release\ferram-cli.exe clean --working-sets --kernel-ws --standby --cache

# 按程序名称分组查看内存占用最高的应用
.\target\release\ferram-cli.exe top --group --limit 10

# 定向清理指定进程或整个应用组
.\target\release\ferram-cli.exe trim --name chrome.exe
.\target\release\ferram-cli.exe trim --pid 1234

# 在终端中持续监控，内存超过 80% 时自动优化
.\target\release\ferram-cli.exe watch --threshold 80 --cooldown 60

# 指定单次命令的输出语言
.\target\release\ferram-cli.exe --lang zh status
```

## 优化模式

| 模式 | 清理范围 | 适用场景 |
| :--- | :--- | :--- |
| **轻度** | 进程工作集（遵循排除列表）与低优先级备用列表 | 日常多任务流畅使用，极低 CPU 开销且不卡顿 |
| **平衡** | 进程工作集（遵循排除列表）、低优先级备用列表、系统文件缓存与注册表缓存 | 日常流畅回收内存，避免频繁读写磁盘（推荐） |
| **深度** | 包含平衡模式全部项目，并清理完整备用列表、合并重复物理内存页、刷新已修改页面列表与全局内核工作集（忽略排除列表） | 启动大型任务或游戏前最大限度腾出内存 |

## 配置文件

配置与历史记录默认保存在 `%APPDATA%\ferram\config.json` 与 `history.json`。若在 `ferram.exe` 同级目录放入 `config.json`，应用将自动以便携模式运行。
