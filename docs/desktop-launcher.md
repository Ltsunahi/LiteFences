# 桌面启动器（M1）使用与验证说明

程序：`LiteFencesDesktop.exe`（约 200 KB）
源：`src/bin/litefences_desktop.rs`、`src/bin/litefences_desktop/`
计划：见 [开发计划书-v2.md](../开发计划书-v2.md)

## 怎么用

1. 双击 `LiteFencesDesktop.exe`，不会出现窗口，只在通知区加一个图标。
2. 在桌面空白处**双击** → 整屏虚化，桌面图标铺成居中网格。
3. **双击某个图标** → 用系统关联程序打开，面板收起。
4. **单击空白处** 或 **Esc** → 收起面板，桌面图标恢复原样。
5. 退出：托盘右键 → “退出 LiteFences”，或按 `Ctrl+Alt+Q`。
6. 快捷键：`Ctrl+Alt+Space` 唤出/收起。

双击桌面上的图标本身不会弹面板，仍然按系统默认方式打开——只有点在空白处才算“唤出”。

## 命令行参数

| 参数 | 作用 |
| --- | --- |
| `--blur=auto\|accent\|backdrop\|dim\|off` | 虚化实现。默认 `auto`：先试亚克力，再试 DWM 系统背景，最后深色底 |
| `--no-hide-desktop-icons` | 面板显示期间不隐藏原生桌面图标 |
| `--show-ms=3000` | 启动即显示面板 N 毫秒后自动退出（演示/排障） |
| `--self-test` | 不显示界面，检查虚化、图标枚举、布局、分组与拖放注册，结果写入数据目录并返回退出码 |
| `--drop-test=<路径[;路径…]>` | 排障：把给定路径当成一次外部拖入投给面板，验证拖放链路后退出；结果写 `drop-test.txt`，悬停画面写 `drop-hover.bmp` |
| `--select=N[,N…]` | 启动时选中一个或多个图标（验证多选高亮，配合 `--capture` 截图） |
| `--update-test` | 同步请求一次 GitHub Releases，把结果写进日志后退出（检查更新排障） |

## 数据与日志

