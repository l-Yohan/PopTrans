# PopTrans — 跨平台极速划词 & 截图 OCR 翻译器 (Rust + Tauri 2)

专为 **Windows / macOS** 打造的轻量、高性能、高颜值桌面划词与离线截图 OCR 翻译软件。

> 基于 **Rust + Tauri 2** 构建，复用系统原生 WebView（Windows Edge WebView2 / macOS WKWebView）：
> - **极致轻量**：彻底告别 ~110 MB Electron 内核，单文件绿色便携、压缩包仅数 MB、低内存、启动飞快。
> - **跨平台原生**：Windows 使用 WinRT 离线 OCR + Win32 原生全局划词；macOS 使用 Apple Vision 离线 OCR + 原生 `screencapture` 截图。
> - **配置 100% 兼容**：绿色便携保存于同目录 `data/config.json` 与 `data/history.json`。
> - **可选 PP-OCRv4**：如需高精度离线模型，按需将 `RapidOCR-json(.exe)` 与 `models/` 放入 `data/rapidocr/` 即可自动启用，不占用安装包体积。

---

## 核心特性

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
   - **Windows 绿色版（约 3 MB）**：`PopTrans-v3.2.3-win-x64.zip` — 正常 Win10/11 推荐，缺 WebView2 时自动联网安装，支持应用内按需一键下载 PP-OCRv4 高精度 OCR（约 20 MB）。
   - **Windows 引导版（约 5 MB）**：`PopTrans-v3.2.3-win-x64-auto-webview2.zip` — 内置微软官方 WebView2 引导器，适合旧版/LTSC/精简版系统直接拉起安装。
   - **Windows 增强 OCR 版（约 24 MB）**：`PopTrans-v3.2.3-win-x64-ocr.zip` — 内置 WebView2 引导器 + PP-OCRv4 离线模型，解压即享高精度离线识字。
   - **macOS**：`PopTrans-v3.2.3-macos-aarch64.dmg`（Apple Silicon）/ `PopTrans-v3.2.3-macos-x64.dmg`（Intel），由 GitHub Actions 自动构建。
2. Windows 解压到固定目录后双击 `PopTrans.exe` 即可使用（配置保存在同目录 `data/` 下）。如遇老显卡/虚拟机/RDP 黑屏或透明异常，程序会自动降级为兼容软件渲染模式。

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

macOS 构建：推送 `v*` 标签由 `.github/workflows/build.yml` 自动构建 Apple Silicon / Intel `.dmg`，或在 Mac 本地执行：

```bash
cargo tauri build --config src-tauri/tauri.macos.conf.json
```
