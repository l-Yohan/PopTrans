# PopTrans — Windows 极速划词 & 截图 OCR 翻译器

专为 Windows 打造的轻量、高性能、高颜值桌面划词与离线截图 OCR 翻译软件。

> **双版本免安装绿色便携包**：前往右侧 **[Releases](https://github.com/l-Yohan/PopTrans/releases/latest)** 按需自选，下载解压后**双击 `PopTrans.exe` 即可直接使用**：
> - **极致轻量版（推荐，~0.3 MB）**：`PopTrans-v3.0.0-win-x64-lite.zip` — 原生 C# + 系统自带 WebView2，单进程、极低内存、秒下即用（Win11 / 常规 Win10 推荐）；
> - **独立全量版（精简 Electron，~110 MB）**：`PopTrans-v3.0.0-win-x64-full.zip` — 完全自带内核不依赖 WebView2 + 内置 PP-OCRv4 高精度离线 OCR + 支持外部 JS 自定义插件热加载。
> 两版界面（18 套精选主题）、快捷键、12 个内置翻译引擎、开机静默自启及 `data/config.json` 配置 **100% 互通**。

---

## 核心特性

- **极速全局划词翻译（`Alt + 1`）**：常驻 0% CPU 原生 C# 守护进程，毫秒级抑制 Chrome/Edge 的 Alt 菜单焦点劫持，网页与任意桌面软件均可一键划词、跟手弹出、失焦/点外部自动关闭。
- **毫秒级原生离线截图 OCR（`Alt + 2`）**：内置预热 `Windows.Media.Ocr.OcrEngine`（Full 版额外内置 PP-OCRv4 高精度离线引擎），全屏框选松手后在内存中直接裁剪识别，弹窗出现即已完成填入并并行翻译；同时支持切换 **AI 视觉大模型 OCR** 与 `Ctrl + V` 粘贴图片识别。
- **12+ 翻译引擎并行对照 & 自由排序**：
  - **免 Key 开箱即用**：有道/牛津词典（音标、例句、发音）、微软 Bing 翻译、Google 翻译
  - **填 AppKey 扩展**：小牛翻译（NiuTrans）、AI 语境大模型（DeepSeek / OpenAI / 通义千问 / 智谱 / Kimi / 硅基流动 / Gemini / 本地 Ollama，支持流式输出与标准/学术/口语风格）、彩云小译、腾讯翻译君、火山翻译、阿里云翻译、DeepL / DeepLX、百度翻译、有道智云
  - **译文结果自由排序**：支持在译文卡片直接拖拽标题栏或点 `↑ ↓` 排序，也支持一键切换 **「自定义顺序 / 速度优先」**，自动持久化记住。
  - **外部插件热加载**：支持向 `custom-plugins/` 放入自定义 JS 插件免重启扩展。
- **18 套精选主题 & 零卡顿性能**：
  - 内置 11 套现代极简主题（暖纸书卷、原生白瓷、线性暗墨、松林护眼、拿铁摩卡、北欧蓝灰、瑞士报刊、雾感灰紫、青花素瓷、极黑 OLED、东京暮色）+ 7 套经典玻璃主题，支持微缩窗口实时预览与零闪烁原子渲染弹出
  - 输入防抖自动翻译 + 100 条 LRU 内存缓存 0ms 秒出 + 单实例锁 + **开机静默驻留托盘自启**（设置中心与托盘菜单双向同步，支持旧版 WinBob 启动项自动迁移）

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

## 其他电脑快速下载使用

1. 打开 **[Releases 页面](https://github.com/l-Yohan/PopTrans/releases/latest)**，下载 `PopTrans-v3.0.0-win-x64-full.zip`（含 PP-OCRv4 高精度离线 OCR）或 `PopTrans-v3.0.0-win-x64-lite.zip`（极致轻量）。
2. 解压到任意文件夹（例如 `D:\PopTrans`）。
3. 双击 **`PopTrans.exe`** 启动：
   - 所有配置、历史与缓存自动保存在同目录 `data/` 下，不污染系统盘；
   - 点击右上角设置图标可配置小牛翻译、DeepSeek 等 API Key（付费 Key 不会随发布包公开）；
   - 在设置中心「主题与常规」或右键点击任务栏托盘图标，可一键开启「开机自动启动（静默驻留托盘）」。

---

## 源码开发与自行打包

环境要求：Windows 10 / 11、Node.js 16+（`.NET Framework 4.x` 为 Windows 自带，用于编译 `PopTransHelper.exe`）。

```powershell
git clone https://github.com/l-Yohan/PopTrans.git
cd PopTrans
npm install
npm run build:helper
npm start
```

打包绿色便携版 ZIP：

```powershell
npm run build:lite
npm run build:portable
```

产物将输出至 `dist/PopTrans-v<版本号>-win-x64-lite.zip` 与 `dist/PopTrans-v<版本号>-win-x64-full.zip`。

---

## 推送即发版规则与版本管理（每版永久保留）

本项目约定（详见 [GEMINI.md](./GEMINI.md)）：**每次推送远程更新时，都必须同步构建并发布可直接运行的 `Lite` + `Full` 双版本便携包到 GitHub Releases**，确保其他电脑下载解压后双击 `PopTrans.exe` 即可直接使用。

每次版本迭代都会自动：
1. 递增 `package.json` 版本号并写入 [CHANGELOG.md](./CHANGELOG.md)；
2. 打包全新的版本化 `Lite` 与 `Full` 便携包（保留本地所有历史版本压缩包，自动校验不含 `data/` 隐私文件）；
3. 创建不可变的 Git Tag（如 `v3.0.0`）并推送至 GitHub；
4. 发布独立的 GitHub Release，**不会覆盖旧版本**，历史版本均可随时在 [Releases](https://github.com/l-Yohan/PopTrans/releases) 回溯下载。

一键发布新版本示例：

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/release-version.ps1 -Version 3.0.1 -Summary "优化划词速度与新增翻译插件"
```