- 数据目录：`%LOCALAPPDATA%\LiteFencesDesktop\`
  - `launcher.log`：有界日志（512 KiB 轮换）
  - `icons-hidden.flag`：只在面板显示期间存在；若残留说明上次异常退出，下次启动会先恢复桌面图标
- 目录不可写时依次回退到程序目录 `logs\` 与临时目录。

## 已验证（2026-10-18 本机）

| 项目 | 结果 |
| --- | --- |
| release 构建（Rust 1.98.1，MSVC） | 通过，产物 ~200 KB |
| 启动后无窗口、常驻 | 通过；私有内存 1.8 MB、工作集 11 MB、4 线程、160 句柄 |
| 虚化 | `accent` 实测可见桌面虚化；`backdrop` 在本机近乎不透明，故 `auto` 已改为优先 accent |
| 图标枚举 | 81 项，读自用户桌面 + 公共桌面 |
| 布局 | 2560×1440 @120dpi 下 12 列 × 7 行，网格居中不越界 |
| 面板绘制 | 截图确认图标、两行标签、悬停高亮正常 |
| 原生图标隐藏/恢复 | 日志与截图确认：显示时隐藏，收起后恢复 |

## 未验证（需要在正常权限下由人操作）

- 托盘图标：受限权限（低完整性级别）下 `Shell_NotifyIcon` 返回 `ERROR_ACCESS_DENIED`；正常双击运行应可创建，待实测。
- 桌面空白双击唤出、双击图标启动、单击空白收起、Esc 收起：逻辑已实现，但沙箱里无法注入真实鼠标键盘，需人工确认。
- 多屏、混合 DPI、Win+D、全屏程序、锁屏解锁、Explorer 重启（M3）。

## 构建命令

```powershell
# 仓库自带离线工具链；target 目录放在工作区可写位置
# 如果按 scripts\Setup-Rust.ps1 装了项目自带工具链，先指过去（用系统 Rust 可跳过）
$env:CARGO_HOME = Join-Path $PWD '.tools\cargo'
$env:RUSTUP_HOME = Join-Path $PWD '.tools\rustup'
cargo build --release --features shell --locked --offline
```

产物：`target\release\litefences-desktop.exe`（离线构建先跑一次联网的 `cargo fetch`，或去掉 `--offline`）

## 2026-10-18 第二轮修复（用户实测反馈）

| 反馈 | 定位 | 处理 |
| --- | --- | --- |
| 通知区没有该程序 | 程序是从受限环境（低完整性级别）启动的，`Shell_NotifyIcon` 被系统拒绝（err=5）；正常双击启动不会 | 启动时检测完整性级别，低于中等级别就弹窗询问是否通过资源管理器以正常权限重启；托盘失败时 3 秒后重试一次；收到 `TaskbarCreated`（Explorer 重启）自动重新添加；首次添加发气泡提示，指向 Win11 的 `^` 折叠区 |
| 呼出后点图标打不开程序 | 原设计要双击图标才启动，且双击判定在受限环境下易被吞 | 改为**单击图标即启动**（双击仍然有效）；每次点击都写日志（坐标、命中序号、程序路径），便于再排查 |
| 打开时没有动画 | 无 | 分层窗口整体淡入 150ms（`SetLayeredWindowAttributes` 逐帧提高 alpha），不重绘内容所以没有残影 |
| 双击桌面被 Fences 占用 | Fences 的“双击桌面切换图标”会先吃到手势 | 保留双击，同时把 `Ctrl+Alt+Space` 与通知区菜单作为同等级入口 |

顺带修正：

- 浮层改为 `HWND_TOPMOST`（收起时取消置顶）：之前用 `HWND_TOP`，别的窗口一被激活就把面板盖住了。
- 修掉了动画期间重复绘制导致的文字残影（改为只改整体透明度，不再移动图标）。
- 面板底部加了一行操作提示。

验证：截图确认面板正常绘制、虚化与提示可见、`TaskbarCreated` 重试路径已接；托盘在正常权限下的成功路径仍需人工确认。

## 2026-10-18 第三轮：卡顿修复

用户反馈（管理员权限下）：“打开的时候鼠标移动有一丁点卡顿”。

定位到的两个原因都在 UI 线程上：

1. **图标扫描阻塞消息循环**：每次唤出都会同步枚举桌面并逐个 `SHGetFileInfoW` 取图标。实测冷启动一次扫描 13.8 秒、热一点也要 1.9–3.3 秒（个别快捷方式单个就要 400–500ms）。这段时间消息循环停转，低层鼠标钩子（全局 WH_MOUSE_LL）也跟着延迟，所以是“全系统鼠标发涩”，不只是面板里。
2. **悬停时整屏重绘**：鼠标在图标间移动会触发整窗口重绘（81 个图标 + 162 段文字），每次几十毫秒。

处理：

- 图标扫描移到**后台线程**（`std::thread` + channel + `WM_APP_SCAN`），面板立即出现，扫描完成后自动填充网格；启动时立刻预热一次，之后的唤出直接命中缓存（桌面目录 mtime 变化时才重扫）。
- 增加按需重绘：只画与 `rcPaint` 相交的格子。
- 去掉悬停描边：亚克力/玻璃表面上 GDI 无法“擦除”已画像素，移开鼠标会留残影；等换成逐像素 alpha（`UpdateLayeredWindow`）再恢复高亮。
- 入场动画从 150ms/16ms 一帧调整为 120ms/24ms 一帧，减少分层窗口合成次数。

结果：单次唤出耗时从 3–14000ms 降到 **0–3ms**（扫描在后台，不阻塞）。

副作用与取舍：

- 启动后约 0.2–2 秒内图标才铺满（后台扫描），期间面板是空的但可交互、可关闭。
- 没有鼠标悬停高亮。要恢复需要改成逐像素 alpha 重绘，单次重绘成本会上来（约 10–20ms），放到 M2 一起做。

## 2026-10-18 第四轮：文字消失与自抓屏

现象：用户机器上（管理员实例）图标正常、但所有文字和 ＋ 方块不渲染；受限权限实例却正常。

排查与结论：

- 日志里 `DrawText返回=21`，说明 GDI 认为画成功了；问题在窗口合成，不在字体、坐标或布局。
- 根因：为做淡入用了 `WS_EX_LAYERED` + `SetLayeredWindowAttributes`。分层窗口按像素 alpha 合成时，GDI 文字写入的 alpha 位没被置位，文字整段被丢弃；`DrawIconEx` 画的是位图（自带 alpha）所以不受影响。
- 修复：去掉分层窗口，淡入改成调亚克力浓度（内容只画一次、不重绘），字体改灰度抗锯齿（`ANTIALIASED_QUALITY`）。

顺带加的排障能力（保留在正式版）：

- `--capture=<bmp>`：演示模式下面板显示后自动抓屏。
- 托盘菜单「抓取面板画面（排障）」：从正在运行的实例抓当前面板到 `%LOCALAPPDATA%\LiteFencesDesktop\panel-capture.bmp`。
- `capture-panel.cmd`：双击即用，独立实例打开面板并抓图。
- 坑：`--capture` 必须在释放 DIB 之前写出像素，否则写文件报 1784（缓冲区无效）。

## 2026-10-18 第五轮：文字彻底修好（自绘磨砂底板）

结论性实验：同一份 exe、同一组参数，`--blur=dim`（不透明深色底）文字正常，`accent`（透明亚克力）文字消失。据此确认：

> 透明背景下，GDI 画进窗口的文字像素在 DWM 合成时被丢弃；`DrawIconEx` 的位图自带 alpha 所以存活。

于是放弃系统亚克力，改用 `BlurMode::Frost`（默认）：

1. 唤出前抓一张桌面（此时桌面图标已隐藏）；
2. 缩到 1/10，三次盒式模糊，压暗并轻微偏冷；
3. 作为**不透明底板**铺满窗口，图标、文字、＋、提示都画在它上面。

代价：底板是“唤出那一刻”的快照，不再是实时模糊；打开多约 40ms（实测 39ms）。换来任何机器上文字都可见。

顺带：

- 面板内所有文字共用**同一个字体**、只 `SelectObject` 一次（之前每个图标名都建一次字体，是不稳定因素）。
- 托盘菜单新增「开机自启（已开启/已关闭）」，只写 `HKCU\...\Run` 下 `LiteFencesDesktop` 一个值；也可用 `--autostart=on|off` 设置。
- 排障快捷键 `Ctrl+Alt+F12` 抓当前面板（早/晚两张），托盘菜单也有同名项。




## 2026-10-24 第六轮：把文件直接拖进面板（OLE 拖放）

新增模块 `src/bin/litefences_desktop/drop_target.rs`：浮层窗口注册 OLE `IDropTarget`。

语义（沿用旧面板的安全边界）：

- **只加引用**：拖进来的文件/文件夹/快捷方式记进面板（新项写入 `custom-icons.txt`），归到鼠标松手时所在的分组；
  从不复制、移动或删除源文件。
- 效果协商只返回源端允许的 LINK，其次 COPY，**永不返回 MOVE**；只接受 `CF_HDROP` 本地路径，一次最多 256 项。
- 悬停时整块分组描边 + 标题行高亮，告诉用户松手落到哪个组；落在工具条区域则不接受。
- 松开后底部提示条显示「加入『其它』2 项 / 跳过 2 项（已在面板或不可用）」，4 秒后自动消失。
- 已经在面板里的路径不会重复记录（顺带修掉了「扫描未完成时重复写 `custom-icons.txt`」的隐患）；
  不在目标组时会移入目标组；目标组折叠时自动展开。
- 面板每次唤出都重建窗口，所以拖放目标跟着窗口注册/注销（`ensure_window` 销毁前先 `RevokeDragDrop`）。

排障入口 `--drop-test="A;B"`：直接构造真实 Shell 数据对象（单项走 `IShellItem`、多项走 PIDL 数组）投递
`DragEnter/DragOver/Drop`，并检查项数、分组归属、`custom-icons.txt` 持久化，通过则退出码 0。

本机验证（部署目录 `E:\note\LiteFencesDesktop\LiteFencesDesktop.exe`，数据目录用环境变量隔离到 `E:\note\.build\dt*`）：

| 场景 | 结果 |
| --- | --- |
| `--self-test` | `drop_target=true`，`groups=1`，`failures=0`（同时修掉了自检把「添加图标」格子算成不一致的误报） |
| 单个文件拖入 | `enter=4 over=4 drop=4`（LINK），项数 0→1，落在「其它」，已写 `custom-icons.txt`/`groups.txt` |
| 文件 + 文件夹同批 | 2 项，`custom-icons.txt` 两行，分组两行 |
| 重复拖入同一批 | 提示「跳过 2 项」，`custom-icons.txt` 仍两行 |
| 悬停画面 | `drop-hover.bmp` 截图可见整块绿色描边与标题行高亮 |
| 单元测试 | `cargo test --release --features shell --bin litefences-desktop` 通过 |

未验证：真实 Explorer 跨窗口手势的鼠标操作（沙箱内无法注入拖动），需人工从资源管理器拖一次确认观感。

## 2026-10-24 第七轮：修「新建分组后软件自己退出」

现象：点「＋ 新建分组」→ 输入名字 → 确定，面板消失、进程直接结束（日志停在 `新建分组「…」` 之后）。

根因：输入对话框 `text_input.rs` 的窗口过程在 `WM_DESTROY` 里调了 `PostQuitMessage(0)`。
对话框和主程序在**同一个线程消息队列**里，这条 `WM_QUIT` 不会被对话框自己的模态循环吃掉，
而是留给主循环 → `GetMessageW` 返回 0 → 常驻进程正常退出。所以看起来像“点一下软件就关了”，也没有崩溃日志。
`hotkey_dialog.rs`（改热键）是同一份写法，同样会退出软件。

修法：

- 两个对话框的 `WM_DESTROY` 改成只置 `closed = true`，不碰主消息队列；
- 对话框状态从 `OnceLock::set`（只能成功一次）改成每次打开都重置：不然第二次打开会直接返回上次的结果；
- 窗口类底色画刷与输入框画刷只建一次/用完释放，不再每次开对话框泄漏；
- 主循环进出各加一行日志（`进入主消息循环` / `主消息循环结束，进程退出`），以后再出现“自己关掉”能一眼分清正常退出和崩溃。

回归：新增 `scripts/Test-NewGroupUi.ps1`（窗口枚举 + `PostMessage` 注入点击与 `WM_COMMAND`，数据目录隔离到 `%TEMP%` 之外的独立目录）。
修复前的构建上跑，一次就在“点完确定”后掉进程；修复后的构建连续建两个分组都正常，面板全程不收起，进程只在最后收到关闭消息时退出：

```
ok: 新建分组「自动测试A」，进程仍在运行
ok: 新建分组「自动测试B」，进程仍在运行
[其它] / [自动测试A] / [自动测试B]
final_alive=False (关闭后应为 False)  → PASS
```

## 2026-10-26：资源管理器重启后的图标状态（M3 一项）

以前 Explorer 重启时只重建托盘图标：面板开着的话，桌面图标会跟着恢复可见，而我们记的 `icons_hidden=true` 没变，
等面板收起时再切一次反而把桌面图标藏住了。

现在 `TaskbarCreated` 里额外做两件事：

- 桌面图标应该藏着的（面板正显示、`icons_hidden` 为真）就再藏一次；DefView 刚重建时可能还不存在，
  所以用 700 ms 的定时器重试最多 3 次，仍失败就记 `icons_hidden=false` 交给下次唤出，不会卡在错误状态。
- 顺手重扫一遍桌面图标（集合可能变了）。

验证（不重启真实 Explorer，直接给宿主窗口发 `RegisterWindowMessage("TaskbarCreated")`）：日志出现
`收到 TaskbarCreated（资源管理器重启）` 与 `资源管理器重启后已重新隐藏桌面图标`，随后收起面板、桌面图标恢复可见，
进程正常退出。`--self-test` 仍为 `failures=0`。

## 2026-10-26：常驻内存回收与资源占用实测（M4 一项）

问题：整屏静态帧缓存（32 位 DIB，2560×1440 ≈ 14.7 MB）和界面字体只在面板显示时有意义，
但以前收起面板后仍然留着，常驻私有内存会从 ~8 MB 涨到 ~22 MB。

修法：`hide_panel` 末尾调用 `free_caches()` —— 删内存 DC、删位图、删字体、丢掉磨砂底板，
下次唤出在 `WM_PAINT` 里按需重建（耗时几毫秒）。

实测（部署 exe，`--self-test` 之外不显示面板；数据目录隔离）：

| 状态 | 私有内存 | 工作集 | 句柄 |
| --- | --- | --- | --- |
| 常驻（刚启动，未唤出） | 7.7 MB | 34.0 MB | 400 |
| 面板显示中（84 个图标） | 22.1 MB | 63.1 MB | 403 |
| 收起后 2 秒 | 7.9 MB | 48.9 MB | 403 |

- 空闲 CPU：收起后 10 秒内 CPU 时间增量 0 ms。
- 结论：常驻私有内存 < 20 MB 的目标满足；面板打开时的 22 MB 是整屏缓存，收起即归还。

## 2026-10-26（第二轮）：内容放不下时可以滚动

以前图标多、分组多、或者屏幕小的时候，布局会一直缩格子，缩到下限还得把最后几行挤出屏幕外（不可见也点不到）。

现在：

- 格子最小只缩到 96×104（按 DPI 缩放），再小名字就看不清了；剩下的内容改为**滚动**查看。
- 滚轮滚动（面板不抢焦点，靠系统「悬停时滚动非活动窗口」把 `WM_MOUSEWHEEL` 送进来），一次约半格高；
  右侧出现细滚动条显示位置；内容不超高时滚动条不出现。
- 内容区裁剪到工具条/横幅以下，滚动时不会画到工具条上；滚到底留出提示条的高度。
- 列数不再超过「最大一组的项数」——以前会开出一堆空列，把每组挤到左边。

验证：

- 新增单测 `overlay::layout_tests::tiles_fit_inside_the_panel`：在 2560×1440 / 1920×1080 / 1366×768 / 1280×720，
  1～8 个组、84～200 项的组合下，要求每格横向不越界、纵向落在 `content_height` 内且能被滚动覆盖。
  （改之前 1920×1080、3 组、120 项就会越界 62 px，测试先红后绿。）
- 实机截图：12 个组、84 个图标时内容超出一屏，滚动前 `scroll-before-2026-10-26.png`、滚动 5 格后
  `scroll-after-2026-10-26.png`（内容上移约 250 px，右侧滚动条下滑）。

## 2026-10-27：标题吸顶 + 文件夹入口

### 分组标题吸顶

滚动时，已经滚出顶部、但内容还在可见区的那一组，标题会固定在内容区顶部（带不透明底色，压在图标之上），
点击它照样能折叠，右键能重命名/折叠/移除。换了组就换吸顶的那一条。

### 文件夹入口（只读）

托盘菜单（面板左上角「设置」也是同一个菜单）新增「添加文件夹入口…（只读展示目录内容）」：

- 用系统目录选择器挑一个文件夹，面板里就多出一个「入口：目录名」分组，显示该目录**一层**内容
  （文件夹在前、其余按名字），最多 200 项；图标用系统图像列表，双击/单击照常用关联程序打开。
- **只读视图**：入口里的项不能拖动、改名、换图标，也不接收外部拖入；「移除」不会删文件。
- 右键入口标题 → 重命名 / 折叠 / 删除；删除只移除入口，目录内容不动。
- 持久化在 `portals.txt`（`目录<TAB>显示名<TAB>折叠`），**不写** `groups.txt` / `layout.txt`。
- 目录时间戳没变就复用上次结果，避免每次唤出都重新取图标（这台机器上单个 .lnk 图标要 200–1400 ms）。

验证（隔离数据目录，fixture 目录含 6 个 txt + 1 个子目录）：

- `portals.txt` 一行配置后唤出面板，日志为 `唤出面板：7 项 + 添加按钮`，分组标题 `入口：调试目录 (7)`，
  子目录与 6 个文件按「文件夹在前」排列（截图 `portal-panel.png`）；
- `groups.txt` 仍只有 `[其它]`，没有入口组；`layout.txt` 没有入口项；`portals.txt` 原样保留；
- 吸顶：12 组滚动 5 格后，顶部固定显示 `组2 (7)`，其余内容从下方滚过（`scroll-after.png`）。

## 2026-10-27（第二轮）：文件夹入口支持排序

右键入口标题 → 菜单里多了三项（当前项打勾）：

| 排序 | 规则 |
| --- | --- |
| 文件夹在前，再按名称（默认） | 目录优先，同类按名称大小写不敏感 |
| 按名称 | 不分类别，全部按名称 |
| 按修改时间 | 新的在前，同一时间再按名称 |

排序方式存进 `portals.txt` 的第 4 列（`folder` / `name` / `time`），留空按默认；
改排序会立刻重扫该目录并重排，且算进入口的版本号（不会因为缓存而不生效）。

验证：

- 单测 `portals::tests::{folder_first_puts_directories_ahead, name_mode_ignores_kind_and_case,
  time_mode_puts_newest_first, sort_mode_round_trips}`；
- 实机：fixture 目录里把 `文档1..6` 的修改时间设成递增，`portals.txt` 写 `sort=time` 后，
  面板显示 `文档6,5,4,3,2,1` 再 `子目录A`（与默认的「文件夹在前 + 名称」顺序相反），
  截图 `artifacts/portal-sort-time-2026-10-27.png`。

## 2026-10-27（第三轮）：标题整行可点 + 拖动标题调分组顺序

### 整行可点

以前只有标题行左边「箭头 + 组名」那一块能点，右边空白点了没反应（还会被当成“点空白”把面板收起）。
现在整条标题行都算，按下的位置随便，松开就折叠/展开；右键整行仍然弹分组菜单。

### 拖动标题调整顺序

- 按住分组标题（任意位置）上下拖，出现一条蓝色插入指示线，松手即把该组移动到那个位置；
  顺序写进 `groups.txt`，重启保持。
- 拖动阈值 4px：没拖够就是单击折叠，和上面那条共存互不干扰。
- 文件夹入口是只读视图，不允许拖动排序；插入位置也不会把普通组塞到入口后面（入口固定最后）。

验证（`E:\note\.build\test-header.ps1`，注入真实鼠标消息，隔离数据目录）：

```
ok: 整行右侧点击能折叠        # 点在标题行最右侧 x=2000
ok: 再点一次展开
ok: 触发了分组排序            # 按住「组A」标题拖到「组B」下方
groups.txt → [组B] [组A] [其它]
```

插入指示线的样式迭代：

1. 第一版：整行 4px 实心条，颜色误用 `0x0080D0FF`（`COLORREF` 是 `0x00BBGGRR`，实际是 RGB(255,208,128) 暖黄）——用户反馈“太丑”；
2. 第二版：居中 220dp 短胶囊 + 两端圆点——用户反馈“怎么只有一半长”；
3. 现在：**整条细线**（3dp，18dp 内边距）横向铺满内容区，96 段线性渐变：中间 #A6CCFF、两端 #5E86B8，
   既不像整条死板亮条，也不会在两端断掉；插回原位（不改变顺序）时不画。

截图：`artifacts/header-drag-2026-10-27.png`。

顺带修掉一个真 bug：拖动时是先 `InvalidateRect + UpdateWindow` 再写回 `App.header_drag`，paint 读到的是上一次的
目标位置，导致指示线要等下一次鼠标移动才出现（看起来像“不显示”）。现在先更新状态再重绘。

## 2026-10-27（第四轮）：打开面板的入场动画

以前只有亚克力模式有“浓度淡入”，默认的磨砂底板是直接“啪”地出现。现在所有虚化模式都有入场动画：

- 面板整帧用 `AlphaBlend`（msimg32，`SourceConstantAlpha`）从 0 叠到 255，时长 220ms，ease-out；
  动画期间工具条/搜索框也画进静态缓存，跟着一起淡入，不会出现“面板淡入、工具条瞬现”。
- 因为窗口本身不透明、又不能改回分层窗口（会让 GDI 文字整段丢失），所以这里是**逐帧把缓存位图按不透明度叠到屏幕**，
  文字和图标都是位图的一部分，不存在被合成丢弃的问题。
- 动画期间点击仍按原来的 `animating()` 拦截，不会误触。

验证：连续采样面板左上角像素（这块在游戏画面上是纯白，面板是橙色横幅），可见 255→187,88,72→180,60,40 的过渡帧；
动画结束后 `static_dirty` 重画一版不含工具条的静态帧。

## 2026-10-29：把入场动画做顺

用户反馈“不太流畅”。测下来有三个原因，逐个改掉：

1. **每帧在缩放整屏**：为了做 96%→100% 的缩放，每帧要对 2560×1440 重采样一次，
   日志实测 `入场动画单帧偏慢：39ms`——240ms 的动画只有 6 帧左右，必然卡。
   现在改成 1:1 叠加，单帧 2–3ms。
2. **叠加上一帧导致曲线跑偏**：每帧都 blend 到“上一帧结果”上，视觉不透明度是复合的，
   实际 80ms 就冲到接近满，看起来像“闪一下”。现在按目标值反算每帧增量：
   `step = (target - current) / (1 - current)`，曲线严格走 ease-out 的 240ms。
3. **WM_TIMER 抖动**：靠 16ms 定时器推帧，实测出现 94→98→114→145→177→193→224→239ms 这种
   16/31ms 交替的空档（约 33fps 且不均匀）。现在改成**同步循环 + `DwmFlush()`** 跟随合成器节奏，
   实测 `入场动画：23 帧 / 240ms`（≈10ms 一帧，约 96fps），动画结束才把消息让出来。

顺带：唤出前先把静态帧预热进缓存（省掉动画第一帧的整屏重绘），第一帧仍是混合冷启动，个别 30ms，
但那一下面板还不透明度≈0，看不见。日志保留 `入场动画：N 帧 / Xms` 与 `单帧偏慢` 便于以后回归。

### 补充：只淡入“看不出来”

1:1 淡入虽然顺，但磨砂底本来就是同一张桌面的模糊版，肉眼几乎看不出变化——用户反馈“根本没动画”。

所以加回**位移**（不重采样）：整帧从下方 20dp 滑到原位，同时淡入。顶部露出的那一条用底板位图
按同一透明度补（`Backdrop::blend_into`，只缩放那条小区域），既不会露出清晰桌面，也不会掉帧。

实测 `入场动画：27 帧 / 240ms`（≈9ms/帧），只有第一帧混合冷启动偶发 25ms，而那一下不透明度≈0。

### 补：开场“字会闪”

原因是**第一帧窗口表面是空的**：新建的窗口在第一次 paint 之前，DWM 合成出来的内容是黑的，
而入场动画第一帧的不透明度≈0，`AlphaBlend` 不改目标像素，于是屏幕上先闪过一帧黑（看起来像字闪一下）。

修法：唤出时（桌面图标已隐藏之后）抓一张**整屏原图** `ScreenBase`，动画**只在第一帧**贴它当底，
后续帧仍走叠加；这样第一帧就是“桌面原样”，之后再淡入。

注意别每帧都贴：实测每帧多一次整屏拷贝会把帧数从 25 砍到 12。
当前实测 `入场动画：24–26 帧 / 244ms`。

## 2026-10-29（第二轮）：配色主题

面板原来所有颜色都写死，现在抽成 `theme.rs` 里的 `Theme`，托盘/设置菜单里直接选：

| 主题 | 观感 |
| --- | --- |
| 深空蓝（默认） | 深灰底 + 冷蓝强调（原来的样子） |
| 石墨灰 | 中性灰，强调色偏银 |
| 午夜紫 | 紫底 + 亮紫强调 |
| 森林绿 | 墨绿底 + 青绿强调 |
| 暖砂（浅色） | 浅米底 + 深色文字，浅色磨砂面板 |

实现要点：

- 颜色全部是 `COLORREF`（`0x00BBGGRR`），`theme.rs` 里按主题定义：工具条/按钮/文字/次要文字/分隔线/强调色/图标阴影/提示条/拖入高亮/警告横幅。
- 磨砂底板也吃主题色：`tint` + `tint_strength`。深色主题混 45%，浅色主题要压到 86% 才压得住桌面，否则黑字在暗桌面读不清。
- 主题存进 `settings.txt` 的 `theme=`（和 `hotkey=` 一起整份读写，改一项不会冲掉另一项）。
- 切换后界面立刻重画；**磨砂底色的变化要下次唤出才生效**（底板是唤出瞬间抓的，没法回头再染）。

验证：五个主题各跑一次 `--show-ms` + `--capture` 截图（`E:\note\.build\themes\*.png`），
`cargo test` 9 项通过（新增主题 3 项：回退、颜色混合、key 唯一）。

## 2026-10-29（第三轮）：改成 MSI 安装

原来的 `install.ps1` 只能在 PowerShell 里跑，双击安装体验一般，也进不了「设置 → 应用」的规范列表（该脚本后来已从便携包移除）。
现在用 WiX v5 出 MSI：

| 文件 | 作用 |
| --- | --- |
| `packaging/LiteFences.wxs` | 打包定义（WiX v5 语法，`Scope="perUser"`） |
| `packaging/使用说明.txt` | 打包进去的说明书（和便携目录那份保持同步） |
| `scripts/Build-Msi.ps1` | 构建脚本：版本号取自 Cargo.toml，暂存 exe + 说明，调 `wix build` |

口径：

- **按用户安装**到 `%LOCALAPPDATA%\Programs\LiteFences`，不需要管理员权限；
- 开始菜单快捷方式（`程序\LiteFences\LiteFences.lnk`）+ 桌面快捷方式，图标直接取自 exe；
- `MajorUpgrade` 不允许降级；卸载走 MSI，**不动** `%LOCALAPPDATA%\LiteFencesDesktop` 的配置；
- 组件 KeyPath 用 HKCU 下的注册表值（快捷方式本身不能当 KeyPath）。

验证（本机实测整轮）：

1. `msiexec /a` 解包：产物落在 `LocalApp\Programs\LiteFences\`，exe 与说明书齐全；
2. （当时先用 `卸载.cmd -Quiet` 清掉旧脚本安装）→ `msiexec /i ... /qn` → 文件、两个快捷方式、
   `设置 → 应用` 里的 LiteFences 0.1.0（Publisher=Ltsunahi）都在；
3. 已安装的 exe 跑 `--self-test`：`failures=0`；
4. `msiexec /x {ProductCode} /qn` → 程序目录与桌面快捷方式都被清掉，配置目录保留。

### 补：安装向导与正常卸载

第一版 MSI 没有 UI，双击只是静默装完，卸载只能靠「设置 → 应用」。现在接上 `WixToolset.UI.wixext`：

- `ui:WixUI Id="WixUI_Minimal"`：欢迎 → 许可（`packaging/LICENSE.rtf`）→ 进度 → 完成；
- 已安装时再次运行同一个 MSI 会进入「修复 / 卸载」维护界面；
- 完成页写明「以后要卸载请到设置 → 应用」，不再需要任何 .cmd；
- 安装目录多放一份 `LICENSE.txt`；
- 包语言 `Language=2052` + `Codepage=936`（1252 装不下中文，会报 WIX0311）。

同时把便携目录里的 `安装.cmd` / `卸载.cmd` / `install.ps1` / `uninstall.ps1` 全部删掉——
只保留 exe（便携直跑）、MSI、使用说明、LICENSE，避免两套安装/卸载方式并存。

实测：0.1.0 静默升级到 0.2.0（ARP 变 0.2.0，旧 ProductCode 自动移除）；
`msiexec /x` 卸载后程序目录、开始菜单目录、桌面快捷方式都清掉，配置目录保留；再装回来三个文件齐全。
UI 窗口本身在这个沙箱会话里起不来（msiexec 从非交互上下文启动时看不到它的对话框），
但已用 `wix msi decompile` 确认包里有 223 处 Dialog/WixUI 表项，且静默安装/卸载全部通过。

## 2026-10-29（第四轮）：中英双语

新增 `src/bin/litefences_desktop/i18n.rs`：

- `t("中文", "English")` 就地取文案，调用点不需要 key、也不需要查表；
- `resolve("auto")` 用 `GetUserDefaultUILanguage` 判断系统语言（主语言 ID 0x04 = 中文）；
- 语言存在 `settings.txt` 的 `lang=auto|zh|en`，菜单里三项打勾；切换后重建面板窗口（标题也要换）；
- 覆盖范围：工具条（设置/新建分组/移除/搜索占位）、提示条四种状态、分组与图标右键菜单、
  三个输入对话框标题与按钮、热键对话框、低权限横幅、拖入结果提示、托盘菜单、主题名、入口排序名、
  默认分组「其它」在英文界面显示 Others（文件里仍存中文，不动数据）。
- 日志保持中文，不参与翻译。

验证：`lang=zh` / `lang=en` 各跑一次 `--show-ms` + `--capture` 截图对比（工具条、横幅、提示条、
分组标题、添加格子全部切换）；`cargo test` 11 项通过（新增 i18n 两条：切换、解析）。

已知缺口：MSI 安装向导仍是英文（WiX UI 扩展只带英文资源，中文 wxl 需要整份手工翻译）。

### 补：安装向导中文化

之前向导是英文，原因不是缺资源——`WixToolset.UI.wixext` 的 wixlib 里本来就有 40 种语言，zh-cn 有 561 条文案
（从扩展 DLL 的嵌入资源 `WixToolset.UI.ui.wixlib` 里解开 `wix-ir.json` 可以查证）。
问题是构建时没传 `-culture`，WiX 默认走 en-us。

现在 `scripts/Build-Msi.ps1` 加了 `-Culture` 参数（默认 `zh-cn`），产物向导全中文：
欢迎、许可（MIT）、进度、完成、修复/卸载、错误页；`-Culture en-us` 可出英文向导包。

验证：`wix msi decompile` 检查 —— 「[ProductName] 安装程序」「我接受许可协议中的条款」「上一步(&B)」「安装(&I)」
「取消」等 128 行中文；静默安装/卸载/重装链路照旧通过。

## 2026-10-29（第五轮）：配置改成 JSON

原来 6 个 tab 分隔的 txt（layout/groups/portals/settings/custom-icons/hidden-icons）各自读各自写，
没有结构、没有版本号、写入不是原子操作。现在统一成一个 `config.json`：

| 之前 | 现在 |
| --- | --- |
| `layout.txt` | `config.items[]`：`path` / `name` / `icon` |
| `groups.txt` | `config.groups[]`：`name` / `collapsed` / `paths[]` |
| `portals.txt` | `config.portals[]`：`dir` / `name` / `collapsed` / `sort` |
| `settings.txt` | `config.settings`：热键 / 主题 / 语言 |
| `custom-icons.txt` | `config.custom[]` |
| `hidden-icons.txt` | `config.hidden[]` |

实现要点（`src/bin/litefences_desktop/store.rs`）：

- `version` 字段留给以后写迁移；所有字段 `#[serde(default)]`，加字段不会把旧配置读崩；
- **原子写入**：先写 `config.json.tmp` 再 `rename`，旧文件同时复制成 `config.json.bak`；
- 解析失败不改写原文件：备份成 `config.broken.json`，退回默认配置并记日志，程序照常能用；
- 旧 txt 只在首次启动读一次，迁移成功后改名 `*.migrated` 留底。

