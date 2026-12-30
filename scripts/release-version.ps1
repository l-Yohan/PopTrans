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
  $ReadmeRaw = [regex]::Replace($ReadmeRaw, 'PopTrans-v\d+\.\d+\.\d+-win-x64\.zip', "PopTrans-v$Version-win-x64.zip")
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

$StageDir = Join-Path $RootDir "dist\PopTrans-$Tag-win-x64"
if (Test-Path $StageDir) { Remove-Item $StageDir -Recurse -Force }
$ZipPath = Join-Path $RootDir "dist\PopTrans-$Tag-win-x64.zip"
if (-not (Test-Path $ZipPath)) { throw "Missing release zip: $ZipPath" }

$ZipSize = "$([math]::Round((Get-Item $ZipPath).Length / 1MB, 2)) MB"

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

Write-Host "[6/6] Publishing GitHub Release $Tag ..."
$ReleaseNotes = @"
## PopTrans $Tag — Rust + Tauri 2 跨平台轻量版

| 平台 | 产物 | 体积 | 说明 |
| --- | --- | --- | --- |
| **Windows x64** | ``PopTrans-$Tag-win-x64.zip`` | **~$ZipSize** | 单文件绿色便携版，复用系统 WebView2 + 原生 WinRT OCR（解压双击即用） |
| **macOS** | ``PopTrans-$Tag-macos-aarch64.dmg`` / ``PopTrans-$Tag-macos-x64.dmg`` | ~4 MB | 推送 tag 后由 GitHub Actions 自动构建 Apple Silicon / Intel ``.dmg`` |

> **说明**：自 v3.2.2 起不再区分 ``lite`` / ``full`` 包，统一提供 Windows 与 macOS 默认安装包；现有配置与历史自动保留在 ``data/`` 中，如需高精度 PP-OCRv4 可按需放入 ``data/rapidocr/``。

### 本版更新内容
$($EntryLines -join "`n")
"@

& $GhExe release create $Tag $ZipPath --title "PopTrans $Tag — Rust + Tauri 2 跨平台轻量版" --notes $ReleaseNotes
if ($LASTEXITCODE -ne 0) { throw "gh release create failed." }

Write-Host "Release $Tag published! ($ZipSize)"
