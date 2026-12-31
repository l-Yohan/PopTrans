param(
  [Parameter(Mandatory = $true)]
  [string]$Version,
  [Parameter(Mandatory = $true)]
  [string]$Summary
)

$ErrorActionPreference = 'Stop'

if ($Version -notmatch '^\d+\.\d+\.\d+$') {
  throw "Invalid version format '$Version'. Use SemVer like 3.2.0."
}

$RootDir = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$Tag = "v$Version"
$GhExe = 'F:\VSCode-Worktree-Merge\tools\gh_2.108.0\bin\gh.exe'
if (-not (Test-Path $GhExe)) {
  $cmd = Get-Command gh -ErrorAction SilentlyContinue
  if ($cmd) { $GhExe = $cmd.Source } else { throw "GitHub CLI (gh) not found." }
}

Set-Location $RootDir

$GitProxyArgs = @('-c', 'http.sslBackend=schannel', '-c', 'http.version=HTTP/1.1', '-c', 'http.postBuffer=524288000')
if (-not $env:HTTPS_PROXY -and -not $env:HTTP_PROXY) {
  try {
    $ie = Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Internet Settings' -ErrorAction SilentlyContinue
    if ($ie -and $ie.ProxyEnable -eq 1 -and -not [string]::IsNullOrWhiteSpace($ie.ProxyServer)) {
      $ps = $ie.ProxyServer.Trim()
      if ($ps -notmatch '^https?://') { $ps = "http://$ps" }
      $env:HTTP_PROXY = $ps
      $env:HTTPS_PROXY = $ps
      $env:ALL_PROXY = $ps
      $GitProxyArgs += @('-c', "http.proxy=$ps", '-c', "https.proxy=$ps")
      Write-Host "[Proxy] Using Windows system proxy: $ps"
    }
  } catch {}
} else {
  $ps = if ($env:HTTPS_PROXY) { $env:HTTPS_PROXY } else { $env:HTTP_PROXY }
  $GitProxyArgs += @('-c', "http.proxy=$ps", '-c', "https.proxy=$ps")
}

$existingTag = git tag -l $Tag
if ($existingTag) {
  throw "Tag $Tag already exists! Every version is preserved — pick a newer version number."
}

Write-Host "[1/6] Updating version strings -> $Version ..."
$Utf8NoBom = New-Object System.Text.UTF8Encoding($false)

$PkgPath = Join-Path $RootDir 'package.json'
$PkgRaw = Get-Content $PkgPath -Raw -Encoding UTF8
$PkgRaw = [regex]::Replace($PkgRaw, '("version"\s*:\s*)"[^"]+"', "`${1}`"$Version`"", 1)
[System.IO.File]::WriteAllText($PkgPath, $PkgRaw, $Utf8NoBom)

$CargoPath = Join-Path $RootDir 'src-tauri\Cargo.toml'
if (Test-Path $CargoPath) {
  $CargoRaw = Get-Content $CargoPath -Raw -Encoding UTF8
  $CargoRaw = [regex]::Replace($CargoRaw, '(?m)^version\s*=\s*"[^"]+"', "version = `"$Version`"", 1)
  [System.IO.File]::WriteAllText($CargoPath, $CargoRaw, $Utf8NoBom)
}

$TauriConfPath = Join-Path $RootDir 'src-tauri\tauri.conf.json'
if (Test-Path $TauriConfPath) {
  $TcRaw = Get-Content $TauriConfPath -Raw -Encoding UTF8
  $TcRaw = [regex]::Replace($TcRaw, '("version"\s*:\s*)"[^"]+"', "`${1}`"$Version`"", 1)
  [System.IO.File]::WriteAllText($TauriConfPath, $TcRaw, $Utf8NoBom)
}

$IndexPath = Join-Path $RootDir 'public\index.html'
if (Test-Path $IndexPath) {
  $IdxRaw = Get-Content $IndexPath -Raw -Encoding UTF8
  $IdxRaw = [regex]::Replace($IdxRaw, '(id="appVersionBadge">)v[^<]+(</span>)', "`${1}v$Version`${2}", 1)
  $IdxRaw = [regex]::Replace($IdxRaw, "(let appVersion\s*=\s*')[^']+(';)", "`${1}$Version`${2}", 1)
  [System.IO.File]::WriteAllText($IndexPath, $IdxRaw, $Utf8NoBom)
  if (Get-Command node -ErrorAction SilentlyContinue) {
    node -e "const fs=require('fs'),vm=require('vm');const html=fs.readFileSync(process.argv[1],'utf8');const m=html.match(/<script>([\s\S]*?)<\/script>/);if(!m)throw new Error('no script');new vm.Script(m[1],{filename:'index.html'});" $IndexPath
    if ($LASTEXITCODE -ne 0) { throw "public/index.html inline script syntax check failed!" }
  }
}

$ReadmePath = Join-Path $RootDir 'README.md'
if (Test-Path $ReadmePath) {
  $ReadmeRaw = Get-Content $ReadmePath -Raw -Encoding UTF8
  $ReadmeRaw = [regex]::Replace($ReadmeRaw, 'PopTrans-v\d+\.\d+\.\d+(-win-x64(?:-auto-webview2|-ocr)?\.zip|-macos-(?:aarch64|x64)\.dmg)', "PopTrans-v$Version`$1")
  [System.IO.File]::WriteAllText($ReadmePath, $ReadmeRaw, $Utf8NoBom)
}

Write-Host "[2/6] Prepending $Tag entry to CHANGELOG.md ..."
$ChangelogPath = Join-Path $RootDir 'CHANGELOG.md'
$Today = (Get-Date).ToString('yyyy-MM-dd')
$EntryLines = ($Summary -split '\r?\n' | ForEach-Object { $_.Trim() } | Where-Object { $_ }) | ForEach-Object {
  if ($_ -match '^[-*]\s') { $_ } else { "- $_" }
}
$NewSection = "## [$Tag] - $Today`r`n`r`n" + ($EntryLines -join "`r`n") + "`r`n`r`n"
if (Test-Path $ChangelogPath) {
  $OldLog = Get-Content $ChangelogPath -Raw -Encoding UTF8
  $Idx = $OldLog.IndexOf("## [")
  if ($Idx -ge 0) {
    $UpdatedLog = $OldLog.Substring(0, $Idx) + $NewSection + $OldLog.Substring($Idx)
  } else {
    $UpdatedLog = $OldLog.TrimEnd() + "`r`n`r`n" + $NewSection
  }
} else {
  $UpdatedLog = "# 更新日志 (CHANGELOG)`r`n`r`n" + $NewSection
}
[System.IO.File]::WriteAllText($ChangelogPath, $UpdatedLog, $Utf8NoBom)

Write-Host "[3/6] Building Rust + Tauri 2 Windows portable package..."
& powershell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $RootDir 'scripts\build-tauri.ps1')
if ($LASTEXITCODE -ne 0) { throw "Tauri build failed." }