验证：把真实数据目录复制一份跑迁移 —— `config.json` 10916 字节、83 条 items、2 个分组、1 条 hidden，
自检 `failures=0`；再跑第二次（只剩 config.json）仍然 `items=82`、分组 2、`failures=0`。
`cargo test` 13 项通过（新增 store 两条：序列化往返、缺字段回退）。

## 2026-10-29（第六轮）：换台机器也能跑

审了一遍“拿到别人电脑上会发生什么”，修了三处会直接翻车的地方：

### 1. 桌面目录改用系统 API

原来按 `USERPROFILE` / `PUBLIC` / `OneDrive` + `\Desktop` 猜路径。桌面被重定向到 D 盘、
或者中文 OneDrive 的「桌面」目录时就扫不到图标。现在先问 `SHGetKnownFolderPath`：
`FOLDERID_Desktop` + `FOLDERID_PublicDesktop`，环境变量只作兜底；顺带按小写去重。
日志里会打印实际使用的目录，方便排障：

```
INFO 桌面目录：C:\Users\16\Desktop | C:\Users\Public\Desktop
```

### 2. 静态链接 CRT

原来动态依赖 `VCRUNTIME140.dll` + UCRT，干净机器没装 VC++ 运行库就起不来。
`.cargo/config.toml` 加 `target-feature=+crt-static`，产物 576,512 字节，
字符串表里已经搜不到 `VCRUNTIME140.dll` / `api-ms-win-crt-*`。

