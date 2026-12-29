<div align="center">
  <img src="docs/images/logo.svg" width="84" height="84" alt="LiteFences">
  <h1>LiteFences · v0.4.0</h1>
  <p>Windows 11 原生桌面分组 · Rust + Win32 · 常驻托盘</p>
</div>

## 快速开始

安装 `LiteFences-0.4.0-x64.msi`，或直接运行 `litefences.exe`。首次启动时，未归组的桌面图标会放进「其它」。

- 右键托盘图标新建分组、刷新桌面、调整图标大小和透明度、切换语言、隐藏原生桌面图标或设置开机启动。
- 在托盘菜单选择「修改隐藏快捷键…」，按下新组合键并确定即可生效。选择「检查更新…」会查询 GitHub Releases，发现新版后可确认打开发布页。
- 右键分组中的图标，选择「更换图标…」可指定自定义 `.ico` 文件，也可恢复默认图标。
- 把文件从资源管理器拖进普通分组。手动归组优先，其余项目按扩展名或名称关键字匹配规则。移除图标只改变配置，源文件留在原处。
- 拖动标题栏移动分组，双击标题栏折叠或展开。双击文件夹入口里的子目录进入，点标题栏左箭头返回上一级，或右键标题栏选择「回到入口根目录」。
- 在普通分组中右键单个或多选图标，选择「移到分组」，可移入已有分组或新建分组。源文件位置不变，按 `Ctrl+Z` 可撤销整次移动。
- 在托盘勾选「锁定分区布局」可防止拖动和调整窗口大小。「布局快照」可保存和恢复分组与入口，最多保留最近 10 份。
- 更换显示器后找不到窗口时，先从托盘退出，再运行 `litefences.exe --reset-layout`。程序先保存「重置布局前」快照，再将所有分组和入口重排到当前主显示器并正常启动。与 `--self-test` 同用时仅在临时目录验证恢复流程。
- **Quick-Hide** 支持双击桌面空白处、单击托盘图标或按默认快捷键 `Ctrl+Alt+Space`，再次操作恢复全部分组。
- **Hover-Unroll** 让折叠的分组在悬停时临时展开，移开后收起。
- 按 `Ctrl+Alt+F` 打开快速搜索（Quick Search），可按名称、拼音或扩展名查找。程序实时监听桌面文件变化，自动刷新分组。

## 窗口与配置

每个分组和文件夹入口各有一个置于桌面底层的 Win32 窗口。它们共享图形设备，用 Direct2D 绘图、DirectWrite 排版、DirectComposition 合成。隐藏的控制器窗口处理托盘、热键和系统广播，资源管理器重启后会恢复托盘图标和窗口层级。

启动时从配置目录的 `icons.bin` 复用图标，文件修改时间或大小变化后重新提取。GPU 设备丢失时自动重建设备和窗口绘图表面，硬件设备创建失败时回退到 WARP 软件渲染。

托盘可切换 Acrylic、Mica 和 Mica Alt。默认同步系统明暗主题和强调色，也可固定浅色或深色。Windows 10 上材质效果取决于系统支持。

沿用 v0.3.9 的 `%LOCALAPPDATA%\LiteFencesDesktop\config.json`。旧分组和入口首次加载时自动补齐缺失的位置与尺寸。保存时在同目录原子替换，上一份有效配置保留为 `config.json.bak`。托盘菜单可直接打开配置文件夹。

## 构建与验证

Windows x64 需要 Rust MSVC 工具链、Visual Studio C++ 构建工具和 Windows SDK。仓库的 `rust-toolchain.toml` 指定 Rust 版本。

```powershell
cargo clippy --all-targets -- -D warnings
cargo test --locked
cargo build --release --locked
cargo run --locked -- --self-test
```

自检检查配置读写、共享图形设备、显示器工作区和布局，成功时末尾为 `failures=0`。发布版也会写入 `launcher.log`。隔离测试时可用 `LITEFENCES_DESKTOP_LOG_DIR` 指定配置和日志目录，用 `LITEFENCES_DESKTOP_INSTANCE` 区分实例。

打包前安装 WiX 5 与 UI 扩展，运行以下命令生成 `dist\LiteFences-0.4.0-x64.msi`。

```powershell
dotnet tool install --global wix --version 5.*
wix extension add -g WixToolset.UI.wixext/5.0.2
./scripts/Build-Msi.ps1
```

[MIT 许可证](LICENSE) · [更新日志](CHANGELOG.md) · [下载](https://github.com/Ltsunahi/LiteFences/releases/latest)
