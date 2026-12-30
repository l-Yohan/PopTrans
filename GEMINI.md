# PopTrans 仓库协作与推送发版规则

## 架构说明（Rust + Tauri 2 跨平台轻量版）

- PopTrans 已迁移为 **Rust + Tauri 2** 单体架构（复用 Windows Edge WebView2 / macOS WKWebView），彻底取代旧版百兆 Electron 壳子。
- 前端直接使用 `public/index.html` + `public/tauri-bridge.js` + `public/snip.html`。
- Windows 与 macOS 双端共享一套 Rust 后端（`src-tauri/src/`），内置全部 12 个主流翻译引擎与系统原生离线 OCR（Windows WinRT OCR / macOS Vision OCR）；可选 PP-OCRv4（RapidOCR）不打入发布包，用户按需放入 `data/rapidocr/` 即可自动启用。

## 推送即发版（下载即用）硬性规则

1. **禁止仅推源码冒充完整发布**：
   - 每次向远程仓库推送更新时，必须同步构建可直接运行的 Windows 绿色便携包 `PopTrans-v<版本号>-win-x64.zip` 并发布到 GitHub Release（同时推送 tag 触发 `.github/workflows/build.yml` 自动构建 macOS `.dmg`）。
2. **统一发版流程**：
   - 使用 [release-version.ps1](scripts/release-version.ps1) 执行一键发版：
     ```powershell
     powershell -NoProfile -ExecutionPolicy Bypass -File scripts/release-version.ps1 -Version <新SemVer版本号> -Summary "<本次更新摘要>"
     ```
   - 严禁将 `data/`（API Key、翻译历史、浏览器缓存等）或 `src-tauri/target/` 纳入 Git 暂存区或发布压缩包。
   - 提交信息遵循 Conventional Commits 规范。
3. **本机桌面端同步规则**：
   - 发版或本地重新构建后，停止 `dist/PopTrans/` 下正在运行的旧进程，将最新 `PopTrans.exe` 覆盖至 `dist/PopTrans/`（**严格保留**其中的 `data/` 与 `custom-plugins/`），确保：
     - `%USERPROFILE%\Desktop\PopTrans.lnk` 指向 `dist/PopTrans/PopTrans.exe`；
     - `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\PopTrans` 指向 `"<仓库路径>\dist\PopTrans\PopTrans.exe" --autostart`；
     - 重启 `dist/PopTrans/PopTrans.exe --autostart` 并验证运行状态。
4. **例外情况**：
   - 仅当用户明确指示「只推源码 / 临时开发分支，不发 Release」时，才允许仅执行普通 `git push`。