### 3. 崩溃留痕

`panic = "abort"` 下崩溃是静默的。加了 panic hook：消息 + 文件:行号写进 `launcher.log` 再终止，
别人的机器上闪退至少能查。

验证：全新数据目录启动 → 桌面目录解析正确、扫到 82 项、自检 `failures=0`；
静态链接版本同样通过；MSI 重装后运行正常。

## 2026-10-29（第七轮）：首次引导 + 删掉排障入口

### 首次引导卡

面板第一次打开时在底部弹一张说明卡：

```
欢迎使用 LiteFences
· 拖动图标换位置，按住分组标题可调整分组顺序
· 从资源管理器拖文件到面板即可加入（只记录路径）
· 单击空白处或按 Esc 收起面板
                                              [ 知道了 ]
```

- 状态存在 `config.json` 的 `onboarded`；点「知道了」立刻收起并记住，点别处也照样执行并收起；
- 就算直接按 Esc 关面板，收起时也算“看过”，下次不再出现（只出现一次）；
- 不拦任何操作：卡片只是画在图标上层，点它下面的图标仍然有效。

实现里踩过的坑：一开始想用 `WM_TIMER` 9 秒后自动收，但 `reshow()` 会重建窗口、把定时器一起杀掉，
所以改成「收起面板即视为看过」，不依赖定时器。