$ZipBase = Join-Path $RootDir "dist\PopTrans-$Tag-win-x64.zip"
$ZipAutoWv2 = Join-Path $RootDir "dist\PopTrans-$Tag-win-x64-auto-webview2.zip"
$ZipOcr = Join-Path $RootDir "dist\PopTrans-$Tag-win-x64-ocr.zip"
foreach ($zp in @($ZipBase, $ZipAutoWv2, $ZipOcr)) {
  if (-not (Test-Path $zp)) { throw "Missing release zip: $zp" }
}

$SizeBase = "$([math]::Round((Get-Item $ZipBase).Length / 1MB, 2)) MB"
$SizeAutoWv2 = "$([math]::Round((Get-Item $ZipAutoWv2).Length / 1MB, 2)) MB"
$SizeOcr = "$([math]::Round((Get-Item $ZipOcr).Length / 1MB, 2)) MB"

Write-Host "[4/6] Security check (ensuring zero private data in git index)..."
git add -A
$DataTracked = git ls-files data/
if ($DataTracked) { throw "ABORT: data/ directory is tracked in git!" }

Write-Host "[5/6] Committing, tagging $Tag, and pushing to GitHub..."
git commit -m "chore: release $Tag"
if ($LASTEXITCODE -ne 0) { throw "git commit failed." }
git tag -a $Tag -m "PopTrans $Tag"
git @GitProxyArgs push origin main
if ($LASTEXITCODE -ne 0) { throw "git push main failed." }
git @GitProxyArgs push origin $Tag
if ($LASTEXITCODE -ne 0) { throw "git push tag failed." }

Write-Host "[6/6] Staging GitHub Release $Tag ..."
$ReleaseNotes = @"
## PopTrans $Tag — Rust + Tauri 2 跨平台轻量版

| 平台 | 产物 | 体积 | 说明 |
| --- | --- | --- | --- |
| **Windows 绿色版** | ``PopTrans-$Tag-win-x64.zip`` | **~$SizeBase** | 极简绿色便携，复用系统 WebView2 + 原生 OCR；缺环境时自动联网安装/修复 |
| **Windows 引导版** | ``PopTrans-$Tag-win-x64-auto-webview2.zip`` | **~$SizeAutoWv2** | 内置微软官方 WebView2 引导器（~1.7 MB），缺环境直接本地拉起安装 |
| **Windows 增强 OCR 版** | ``PopTrans-$Tag-win-x64-ocr.zip`` | **~$SizeOcr** | 内置 WebView2 引导器 + PP-OCRv4 高精度离线 OCR 模型，解压即用 |
| **macOS** | ``PopTrans-$Tag-macos-aarch64.dmg`` / ``PopTrans-$Tag-macos-x64.dmg`` | ~4 MB | Apple Silicon 选 aarch64，Intel 选 x64。打开 DMG 后将 PopTrans 拖到「应用程序」 |

> **Mac 首次打开**：本版使用临时签名（ad hoc），未经 Apple 公证。请先用 ``shasum -a 256 文件路径`` 与本页对应文件的 SHA-256 核对。如果仅提示无法验证开发者，且确认来源可信，可在「系统设置 → 隐私与安全性」中选择「仍要打开」。如提示文件已损坏或校验不符，请停止安装并反馈。

> **系统要求**：Windows 10 / 11 (64 位) 或 macOS 10.15+。不内置动辄百兆的固定版 WebView2 运行时；自动更新默认匹配绿色版 ``PopTrans-$Tag-win-x64.zip``，且保留 ``data/`` 配置与历史。

### 本版更新内容
$($EntryLines -join "`n")
"@

& $GhExe release create $Tag $ZipBase $ZipAutoWv2 $ZipOcr --draft --verify-tag --title "PopTrans $Tag — Rust + Tauri 2 跨平台轻量版" --notes $ReleaseNotes
if ($LASTEXITCODE -ne 0) { throw "gh release create failed." }

Write-Host "Draft $Tag ready (Base: $SizeBase | Auto-WV2: $SizeAutoWv2 | OCR: $SizeOcr). GitHub Actions will publish after both macOS DMGs pass verification."
