# PopTrans — 跨平台极速划词 & 截图 OCR 翻译器 (Rust + Tauri 2)

专为 **Windows / macOS** 打造的轻量、高性能、高颜值桌面划词与离线截图 OCR 翻译软件。

> 基于 **Rust + Tauri 2** 构建，复用系统原生 WebView（Windows Edge WebView2 / macOS WKWebView）：
> - **极致轻量**：彻底告别 ~110 MB Electron 内核，单文件绿色便携、压缩包仅数 MB、低内存、启动飞快。
> - **跨平台原生**：Windows 使用 WinRT 离线 OCR + Win32 原生全局划词；macOS 使用 Apple Vision 离线 OCR + 原生 `screencapture` 截图。
> - **配置 100% 兼容**：绿色便携保存于同目录 `data/config.json` 与 `data/history.json`。
> - **可选 PP-OCRv4**：如需高精度离线模型，按需将 `RapidOCR-json(.exe)` 与 `models/` 放入 `data/rapidocr/` 即可自动启用，不占用安装包体积。

---

## 核心特性

- **翻译布局与唤醒位置**：默认上下布局，点击顶部布局按钮可切换为左右对照。两种布局分别记住窗口尺寸。在「主题」中可设置默认跟随、居中或屏幕四角，按鼠标所在屏幕定位。
- **Windows 高清框选**：按 `Alt + 2` 后以原始分辨率显示截图，按住空格键可局部放大 3 倍。松开空格恢复，按 `Esc` 取消截图。
- **极速全局划词翻译（`Alt + 1`）**：Windows 原生 Win32 `SendInput` + Alt 菜单抑制防劫持，macOS 原生 AppleScript `Cmd+C` 取词，自动备份还原剪贴板。
- **原生离线截图 OCR（`Alt + 2`）**：内置 Windows WinRT OCR / macOS Vision OCR（零额外体积），支持切换 **AI 视觉大模型 OCR** 与 `Ctrl + V` 粘贴图片识别，检测到 `data/rapidocr/` 时自动升级为 PP-OCRv4。
- **12 个内置翻译引擎并行对照 & 自由排序**：
  - **免 Key 开箱即用**：有道/牛津词典（音标、例句、发音）、微软 Bing 翻译、Google 翻译
  - **填 AppKey 扩展**：AI 语境大模型（DeepSeek / OpenAI / 通义千问 / 智谱 / Kimi / 硅基流动 / Gemini / 本地 Ollama，支持 SSE 流式输出）、小牛翻译、彩云小译、腾讯翻译君、火山翻译、阿里云翻译、DeepL / DeepLX、百度翻译、有道智云
- **18 套精选主题 & 零闪烁界面**：复用完整前端界面，内置 11 套现代极简主题 + 7 套经典玻璃主题，防抖自动翻译 + LRU 缓存 + 单实例锁 + 开机静默自启。

---

## 默认快捷键（支持界面内自定义录制）

| 快捷键 | 功能 | 范围 |
| --- | --- | --- |
| `Alt + 1` | 全局划词翻译 | 系统全局 |
| `Alt + 2` | 全局框选截图 OCR 翻译 | 系统全局 |
| `Alt + A` | 全局唤出 / 隐藏翻译浮窗 | 系统全局 |
| `Alt + C` | 复制首条译文 | 窗口内 |
| `Alt + X` | 互换源语言 / 目标语言 | 窗口内 |
| `Alt + M` | 智能合并换行（去除 PDF 断行） | 窗口内 |
| `Alt + P` | 开关设置中心 | 窗口内 |
| `Esc` | 隐藏浮窗到系统托盘 | 窗口内 |

---

## 下载与使用

**系统要求**：Windows 10 / 11（64 位）或 macOS 10.15+。不内置百兆级固定版 WebView2 运行时；如电脑缺失或损坏 WebView2，启动时会自动提示并一键安装/修复微软官方运行时。