### 删掉排障入口

- 托盘/设置菜单去掉「抓取面板画面（排障）」，`Ctrl+Alt+F12` 热键一并移除（`start_capture`、`MENU_CAPTURE` 已删）；
- 命令行 `--capture` / `--self-test` / `--drop-test` 保留：只有开发和我做验证时用，不出现在界面和说明书里。

验证：全新数据目录首次启动出现说明卡（截图），收起后 `config.json` 的 `onboarded` 变 true；
第二次启动截图确认不再出现。

## 2026-10-31：exe 图标与版本信息

之前 exe 没有任何资源：`ProductName / FileVersion / CompanyName` 全空，图标是系统默认的，
任务栏、资源管理器、快捷方式、MSI 的「设置 → 应用」里都是白板。

现在：

- `packaging/app.ico`：16/24/32/48/64/128/256 七个尺寸（深色圆角底 + 2×2 分组方块）；
- `build.rs`：Rust 不会编译 `.rc`，这里直接找 Windows SDK 的 `rc.exe`
  （`RC` 环境变量 → PATH → `Windows Kits\10\bin\<ver>\x64\rc.exe` 取最高版本），
  现场生成版本资源并 `cargo:rustc-link-arg=...res` 链进 exe；找不到就只打 warning，不阻断构建；
