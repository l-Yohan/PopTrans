# PopTrans 仓库协作与推送发版规则

## 推送即发版（下载即用）硬性规则

1. **禁止仅推源码冒充完整发布**：
   - 本仓库通过 `.gitignore` 排除了 `dist/`、`node_modules/`、`bin/`、`data/`。普通 `git push` 只包含源码，另一台电脑 `git clone` 后无法直接双击运行。
   - **每次向远程仓库推送更新时，必须同步构建可直接运行的 Windows 绿色便携包（`Full` 独立全量版 + `Lite` 轻量版）并发布到 GitHub Release**，确保其他电脑从 **[Releases](https://github.com/l-Yohan/PopTrans/releases/latest)** 下载解压后，**双击 `PopTrans.exe` 即可直接使用**。

2. **统一发版流程**：
   - 使用 [release-version.ps1](scripts/release-version.ps1) 执行一键发版：
     ```powershell
     powershell -NoProfile -ExecutionPolicy Bypass -File scripts/release-version.ps1 -Version <新SemVer版本号> -Summary "<本次更新摘要>"
     ```
   - 每次发版必须完成以下步骤：
     1. 递增 `package.json` 版本号并追加更新说明到 `CHANGELOG.md`；
     2. 构建最新的双版本便携包：
        - `Lite` 轻量版（`PopTrans-v<版本号>-win-x64-lite.zip`）：原生 C# + 系统 Edge WebView2；
        - `Full` 独立全量版（`PopTrans-v<版本号>-win-x64-full.zip`）：精简 Electron + `bin/PopTransHelper.exe` + `bin/rapidocr/`（PP-OCRv4 高精度离线 OCR）；
     3. **隐私与安全校验**：严禁将 `data/`（API Key、翻译历史、浏览器缓存等）纳入 Git 暂存区或打包进任何发布 `.zip`；
     4. 提交信息遵循 Conventional Commits 规范（例如 `chore: release v<版本号>`）；
     5. 推送 `main` 分支与独立不可变的 Git Tag `v<版本号>`，创建对应 GitHub Release 并上传 `Lite` + `Full` 两个 `.zip`（保留全部历史版本，绝不覆盖旧版）；
     6. 发版完成后，如需同步本机正在运行的桌面端，将新版 `Full` 解压覆盖到 `dist/PopTrans/`（**务必保留其中的 `data/` 与 `resources/app/assets/poptrans.ico`**），再启动 `dist/PopTrans/PopTrans.exe --autostart`。

3. **例外情况**：
   - 仅当用户明确指示「只推源码 / 临时开发分支，不发 Release」时，才允许仅执行普通 `git push`，且仍必须确保不提交 `data/`、`dist/`、`bin/`。
