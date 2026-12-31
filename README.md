<div align="center">
  <img src="docs/images/logo.svg" width="84" height="84" alt="LiteFences">
  <h1>LiteFences</h1>
  <p><strong>把桌面图标放进真正融入 Windows 11 的液态玻璃分区。</strong></p>
  <p>Windows 11 原生桌面分组 · 纯 Rust + Win32 / Direct2D · 零注入常驻托盘</p>
  <p>
    <a href="https://github.com/Ltsunahi/LiteFences/releases/latest"><img alt="version" src="https://img.shields.io/badge/version-1.0.0-4C7DFF?style=flat-square"></a>
    <img alt="platform" src="https://img.shields.io/badge/platform-Windows%2011-0F172A?style=flat-square">
    <img alt="rust" src="https://img.shields.io/badge/Rust%20%2B%20Win32-native-EF6C00?style=flat-square">
    <a href="LICENSE"><img alt="license" src="https://img.shields.io/badge/license-MIT-22C55E?style=flat-square"></a>
  </p>
  <p>
    <a href="#快速开始"><strong>快速开始</strong></a> ·
    <a href="#核心特性">核心特性</a> ·
    <a href="#快捷键">快捷键</a> ·
    <a href="CHANGELOG.md">更新日志</a> ·
    <a href="https://github.com/Ltsunahi/LiteFences/releases/latest">下载</a>
  </p>
</div>

<a href="docs/images/desktop.jpg"><img src="docs/images/desktop.jpg" alt="LiteFences Windows 11 桌面分组效果"></a>
<p align="center"><sub>Windows 11 原生桌面分组与清透液态玻璃效果</sub></p>

## 核心特性

LiteFences 使用纯 Rust + Win32 + Direct2D / DirectWrite / DirectComposition + DWM 打造。每个分组与文件夹入口都是独立常驻桌面底层的原生窗口，不注入 `explorer.exe`，安全轻量且天然抗 `Win+D` 显示桌面。

| | | |
|:--|:--|:--|
| **🧊 液态玻璃与多材质**<br>默认清透 Liquid Glass（`5%–100%` 实时透明度与极细折射边缘），支持 Acrylic、Mica、Mica Alt；支持按分区单独覆盖材质与强调色，自动同步系统明暗与高对比度主题。 | **🛡️ 零注入原生桌面接管**<br>默认自动隐藏系统原生桌面图标并在退出时安全恢复；通过桌面 Owner 绑定机制天然抗 `Win+D`，无需注入资源管理器，无安全软件误报。 | **🖼️ 128px 高清图标与流畅交互**<br>通过 `IShellItemImageFactory` 提取高清原图并缓存，消除老应用细框小图标；支持原生 OLE 拖出到微信 / QQ / 浏览器、拖回桌面拆分卡片、框选多选与回收站删除。 |
| **🔍 快速搜索与常用记录**<br>按 `Ctrl+Alt+F` 唤出 Fluent 快速搜索，支持名称、拼音全拼/首字母、扩展名与分组名检索；自动记录高频与最近使用项，结果以分组色点直观区分。 | **⚙️ 独立 Win11 原生设置中心**<br>单击托盘直达 6 大分类设置页（外观与玻璃、桌面接管、分组与规则、快捷键、布局与备份、语言与关于），拖动透明度实时预览，支持简体中文 / English。 | **🖥️ 多屏拓扑记忆与自动整理**<br>按显示器组合与排列自动记忆布局（`topologies.json`），支持跨屏移动与布局快照；提供按规则自动归组、文件夹入口、悬停展开与一键隐藏。 |

## 快速开始

### 安装版（推荐）