- 版本信息：ProductName=LiteFences、FileVersion/ProductVersion=0.2.0（取自 `CARGO_PKG_VERSION`）、
  CompanyName=Ltsunahi、FileDescription=LiteFences 桌面启动器、OriginalFilename、Copyright、项目地址；
- MSI 补了 `ArpDisplayIcon` 组件，往 `HKCU\...\Uninstall\[ProductCode]` 写 `DisplayIcon`，
  「设置 → 应用」里的 LiteFences 现在有图标。

踩到的两个坑（都记在 build.rs 注释里）：

1. rc 的字符串里反斜杠是转义，`C:\note\...` 里的 `\n` 会变真换行 → 路径必须写成两遍反斜杠；
2. 不 include `winver.h` 时，`VS_VERSION_INFO VERSIONINFO` 会被当成**字符串名**，资源 ID 不是 1，
   `FileVersionInfo` 读不到（枚举能看到 RT_VERSION=16，但读出来是空的）→ 改成数字 `1 VERSIONINFO`；
3. 中文 VALUE 需要 `#pragma code_page(65001)`，否则 rc 按 ANSI 解析直接报 RC2133。

验证：`FileVersion=0.2.0 / ProductName=LiteFences / CompanyName=Ltsunahi / Desc=LiteFences 桌面启动器`；
从 exe 里按 256/48/16 提取图标都正确；MSI 重装后 `DisplayIcon` 指向安装目录的 exe；
`cargo test` 13 项通过，self-test `failures=0`。

## 2026-10-31：图标索引缓存（收益有限，但定位到了真瓶颈）

启动时逐个文件调 `SHGetFileInfo`，82 项实测 1.7 秒。先把「路径 → 系统图标列表索引」缓存到
`icons-cache.json`（路径 + 修改时间 + 大小 + 索引），命中就直接 `ImageList_GetIcon`。

实测（81 项）：

| 场景 | 耗时 | 命中 |
| --- | --- | --- |
| 冷缓存 | 999 ms | 0 |
| 热缓存 | 818 ms | 81 |

只快了 181ms。进一步看：81 条索引**全不相同**，热缓存下平均每个图标仍要 10ms——
说明瓶颈不在 `SHGetFileInfo`，而在 `ImageList_GetIcon`：每次取图标都要从系统图像列表里解码一次位图。

结论：索引缓存保留（没有副作用，命中率 100%，省掉 shell 查询），但要真正到 100ms 级，
下一步得做**像素缓存**：把 48×48 的位图落盘（二进制），启动时 `CreateIconIndirect` 直接重建 HICON。

### 补：像素缓存（真正的加速）

索引缓存只省掉 shell 查询（818ms）。这轮做像素缓存：把 48×48 的 BGRA 位图存进 `icons.bin`，
启动时 `CreateDIBSection + CreateIconIndirect` 直接重建 HICON，完全绕开 `ImageList_GetIcon`。

| 场景 | 耗时 | 命中 |
| --- | --- | --- |
| 冷启动（无缓存） | 880 ms | 0 |
| 热启动 | **17 ms** | 81/81 |

缓存文件 750 KB（81 项），按「修改时间 + 大小」失效，单条变了只重取那一条。

踩的坑：一开始想用 `SHIL_JUMBO`（256px）当源、缓存 64px，结果很多小图标在 256px 列表里
根本不存在，取回来是空白/黑点（截图里 HypoMux、VS Code、微信都成了小方块）。退回
`SHIL_EXTRALARGE`（48px）+ 48px 缓存，1:1 拷贝，图标全部正常。

## 0.3.0：键盘操作

面板是 `WS_EX_NOACTIVATE` 不抢焦点，键盘事件一直是从全局低级键盘钩子（`WH_KEYBOARD_LL`）来的——
之前只处理了 Esc。这轮把它扩成完整的一套：

| 按键 | 行为 |
| --- | --- |
| 方向键 | 在网格里移动选中（按列数换算），缩出可视区自动滚动 |
| Enter | 打开选中的图标（复用鼠标单击的 `launch_and_hide`） |
| Tab / Shift+Tab | 跳到下一个/上一个分组的第一个图标，折叠的组会展开 |
| Esc | 原有逻辑：先退移除模式 / 清搜索，再收起 |

选中状态存在 `App.selected`，选中框用主题强调色描两圈（裁剪到内容区，不会画到工具条上）。

踩的坑：一开始把 `draw_selection` 插在 `if app.drag.active { draw_drag(...) }` 的花括号里，
结果只有拖动时才画选中框，截图上一直看不到——移出来就好了。

排障参数：`--select=N` 启动时直接选中第 N 个图标（配合 `--capture` 截图验证用）。

## 0.3.4：唤出即搜

面板不抢焦点，所以搜索改成从键盘钩子接收无修饰键的字母/数字：

| 按键 | 行为 |
| --- | --- |
| 字母/数字 | 直接追加到关键字，自动展开搜索框 |
| Backspace | 删一个字；删空后再按一次收起搜索 |
| 方向键 | 在结果之间前后移动 |
| Enter | 打开选中的结果 |
| Esc | 清空搜索并恢复分组布局 |
| Tab | 搜索时不切分组 |

命中按相关度排成紧凑网格：原名完全匹配 / 前缀 / 子串优先，其次是紧凑形式（去掉空格标点）、
拼音首字母（`bdwp` → 百度网盘）和英文单词缩写（`vsc` → Visual Studio Code）。
没有结果时内容区显示「没有匹配的图标」。

实现要点：`search.rs` 用 GB2312 一级汉字（GBK `0xB0A1`–`0xD7F9`）按拼音排序的特性，
查 23 个声母边界把汉字转成首字母，不需要词库；`overlay.rs` 的 `search_grid()` 只按面板宽度算列数，
结果多少不影响列数（否则删字后列数会卡住）。

限制：只接收 ASCII 字母/数字，中文输入法不能直接打字；带 Ctrl/Alt/Win 的组合键不拦截。

## 0.3.5：多选、撤销、右键文件操作、全拼与检查更新

### 多选

普通点击仍是单选；`Ctrl` 点选增减，`Shift` 按当前可见顺序连选。多选后：

