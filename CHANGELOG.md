# 更新日志 (CHANGELOG)

所有版本均永久保存在 [GitHub Releases](https://github.com/l-Yohan/PopTrans/releases) 及对应 Git Tag 中，可随时回溯或下载历史便携版。

## [v3.2.6] - 2026-12-31

- 修复点击报错卡片「去配置」时设置抽屉横向滑入导致主窗口水平偏移卡死的问题
- 优化 Google 翻译接口域名误填本地代理地址与 HTTP 429 频率限制的报错提示

## [v3.2.5] - 2026-12-31

- 默认使用上下布局，支持一键切换左右对照并分别记住尺寸。原文填入后自动收起焦点高亮边框。「主题」中可设置默认跟随、屏幕居中或四角唤醒。Windows 框选截图改用原分辨率无损预览，按住空格可局部放大 3 倍。优化宽图识别、连续 OCR、翻译取消和速度排序，修复 AI 流式中文乱码、配置保存失败误报及 Windows 升级误删同目录文件的问题。改进 macOS 划词剪贴板恢复与截图权限提示。

## [v3.2.4] - 2026-12-31

- 修复 macOS 应用包缺少完整签名的问题，Apple Silicon 和 Intel 版均改用临时签名（ad hoc），未经 Apple 公证。新增 DMG 挂载、签名、版本和架构校验，在运行机支持的架构上进行启动测试。三个 Windows 包和两个 macOS 包齐备后再公开发版。

## [v3.2.3] - 2026-12-30

- 新增 WebView2 自动检查与一键下载/内置引导器静默安装修复（安装完成自动重启 PopTrans）；新增 GPU/透明合成异常自动降级为兼容软件渲染模式及设置页手动开关；新增应用内按需一键下载 PP-OCRv4 高精度离线 OCR（~20 MB，带进度与 SHA-256 校验）；新增压缩包临时目录运行温和提示；同步提供 3 个 Windows 便携包（标准绿色版 / 内置 WebView2 引导版 / 内置 WebView2 引导器+PP-OCRv4 增强 OCR 版）及 macOS 双架构 DMG

## [v3.2.2] - 2026-12-30

- 修复部分 Windows 环境下双击启动无响应、无托盘图标且进程残留的问题（前置 WebView2 检测与托盘注册、新增 12s 初始化超时看门狗与错误引导、优化冷启动首帧呈现与前台聚焦防误隐藏）；精简发布资产为默认 Windows 与 macOS 安装包，移除旧版 lite/full 兼容包

## [v3.2.1] - 2026-12-30

- 修复部分 Windows 用户更新后打不开的问题：不再删除 WinBob.exe 兼容跳转器并重新随包附带（兼容旧 WinBob 快捷方式与 v2.x 原地升级）
- 新增 Windows 启动自愈与友好报错引导：ebwebview 初始化失败自动回退 %LOCALAPPDATA%\PopTrans\EBWebView，缺少 WebView2 Runtime 时弹窗一键引导安装并写入 startup-error.log，彻底告别静默闪退
- 修复 macOS 编译报错（补全非 Windows 平台 is_foreground_system_flyout 占位实现），恢复 GitHub Actions 自动产出 macOS Apple Silicon / Intel .dmg
- 包含深色背景截图 OCR 反色增强与多语言 WinRT OCR 结果优选优化

## [v3.2.0] - 2026-12-30

- 全面重构为 Rust + Tauri 2 跨平台原生架构（支持 Windows + macOS），安装包体积由 110 MB 锐减至约 3 MB，彻底告别百兆 Electron
- 优化截图 OCR 识别精度（WinRT 3x 放大锐化预处理 + 可选 data/rapidocr PP-OCRv4 后台常驻预热）与浮窗焦点稳定性（免疫 Win+V 剪贴板/输入法浮层及设置抽屉模态锁）
- 翻译框默认取消粗体，新增字号/字重/行距/字体实时可调与无边框窗口 8 向自由拉伸（自动记住尺寸）
- 新增全局热键冲突检测与多处醒目提示（主窗口横幅、底部热键栏、设置中心全局热键页「重新检测」与系统托盘菜单/悬停提示）
- 提供旧版 Lite 与旧版 Electron Full 应用内一键无缝原地升级兼容包，自动保留 data 配置/历史、迁移旧版 PP-OCRv4 并清理旧版残留运行库

## [v3.1.0] - 2026-12-30

- 修复 Lite 轻量版空白窗口与稳定性问题：WebView2 显式绕过 app.poptrans.local 代理并支持 app.poptrans.local -> file:/// -> NavigateToString 三级回退，过滤 OperationCanceled 防连环误报且冷启动超时放宽至 5s，补充剪贴板原生兜底
- 优化 Win10 渲染与故障自愈：移除 Opacity=0 / 透明交换链与过早 SetWindowRgn 冲突，统一热键/托盘预热判断，支持 userdata 异常重建控件并回退 LocalAppData、GPU/Browser 进程崩溃自动切 --disable-gpu 软渲染重建及 lite-error.log 错误日志
- 全新多尺寸品牌图标与 EXE 内嵌图标（assets/poptrans.ico + set-exe-icon.ps1），Full/Lite 双版内置全部 12 个翻译引擎 API Key 配置引导教程，并修复老版 Win10 TLS 1.2 兼容与附带 PopTrans.exe.config

## [v3.0.1] - 2026-12-30

- 修复旧版 WinBob（v2.3.x / v2.4.0 Lite & Full）应用内一键升级至 PopTrans 时提示「未找到 WinBob.exe」的问题：内置约 13 KB 的 WinBob.exe 兼容跳转启动器，自动无感拉起 PopTrans.exe 并透传全部启动参数与旧桌面快捷方式
- 修复 Full 独立版从旧版 WinBob 升级后开机自启注册表项（WinBob -> PopTrans）路径匹配迁移逻辑

## [v3.0.0] - 2026-12-30

- 品牌全面升级：项目、软件、插件文案、可执行文件与 GitHub 仓库统一更名为 PopTrans（PopTrans.exe / PopTransHelper.exe / l-Yohan/PopTrans）
- 内置开机自启旧版 WinBob 注册表项自动迁移清理及环境变量兼容回退，确保老用户平滑过渡
- 同步包含 18 套精选主题、精简设置图标标题栏、Win10/Win11 无瑕疵圆角边框及 Lite 版完整 12 引擎 AppKey 自定义配置

## [v2.4.0] - 2026-12-30

- 新增 11 套精选现代主题（暖纸书卷/原生白瓷/线性暗墨/松林护眼/拿铁摩卡/北欧蓝灰/瑞士报刊/雾感灰紫/青花素瓷/极黑 OLED/东京暮色），主题设置页全新分组与微缩窗口预览
- 修复 Lite 轻量版在 Win10/Win11 下的窗口圆角裁切与边缘瑕疵（Win10 改用 DPI 自适应 8px 柔和圆角 + 原生阴影，匹配 CSS 1px 细边框与动态主题底色，彻底消除左上角 Logo 裁切与深色主题漏白边）
- 精简顶部标题栏：将「热键」「插件」合并为单个设置齿轮图标；新增译文复制对勾动效、空态快捷指引、输入字数统计及点击插件卡片展开配置等体验优化

## [v2.3.3] - 2026-12-30

- 修复 Lite 轻量版 WebView2 后台线程跨线程访问 CoreWebView2 导致 RPC（初始化、插件列表加载、AppKey 保存与测试、翻译与更新）无响应的问题，全面恢复 12 个内置引擎 AppKey 自定义配置
- 优化插件 AppKey 保存状态校验与错误提示，完善 Lite 版设置中心插件说明文案

## [v2.3.2] - 2026-12-29

- 修复发版脚本正则替换 ${1} 后紧跟版本号数字导致 public/index.html 内联脚本语法异常的问题（并在发版流程内新增 JS 语法自动校验，杜绝同类问题）
- 同步更新「纯白极简」柔和浅蓝聚焦态、非阻塞 app:bootstrap 及 Lite 版 WinBob.exe 真实文件版本信息（2.3.2.0）

## [v2.3.1] - 2026-12-29

- 新增第 7 套「纯白极简」主题：纯净白底 + 微冷灰画布托底 + 清晰分区边界线 + 译文卡片头/体分层，输入框聚焦与交互态采用柔和浅蓝（告别生硬黑框）
- 修复初始化阻塞导致界面短暂显示默认 v2.0.0 的问题：app:bootstrap 改为即时非阻塞返回，并清理 index.html / package-lock.json 中残留的 2.0.0 默认版本号
- 为 Lite 版 WinBob.exe 嵌入真实 AssemblyVersion / FileVersion 元数据，Windows 文件属性中可准确显示 2.3.1.0；release-version.ps1 发版时自动同步全部版本引用

## [v2.3.0] - 2026-12-29

- 新增应用内自动检查更新与一键原地更新（Full / Lite 双版本同步支持）：启动 6s 后及每 6 小时静默检测 GitHub Releases 新版本（支持自动继承系统代理与 API 限流回退）
- 主界面新增非侵入式更新提示横幅、插件按钮与设置页红点提醒及实时下载进度条，支持托盘菜单与「扩展 / 版本」页一键更新，并自动保留 data/ 配置、历史记录与 custom-plugins/ 外部插件
- 设置中心「主题与常规」新增「自动检查更新」开关，更新完成后自动重启并提示新版本号
- Full 与 Lite 版下载更新时支持 SHA-256 校验，确保更新包完整安全；release-version.ps1 支持自动读取 Windows 系统代理

## [v2.2.0] - 2026-12-29

- 修复并重构 Windows 开机自启：统一注册表 Run\WinBob 与 --autostart 静默驻留托盘，支持写入校验、任务管理器禁用状态识别、旧残留迁移清理与路径自愈；设置中心「主题与常规」新增与托盘双向同步开关（Full / Lite 双版同步）
- Full 独立全量版内置 PP-OCRv4 (RapidOCR) 高精度离线 OCR 守护进程与智能保活，打包自动随附模型，解压即用
- 新增第 6 套「液态玻璃」无阴影折射主题，升级零闪烁原子渲染弹出与截图窗口复用，划词/截图响应更流畅
- 新增仓库发版规则 GEMINI.md，规范每次远程推送均同步发布下载即用的 Full / Lite 双版本便携包

## [v2.1.0] - 2026-12-24

- 新增极致轻量版（WinBob-v2.1.0-win-x64-lite.zip，仅 ~319 KB！）：采用原生 C# + 系统自带 Edge WebView2 单进程内核，内存直降至 ~60 MB，100% 保留液态玻璃 UI、5 套主题、译文排序、12 个内置引擎、Alt+1 划词与 14ms 原生离线截图 OCR。
- 同步提供精简独立全量版（WinBob-v2.1.0-win-x64-full.zip）：剔除 Electron 冗余文件进一步瘦身，完全不依赖 WebView2 且支持外部 JS 插件热加载。
- 同一 Release 下双包并存，按需自由选择下载，data/config.json 配置 100% 互通，且历史版本 v2.0.0 / v2.0.1 均完整保留。

## [v2.0.1] - 2026-12-24

- 软件内置版本号显示：设置中心标题栏、扩展/版本页及系统托盘菜单均实时展示当前版本号，支持一键直达 GitHub Releases 查看全部历史版本与下载更新。
- 新增版本迭代保留体系：新增 CHANGELOG.md 与一键发布脚本 scripts/release-version.ps1，每次迭代自动打独立 Git Tag、保留本地及 GitHub 全部历史版本便携包（绝不覆盖旧版）。

## [v2.0.0] - 2026-12-24

### 初始正式版发布
- **液态水滴玻璃 UI**：内置 5 套零卡顿视觉主题（液态极光 / 落日樱霞 / 翡翠冰川 / 暗夜黑曜 / 赛博霓虹）、自定义玻璃语言下拉框、紧凑高对比原文与加粗译文排版。
- **全局极速划词 (`Alt + 1`)**：0% CPU 常驻原生 C# 守护进程，自动抑制 Chrome / Edge 的 Alt 菜单栏焦点劫持，单帧无闪烁跟手弹出，失焦/点击外部自动隐藏。
- **毫秒级原生离线截图 OCR (`Alt + 2`)**：内置预热 `Windows.Media.Ocr.OcrEngine` + 内存直裁（~35ms 识别），松手弹窗即已完成填入并并行翻译；同时支持 AI 视觉大模型 OCR 与 `Ctrl + V` 粘贴图片。
- **12+ Bob 同款翻译插件 & 自由排序**：内置有道/牛津词典、微软 Bing、Google、小牛翻译、AI 大模型（DeepSeek / OpenAI / 通义 / 智谱 / Kimi / Ollama）、彩云、腾讯、火山、阿里云、DeepL、百度、有道智云，支持外部插件热加载；译文卡片支持直接拖拽 / `↑↓` 排序及「手动序 / 速度序」切换。
- **Windows 绿色便携版**：无需安装 Node.js，解压双击 `WinBob.exe` 即用，支持系统托盘右键一键开机自启。