1. 从 [Releases](https://github.com/Ltsunahi/LiteFences/releases/latest) 下载 `LiteFences-1.0.0-x64.msi`（约 1.7 MB，按用户安装，无需管理员权限）。
2. 双击安装，支持从旧版直接覆盖升级，并 100% 兼容 `v0.3.9` 配置。
3. 首次启动时，未归组的桌面图标会自动放进「其它」分组。

### 便携版

直接运行 `litefences.exe`，配置目录与安装版相同。

### 入口与设置

- **设置中心**：单击托盘图标打开，或在托盘 / 分区空白处右键选择「设置…」。左侧切换六个分类页，拖动不透明度滑块可在桌面实时预览 `5%–100%` 效果，按 `Esc` 关闭。
- **Fluent 托盘菜单**：右键托盘图标，按「外观」「行为」「布局与数据」「快捷键」「更新」分类快速操作，支持新建分组、刷新桌面、调整图标大小和透明度、切换语言（自动 / 简体中文 / English）、开机启动、配置导入导出以及检查 GitHub Releases 更新。
- **桌面接管开关**：默认自动隐藏原生桌面图标；如需关闭，在托盘「行为」中取消勾选「接管原生桌面（自动隐藏桌面图标）」。关闭接管或正常退出时，LiteFences 只恢复由它隐藏的图标。

## 日常使用

### 分组、文件夹入口与文件操作

- **添加与归组**：右键普通分组标题栏选「添加文件…」，或直接从资源管理器拖入。两者都只记录引用并按路径去重，按 `Ctrl+Z` 可撤销整批操作。手动归组优先，其余项目按扩展名或名称关键字匹配规则；在托盘选择「立即按规则归组」可重新整理未固定项目，右键标题栏「清理失效引用」可清理离线路径。
- **移到分组与自定义图标**：在普通分组中右键单个或多选图标，选择「移到分组」可移入已有分组或新建分组（不移动源文件，支持撤销）；右键图标选「更换图标…」可指定自定义 `.ico` 文件或恢复默认图标。
- **多选打开与删除**：多选图标后按 `Enter` 或右键「打开所选项」，一次最多打开 10 项。按 `Delete` 或右键「移至回收站」会删除源文件，`Shift+Delete` 永久删除；只想隐藏普通分组中的项目时，选择「从面板移除/隐藏」。
- **原生拖出与拖回桌面**：从普通分组或文件夹入口拖出一个或多个文件，可直接放到微信、QQ、浏览器或资源管理器等支持拖放的应用中（按 `Esc` 取消）。将图标拖到桌面空白处时，普通分组会在落点新建分组（需解锁布局），文件夹入口会将文件复制到个人桌面。
- **文件夹入口**：从托盘选择「添加文件夹入口…」挂载任意目录。双击子目录原地进入，点标题栏左箭头返回上一级，右键标题栏可「回到入口根目录」或「在资源管理器中打开」。

### 外观与桌面体验

- **折叠与悬停展开**：双击标题栏折叠或展开；托盘勾选「悬停展开（Hover-Unroll）」后，指针移入折叠分区即临时展开，移开自动收起。勾选「空闲时隐藏标题栏」后，仅在指针移入、折叠、打开菜单、拖入文件或可返回上级时显示标题栏。
- **一键隐藏（Quick-Hide）**：按 `Ctrl+Alt+Space`、在托盘菜单选择「隐藏分区」，或开启「双击桌面空白隐藏」后双击桌面空白处，均可一键隐藏/恢复全部分区。按 `Win+D` 显示桌面时，已显示的分区会自动回到桌面上方。
- **独立外观与布局保护**：右键分区标题栏可单独设置「置顶显示」「自适应大小」、背景材质、透明度、强调色与排序方式；托盘「外观 → 恢复全局外观」可将全部分区恢复跟随全局。托盘可开关「吸附边缘与分区」「锁定分区布局」，并支持保存最多 10 份「布局快照」。
- **液态玻璃细节**：默认液态玻璃在不透明度 `5%–15%` 时关闭模糊以保留清晰壁纸与玻璃边缘高光，超过 `15%` 时启用轻度着色背景模糊；关闭系统「动画效果」后，折叠和展开会立即完成。

### 快速搜索

- 按默认快捷键 `Ctrl+Alt+F` 唤出快速搜索（可在托盘「快捷键」中重新录制，并支持「全屏应用防误触」）。
- 未输入时展示常用与最近使用项（托盘提供「清空常用记录」）；输入关键词支持按项目名、分组名（含全拼与拼音首字母，如 `开发`、`kaifa`、`kf`）或扩展名筛选。
- 项目自身匹配优先，仅匹配分组的结果按使用频次与最近时间排序，搜索结果用彩色圆点标出自定义分组色。程序实时监听桌面文件变化，自动刷新分组。

### 多显示器与异常恢复

- **跨屏移动**：未锁定布局时，拖动标题栏即可跨屏移动，或右键标题栏选择「移到下一显示器」在多屏间循环切换，窗口会按目标屏幕 DPI 自动缩放并支持 `Ctrl+Z` 撤销。
- **拓扑记忆**：程序按显示器组合与排列将布局保存在 `topologies.json` 中，切换显示器组合时自动恢复。
- **布局重置**：更换显示器后若找不到窗口，先从托盘退出，再运行 `litefences.exe --reset-layout`。程序会先自动保存「重置布局前」快照，再将所有分组和入口重排回当前主显示器。

## 快捷键

### 全局与快速搜索

| 快捷键 | 作用 |
|:--|:--|
| `Ctrl+Alt+Space` | 一键隐藏 / 恢复全部分区（可自定义） |
| `Ctrl+Alt+F` | 唤出快速搜索（可自定义） |
| `↑` / `↓` | 在快速搜索结果中上下选择 |
| `Enter` | 打开选中项（分区内多选最多同时打开 10 项） |
| `Ctrl+Enter` | 在资源管理器中定位所选搜索结果 |
| `Ctrl+Shift+Enter` | 以管理员身份运行所选搜索结果 |
| `Ctrl+C` | 复制所选结果路径（搜索框有选中文字时优先复制文字） |
| `Esc` | 关闭搜索 / 关闭设置窗口 / 取消拖出 |

### 分区内快捷键

| 快捷键 | 作用 |
|:--|:--|
| `Tab` / `Shift+Tab` | 切换到下一个 / 上一个可见分区 |
| `Home` / `End` | 选中首项 / 末项 |
| `PageUp` / `PageDown` | 向上 / 向下翻页选择 |
| `F5` | 普通分组刷新桌面，文件夹入口刷新当前目录 |
| `Shift+F10` | 打开选中项菜单，无选中项时打开分区菜单 |
| `Ctrl+Shift+C` / `Ctrl+Shift+E` | 全部折叠 / 全部展开 |
| `Ctrl+Z` | 撤销最近改动（添加、移动、归组、跨屏移动、清理失效引用等） |
| `Delete` / `Shift+Delete` | 移至回收站 / 永久删除源文件 |

<details>
<summary><strong>技术架构与代码地图</strong></summary>

每个分组和文件夹入口各有一个默认置于桌面底层的原生 Win32 窗口，共享图形设备，使用 Direct2D 绘图、DirectWrite 排版、DirectComposition 合成。隐藏的控制器窗口处理托盘、热键和系统广播，资源管理器重启后自动恢复托盘图标与窗口层级。GPU 设备丢失时自动重建绘图表面，硬件设备创建失败时回退至 WARP 软件渲染。

| 路径 | 说明 |
|:--|:--|
| `src/app/{mod,self_test,tray_actions}.rs` | 控制器与事件循环、自检流程、托盘命令 |
| `src/win32/fence_window/{mod,menu,tooltip}.rs` | 原生分区窗口、右键菜单、图块提示 |
| `tests/model_workflows.rs` | 多屏布局、导航、配置与撤销等跨模块工作流测试 |

</details>

<details>
<summary><strong>数据与配置文件</strong></summary>

所有配置与缓存存放在 `%LOCALAPPDATA%\LiteFencesDesktop\`（可在托盘菜单直接打开配置文件夹）：

| 文件 | 说明 |
|:--|:--|
| `config.json` | 完整配置（沿用并自动兼容 `v0.3.9`），写入时在同目录原子替换 |
| `config.json.bak` | 上一份有效配置的自动备份 |
| `topologies.json` | 按显示器组合与排列记忆的多屏布局 |
| `icons.bin` | 高清图标缓存；文件修改时间或大小变化后自动重提，异常时可在托盘执行「布局与数据 → 重建图标缓存」 |
| `launcher.log` | 运行日志 |

</details>

<details>
<summary><strong>从源码构建与打包</strong></summary>

在 Windows x64 环境需要 Rust MSVC 工具链（版本见 `rust-toolchain.toml`）、Visual Studio C++ 生成工具与 Windows SDK：

```powershell
cargo clippy --all-targets -- -D warnings
cargo test --locked
cargo build --release --locked
.\target\release\litefences.exe --self-test
```

自检会验证配置读写、共享图形设备、显示器工作区与布局，成功时末尾输出 `failures=0`（与 `--reset-layout` 同用时仅在临时目录验证恢复流程）。隔离测试可通过环境变量 `LITEFENCES_DESKTOP_LOG_DIR` 指定配置和日志目录，用 `LITEFENCES_DESKTOP_INSTANCE` 区分实例。

使用 WiX v5 打包 MSI（产物输出至 `dist\LiteFences-1.0.0-x64.msi`）：

```powershell
dotnet tool install --global wix --version 5.*
wix extension add -g WixToolset.UI.wixext/5.0.2
./scripts/Build-Msi.ps1
```

</details>

<details>
<summary><strong>English Overview</strong></summary>

**LiteFences** is a lightweight, zero-injection Windows 11 desktop fence tool written in pure Rust + Win32 + Direct2D / DirectWrite / DirectComposition. Each group and folder portal runs as a native desktop-layer window that survives `Win+D` without injecting into `explorer.exe`.

Key features include Liquid Glass / Acrylic / Mica / Mica Alt materials, a native Win11 Settings Center, 128px crisp icon pipeline, native OLE drag-out, Quick Search (`Ctrl+Alt+F`), Quick-Hide (`Ctrl+Alt+Space`), Hover-Unroll, multi-monitor topology memory, and full Simplified Chinese / English UI.

Build on Windows x64 with MSVC:

```powershell
cargo build --release --locked
```

</details>

## License

[MIT](LICENSE) · [更新日志](CHANGELOG.md) · [下载最新版](https://github.com/Ltsunahi/LiteFences/releases/latest) · 与 Stardock 无任何关系，也未使用其代码。