- 拖动任意一个已选项，整组一起移动；落点是目标分组时调用 `move_items_to_group`，
  源图标在拖动期间全部从静态帧隐藏；
- `Delete` 调用 `remove_items`，只移除面板引用，不动源文件；
- 右键菜单显示「已选 N 项」，并提供打开所在位置、属性、复制 N 条路径、批量移组和批量移除；
- `Esc` 先取消多选，再按一次才清搜索或收起面板。底部提示条会显示当前选中数量。

多选状态在 `App.selection: Vec<usize>`，锚点在 `selection_anchor`。方向键移动时会同步成单选，
避免键盘选中框和鼠标多选各画一套。

### 单步撤销

`Ctrl+Z` 撤销最近一次改动，快照在 `App.undo`，只保留一步。覆盖范围：拖动排序 / 移组、
批量移除、重命名、换图标、恢复默认图标，以及分组的新建、改名、删除、排序和「新建分组并移入」。

实现上先存 `groups`、`custom`、`hidden`、桌面项顺序（路径 + 显示名 + 自定义图标）和当前选择；
撤销时重新扫描桌面，再按快照恢复。代价是 UI 线程要重扫一次（本机 81 项约数秒），
换来的是不用维护一套增量操作日志。

### 右键文件操作

`file_actions.rs` 通过 `SHOpenFolderAndSelectItems` 打开所在位置，`ShellExecuteExW` 的
`properties` 动词打开属性，剪贴板用 `CF_UNICODETEXT` 写入路径。多选复制按行拼接，顺序与面板一致。
属性对话框会被置顶面板挡住，所以打开前先收起面板。

### 全拼与多音字

`search.rs` 内置 `pinyin_data.txt`（6,758 字，来自 Windows 自带的单字拼音表），每个字保留多个读音。
搜索时按字符位置做笛卡尔组合，上限 24 种，避免长名字里多个多音字把组合数放大：

- `重庆` → `zhongqing` / `chongqing`，首字母 `zq` / `cq`；
- `长江` → `changjiang` / `zhangjiang`；
- `银行` → `yinhang` / `yinxing`。

全拼精确匹配 745 分、前缀 730 分、子串 680 分，仍排在普通名称子串之前。表里没有的生僻字
退回原来的 GB2312 声母边界表，只保证首字母。

### 检查更新

`update.rs` 后台线程请求 `api.github.com/repos/Ltsunahi/LiteFences/releases/latest`，
比较前三段版本号；发现新版本用托盘气泡提示，点击气泡打开下载页。结果通过 `WM_APP_UPDATE`
投递回 UI 线程。启动时自动检查可以在托盘菜单关闭，状态存 `config.json` 的 `settings.check_updates`。

两个实际环境问题：

1. WinHTTP 的 `WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY` 只做 WPAD 自动发现，不会使用 WinINET 的静态代理。
   现在先读 `HKCU\...\Internet Settings` 的 `ProxyEnable` / `ProxyServer`，用命名代理请求；
   失败后再退回自动代理。
2. GitHub API 对未认证请求按 IP 限流（共享出口很容易 403）。API 没有 `tag_name` 时，
   自动抓 `github.com/Ltsunahi/LiteFences/releases/latest` 页面里的 `/releases/tag/<版本>` 兜底。

排障参数 `--update-test`：同步请求一次，日志应出现
`更新接口正常：最新=v0.3.5 当前=0.3.5 地址=...`，退出码 0。

## 0.3.6（2026-11-26）

- 点击搜索框可以直接输入中文或粘贴关键词。输入法选词时，方向键和回车优先交给候选框。
- 同组内可一次拖动多个图标，保留所选图标的相对顺序。Ctrl+Z 可以还原排序，也可以撤销文件夹入口改名或移除。
- 可移动设备断开时保留手动添加的图标、显示名、分组和文件夹入口。路径恢复后可继续使用。
- 主配置损坏或缺失时，自动尝试从有效备份恢复，并在面板提示。损坏的数据留在 config.broken.json 供排查。

## 0.3.7（2026-11-26）

### 分组折叠动画与两阶段渲染优化

- **平滑折叠/展开**：点击分组标题逐行平滑展开或收起，支持在动画中途再次点击立刻反向；`TIMER_GROUP_FOLD` 间隔设为 10 ms，仅对真正被折叠线截断的格子做区域裁剪，并将绘制区域收窄到 `content_top` 以下。
- **阶段一 — 磨砂底板全尺寸缓存（`backdrop.rs`）**：为 `Backdrop` 增加全尺寸 32 位 top-down DIB 缓存（`scaled_dc` / `scaled_bitmap`）。`draw` 仅首帧执行 `HALFTONE StretchBlt`，后续全部走 1:1 `BitBlt`；`blend_into` 复用缓存，`free_caches()` 自动释放。
- **阶段二 — 图标与文字预乘图集缓存（`tile_cache.rs`）**：在磨砂与 `Dim` / `Off` 模式下将图标（经黑/白底差分恢复真实 alpha）与带阴影文字（纯白单次 `DrawTextW` 掩码合成）懒烘焙进单张 32 位预乘 DIB 图集，后续每项只需 1 次 `AlphaBlend`；`icons::replace` 与 `free_caches()` 自动释放。
- **2560×1440 @120dpi 默认磨砂模式实测对比**（`LITEFENCES_FOLD_TIMING=1`，8 次展开/折叠）：

| 阶段 | 帧数 | `interval_ms` | `worst_ms` | `paint_ms` | `backdrop_ms` | `items_ms` |
| --- | --- | --- | --- | --- | --- | --- |
| 优化前 | 5–6 | 36.51–38.57 | — | 35.59–38.09 | 14.75–16.49 | 19.62–21.11 |
| 一阶段（底板缓存） | 8–9 | — | — | — | 2.05–2.45 | 18.43–20.67 |
| 二阶段（+ 图集缓存） | 13–14 | 15.51–16.10（~62–64 fps） | 16.15–21.85 | 8.42–11.21 | 1.32–1.93 | 5.08–6.46 |

### 新增功能与快捷键

1. **唤出与热插拔异步刷新**：`overlay::show` 与 `WM_DEVICECHANGE` 触发后台可用性检测，结果通过 `WM_APP_REFRESH`（`WM_APP + 4`）回填主线程，避免断连网络盘或休眠设备阻塞打开速度。
2. **20 步多步撤销 / 重做栈**：`state.rs` 维护 `undo_stack` / `redo_stack`（上限 20 步），覆盖图标排序/移组/移除/改名/换图标、分组变动、自动归组规则、以及文件夹入口改名/排序/删除；支持 `Ctrl+Z` 与 `Ctrl+Y` / `Ctrl+Shift+Z`。
3. **搜索体验与快捷动作**：搜索键在 `Item` 上缓存并在重命名时失效；`config.json` 新增 `usage` 记录启动次数与最近使用时间，搜索同分时常用项自动靠前；图标右键与 `Ctrl+Shift+Enter` 支持以管理员身份运行（`icons::launch_as_admin`）；`Ctrl+C` 支持复制选中项路径（多选按行拼接）。
4. **一键全部折叠 / 全部展开**：顶部工具条右侧新增「全部折叠 / 全部展开」按钮，分组标题右键（非入口组）新增同款菜单项，全局快捷键支持 `Ctrl+Shift+C` / `Ctrl+Shift+E`。
5. **三档图标大小**：`settings.icon_density` 支持「紧凑（0.85） / 标准（1.0） / 偏大（1.22）」，托盘与设置菜单提供单选切换并立刻重排。
6. **配置导入 / 导出与热重载**：托盘与设置菜单新增「导出配置…」「导入配置…」，调用系统文件对话框读写 JSON；导入会校验并保留 `config.json.bak` 后热重载运行态。
7. **搜索后缀与分组筛选**：支持 `.pdf`、`.exe` 等点号开头的文件后缀筛选（精准 950 / 前缀 820 分），以及按分组名与分组拼音筛选整组全部图标（200–480 分）。
8. **自动归组规则**：普通非默认分组标题右键新增「自动归组规则…」（写入 `groups[].rules`），可用逗号或空格填写扩展名（如 `.pdf`）或关键字（如 `会议`）；保存后立刻整理未归组及「其它」组匹配项，后续扫描与拖入也会自动归类且不覆盖手动归组，支持撤销。
9. **文件夹入口刷新与子目录下钻**：`FolderPortal` 运行态记录 `current_dir`（不持久化），在入口内点击子目录可直接原地进入下一级浏览，标题栏显示相对子路径及右侧「← 上一级」按钮，非搜索态按 `Backspace` 可返回上一级，入口标题右键新增「刷新该入口」「返回上一级」「回到入口根目录」。

