# 给 AI 协作者

## 语言

- **回答和内部推理（思考过程）都用简体中文。** 代码、命令、日志消息保持原样。
- 日志、错误提示、注释也优先中文；只有 API 名称、路径、类型名保持英文。

## 开工前

先读 `交接单.md` 了解历史问题。交接单记录的是旧版，v0.4.0 的构建和验证方式见下文及 `README.md`。

## 这个仓库是什么

LiteFences v0.4.0 是 Rust + Win32 的 Windows 11 桌面分组工具。每个分组和文件夹入口各有一个常驻桌面底层的窗口。

- `src/main.rs` 是程序入口，`src/app.rs` 管理隐藏控制器、事件队列和应用状态。嵌套消息循环只投递操作，由外层循环处理。
- `src/model/` 存放跨平台逻辑，包括配置、分组、布局、规则、撤销和版本比较。配置由 `config.rs` 原子保存到 `%LOCALAPPDATA%\LiteFencesDesktop\config.json`。
- `src/win32/` 负责桌面挂载、分组窗口、托盘、热键、对话框和更新检查。各窗口共享图形设备，使用 Direct2D、DirectWrite 和 DirectComposition。

## 约定

- 在 Windows x64 上运行 `cargo clippy --all-targets -- -D warnings`、`cargo test` 和 `cargo build --release`，再运行 `.\target\release\litefences.exe --self-test`，确认 `failures=0`。
- 非 Windows 主机可运行 `cargo test` 验证模型，并用 `cargo clippy --target x86_64-pc-windows-msvc --offline --all-targets -- -D warnings` 检查 Windows 代码。
- 缩小 `unsafe` 范围，用中文 `// SAFETY:` 注释说明安全前提。
- 提交信息用中文，正文说明「为什么改」和「怎么验证的」。