1. 前往 **[Releases 页面](https://github.com/l-Yohan/PopTrans/releases/latest)** 按需选择：
   - **Windows 绿色版（约 3 MB）**：`PopTrans-v3.2.6-win-x64.zip` — 正常 Win10/11 推荐，缺 WebView2 时自动联网安装，支持应用内按需一键下载 PP-OCRv4 高精度 OCR（约 20 MB）。
   - **Windows 引导版（约 5 MB）**：`PopTrans-v3.2.6-win-x64-auto-webview2.zip` — 内置微软官方 WebView2 引导器，适合旧版/LTSC/精简版系统直接拉起安装。
   - **Windows 增强 OCR 版（约 24 MB）**：`PopTrans-v3.2.6-win-x64-ocr.zip` — 内置 WebView2 引导器 + PP-OCRv4 离线模型，解压即享高精度离线识字。
   - **macOS**：`PopTrans-v3.2.6-macos-aarch64.dmg`（Apple Silicon）/ `PopTrans-v3.2.6-macos-x64.dmg`（Intel），由 GitHub Actions 自动构建。
2. Windows 解压到固定目录后双击 `PopTrans.exe` 即可使用（配置保存在同目录 `data/` 下）。如遇老显卡/虚拟机/RDP 黑屏或透明异常，程序会自动降级为兼容软件渲染模式。
3. Mac 打开对应芯片的 DMG，将 PopTrans 拖到「应用程序」后再启动。当前使用临时签名（ad hoc），未经 Apple 公证。可在终端输入 `shasum -a 256 `，将 DMG 拖入终端并回车，与发布页对应文件的 SHA-256 核对。如果仅提示无法验证开发者，确认来源可信且校验一致后，可按 [Apple 的说明](https://support.apple.com/zh-cn/102445) 在「系统设置 → 隐私与安全性」中选择「仍要打开」。如提示已损坏或校验不符，请停止安装并反馈版本、芯片和系统信息。

---

## 本地开发与构建

环境要求：Rust stable（Windows 需 MSVC build tools 与系统 Edge WebView2；macOS 需 Xcode Command Line Tools）。

```powershell
# 开发运行
cargo run --manifest-path src-tauri/Cargo.toml

# 运行单元测试
cargo test --manifest-path src-tauri/Cargo.toml

# 构建 Windows 绿色便携版（输出 dist/PopTrans-v<版本>-win-x64.zip）
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/build-tauri.ps1
```

发版时运行 `scripts/release-version.ps1`，脚本推送版本标签并创建含三个 Windows 包的草稿。GitHub Actions 在同一台 Mac 上构建两个架构的 DMG，挂载并检查应用签名、版本和架构，在运行机支持的架构上试启动。五个包齐全后自动发布。若运行机不可用，可在 Actions 选择对应标签和其他 macOS 运行机，勾选发布选项重试。

在 Mac 本地构建当前架构的应用：

```bash
cargo tauri build --config src-tauri/tauri.macos.conf.json
```

从当前源码构建的 macOS 版默认静默驻留顶部菜单栏，不在 Dock 中显示图标。左键点击菜单栏 PopTrans 图标可唤出或隐藏翻译窗口，右键可查看快捷操作、检查更新与退出；全局快捷键保持不变。若菜单栏图标初始化失败，则恢复普通应用模式并显示主窗口。Windows 版启动与任务栏行为不变。

也可以直接构建当前 Mac 架构并安装本地版本（无需发布到 GitHub）：

```bash
bash scripts/build-install-macos.sh --install
```

该脚本需要 Rust/Cargo、Node.js/npm 和 Xcode Command Line Tools。它将校验签名、版本、架构及菜单栏模式，保存本地 DMG 至 `dist/local-macos/`，备份已安装的 `/Applications/PopTrans.app` 后替换。原有下载文件、用户配置与翻译历史不会被删除。省略 `--install` 时仅构建并校验，不替换应用。