| 快捷键 | 作用 |
| --- | --- |
| `Ctrl+Alt+Space` | 唤出 / 收起面板 |
| `Ctrl+Alt+Q` | 退出 LiteFences |
| 字母 / 数字 | 唤出后直接搜索 |
| `Backspace` | 删除搜索字符；删空再按一次收起搜索；非搜索态下返回文件夹入口上一级 |
| `↑` `↓` `←` `→` | 在图标或搜索结果间移动 |
| `Enter` | 打开选中项 |
| `Ctrl+Shift+Enter` | 以管理员身份运行选中项 |
| `Tab` / `Shift+Tab` | 跳到下一个 / 上一个分组 |
| `Ctrl` 点选 / `Shift` 连选 | 多选图标 |
| `Ctrl+C` | 复制选中图标路径（支持多选） |
| `Ctrl+Shift+C` / `Ctrl+Shift+E` | 全部折叠 / 全部展开分组 |
| `Delete` | 从面板移除所选图标（不删源文件） |
| `Ctrl+Z` | 撤销最近改动（最多 20 步） |
| `Ctrl+Y` / `Ctrl+Shift+Z` | 重做 |
| `Esc` | 取消多选 / 清除搜索；再按一次收起 |

### 构建与验证

- `build.rs` 新增 `rc.exe` 不可用时自动回退至 `windres.exe -c 65001` 的版本与图标资源编译路径。
- `cargo build --release --features shell --offline`：零警告通过。
- `cargo test --release --features shell --offline --bin litefences-desktop`：55 项单元测试全部通过（含折叠动画曲线、图集缓存、20 步撤销重做、搜索权重与后缀/分组筛选、图标尺寸档位、自动归组规则、配置导入导出校验）。
- 正常桌面实测：`--self-test` 输出 `failures=0`，`LiteFences-0.3.7-x64.msi` 安装包经检验 `ProductVersion=0.3.7`。

## 0.3.8（2026-11-28）

### 工程拆分与多屏 / DPI 核查

- **拆分 `overlay.rs`**：将原 5,385 行单文件拆分为 `overlay/{mod,layout,render,menu,input}.rs` 五个职责子模块（窗口生命周期、布局与纯几何、绘制渲染、右键与操作菜单、消息循环与键盘/拖拽输入），并同步调整 `litefences_desktop.rs`。
- **负坐标副屏与混合 DPI 适配**：
  - `util.rs` 新增 `center_in_rect`、`clamp_point_in_rect`、`scale_i32`、`monitor_work_area_at`，确保副屏在主屏左侧或上方（`left < 0` 或 `top < 0`）时居中与菜单坐标夹紧不越界；
  - `backdrop.rs` 对负坐标桌面先 1:1 `BitBlt` 到临时位图再执行 `HALFTONE StretchBlt`，避免部分显卡驱动对负源坐标缩放偏移；
  - `overlay/mod.rs` 调整 `show_panel` 为就位、抓屏和预渲染后再显示，`reshow` 优先沿用原窗口显示器并在尺寸/DPI 变更时重算布局并重建磨砂底板；
  - `overlay/input.rs` `WM_DPICHANGED` 清空图集缓存并优先锁定全屏 `rcMonitor`；`text_input.rs` 与 `hotkey_dialog.rs` 按显示器真实 DPI 缩放并居中在 `rcWork`。
- **CI 校验补全**：`.github/workflows/ci.yml` 在 `Build (shell launcher)` 中加入 `RUSTFLAGS: "-D warnings"`，并将测试步设置为完整输出。

### 新增功能

1. **「最近常用」置顶栏**：复用 `config.usage`（次数 + 最近时间，排除离线项）在面板顶部呈现最多 8 个高频入口；支持方向键在栏位与网格首行间切换、左键直开与右键菜单、`settings.show_recent` 显隐开关及「清空最近常用记录」。
2. **分组色标区分**：`theme::GROUP_COLORS` 提供 6 色预设并持久化在 `groups[].color`，普通分组标题右侧可设为标题左侧色条圆点与内容区左边缘强调竖线，支持撤销。
3. **普通分组一键排序**：普通分组标题右键「组内排序」支持按名称、类型（扩展名）与常用频次排序（`app::sort_group_items`），接入 20 步撤销栈。
4. **空白区鼠标拉框多选**：在内容空白处按住拖动绘出主题色半透明选框实时圈选图标（`Ctrl` 累加），单击空白仍照旧收起面板。
5. **面板内恢复隐藏桌面图标与 `Ctrl+Enter`**：托盘与设置菜单新增「已隐藏的桌面图标」子菜单支持一键恢复单项或全部（接入撤销栈）；键盘选中项按 `Ctrl+Enter` 直接打开所在位置。
6. **全屏应用防误触开关与多屏唤出策略**：`settings.ignore_fullscreen` 默认开启，双击桌面或按热键唤出前检测前台是否全屏运行（排除桌面与任务栏窗口类）；`settings.monitor` 支持切换「跟随鼠标所在屏幕」或「固定在主屏」。

### 验证记录

- `RUSTFLAGS='-D warnings' cargo build --release --features shell --locked --offline`：零警告通过。
- `cargo test --release --features shell --locked --offline --bin litefences-desktop`：67 项单元测试全部通过（含新增负坐标副屏几何、混合 DPI 布局、色标查找与序列化、常用栏筛选/布局/导航、拉框命中、普通分组排序、多屏策略与全屏矩形检测）。

## 0.3.9（2026-12-01）

### 交互边界修复

1. **清除跨栏残留双焦点**：`overlay/input.rs` 在 `cycle_group`、`click_select`、普通左键点击和右键图标分支统一清除 `recent_selected`，避免常用栏与分组网格同时出现选中框。
2. **跨栏导航跳过折叠组**：`step_recent_nav` 新增 `first_visible` 参数，常用栏按 `↓` 进入网格时落到首个可见非空图标（全折叠时留在常用栏）。
3. **拉框多选边缘自动滚动**：`MarqueeState` 新增 `start_content` 内容坐标起点，拖动激活 `TIMER_AUTOSCROLL` 并在 `auto_scroll_tick` 与 `draw_marquee` 中同步更新选区与选框绘制；`hide_panel` 清理定时器。
4. **移除模式常用栏防穿透**：`WM_LBUTTONDOWN` 对 `in_recent_bar` 点击统一拦截返回，开启移除模式时不再穿透触发空白收起面板。

### 验证记录

- `RUSTFLAGS='-D warnings' cargo build --release --features shell --locked --offline`：零警告通过。
- `cargo test --release --features shell --locked --offline --bin litefences-desktop`：68 项单元测试全部通过（含更新的 `recent_nav_moves_between_strip_and_grid` 与新增 `marquee_scroll_keeps_content_anchor`）。
