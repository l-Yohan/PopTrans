param(
  [Parameter(Mandatory = $true)]
  [string]$Version,
  [Parameter(Mandatory = $true)]
  [string]$Summary
)

$ErrorActionPreference = 'Stop'

if ($Version -notmatch '^\d+\.\d+\.\d+$') {
  throw "Invalid version format '$Version'. Use SemVer like 2.1.0."
}

$RootDir = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$Tag = "v$Version"
$GhExe = 'F:\VSCode-Worktree-Merge\tools\gh_2.108.0\bin\gh.exe'
if (-not (Test-Path $GhExe)) {
  $cmd = Get-Command gh -ErrorAction SilentlyContinue
  if ($cmd) { $GhExe = $cmd.Source } else { throw "GitHub CLI (gh) not found." }
}

Set-Location $RootDir

# Auto-detect Windows system proxy (e.g. Clash) when env proxy is unset
$GitProxyArgs = @()
if (-not $env:HTTPS_PROXY -and -not $env:HTTP_PROXY) {
  try {
    $ie = Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Internet Settings' -ErrorAction SilentlyContinue
    if ($ie -and $ie.ProxyEnable -eq 1 -and -not [string]::IsNullOrWhiteSpace($ie.ProxyServer)) {
      $ps = $ie.ProxyServer.Trim()
      if ($ps -notmatch '^https?://') { $ps = "http://$ps" }
      $env:HTTP_PROXY = $ps
      $env:HTTPS_PROXY = $ps
      $env:ALL_PROXY = $ps
      $GitProxyArgs = @('-c', "http.proxy=$ps", '-c', "https.proxy=$ps")
      Write-Host "[Proxy] Using Windows system proxy: $ps"
    }
  } catch {}
}

$existingTag = git tag -l $Tag
if ($existingTag) {
  throw "Tag $Tag already exists! Every version is preserved — pick a newer version number."
}

Write-Host "[1/7] Updating package.json & fallback version strings -> $Version ..."
$PkgPath = Join-Path $RootDir 'package.json'
$PkgRaw = Get-Content $PkgPath -Raw -Encoding UTF8
$PkgUpdated = [regex]::Replace($PkgRaw, '("version"\s*:\s*)"[^"]+"', "`${1}`"$Version`"", 1)
[System.IO.File]::WriteAllText($PkgPath, $PkgUpdated, (New-Object System.Text.UTF8Encoding($false)))

$IndexPath = Join-Path $RootDir 'public\index.html'
if (Test-Path $IndexPath) {
  $IdxRaw = Get-Content $IndexPath -Raw -Encoding UTF8
  $IdxRaw = [regex]::Replace($IdxRaw, '(id="appVersionBadge">)v[^<]+(</span>)', "`${1}v$Version`${2}", 1)
  $IdxRaw = [regex]::Replace($IdxRaw, "(let appVersion\s*=\s*')[^']+(';)", "`${1}$Version`${2}", 1)
  [System.IO.File]::WriteAllText($IndexPath, $IdxRaw, (New-Object System.Text.UTF8Encoding($false)))
  # Verify inline script syntax after automated version update
  if (Get-Command node -ErrorAction SilentlyContinue) {
    node -e "const fs=require('fs'),vm=require('vm');const html=fs.readFileSync(process.argv[1],'utf8');const m=html.match(/<script>([\s\S]*?)<\/script>/);if(!m)throw new Error('no script');new vm.Script(m[1],{filename:'index.html'});" $IndexPath
    if ($LASTEXITCODE -ne 0) { throw "public/index.html inline script syntax check failed!" }
  }
}

$LockPath = Join-Path $RootDir 'package-lock.json'
if (Test-Path $LockPath) {
  $LockRaw = Get-Content $LockPath -Raw -Encoding UTF8
  $reLock = New-Object System.Text.RegularExpressions.Regex('("version"\s*:\s*)"[^"]+"')
  $LockRaw = $reLock.Replace($LockRaw, "`${1}`"$Version`"", 2)
  [System.IO.File]::WriteAllText($LockPath, $LockRaw, (New-Object System.Text.UTF8Encoding($false)))
}

$ReadmePath = Join-Path $RootDir 'README.md'
if (Test-Path $ReadmePath) {
  $ReadmeRaw = Get-Content $ReadmePath -Raw -Encoding UTF8
  $ReadmeRaw = [regex]::Replace($ReadmeRaw, 'PopTrans-v\d+\.\d+\.\d+-win-x64-lite\.zip', "PopTrans-v$Version-win-x64-lite.zip")
  $ReadmeRaw = [regex]::Replace($ReadmeRaw, 'PopTrans-v\d+\.\d+\.\d+-win-x64-full\.zip', "PopTrans-v$Version-win-x64-full.zip")
  [System.IO.File]::WriteAllText($ReadmePath, $ReadmeRaw, (New-Object System.Text.UTF8Encoding($false)))
}

Write-Host "[2/7] Prepending $Tag entry to CHANGELOG.md ..."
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
[System.IO.File]::WriteAllText($ChangelogPath, $UpdatedLog, (New-Object System.Text.UTF8Encoding($false)))

Write-Host "[3/7] Building Lite package (Native WebView2, ~0.6 MB)..."
& powershell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $RootDir 'scripts\build-lite.ps1')
if ($LASTEXITCODE -ne 0) { throw "Lite build failed." }

Write-Host "[4/7] Building Full package (Slimmed Electron standalone)..."
& powershell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $RootDir 'scripts\build-portable.ps1')
if ($LASTEXITCODE -ne 0) { throw "Full build failed." }

$LiteStage = Join-Path $RootDir "dist\PopTrans-$Tag-win-x64-lite"
$FullStage = Join-Path $RootDir "dist\PopTrans-$Tag-win-x64-full"
if (Test-Path $LiteStage) { Remove-Item $LiteStage -Recurse -Force }
if (Test-Path $FullStage) { Remove-Item $FullStage -Recurse -Force }

$LiteZip = Join-Path $RootDir "dist\PopTrans-$Tag-win-x64-lite.zip"
$FullZip = Join-Path $RootDir "dist\PopTrans-$Tag-win-x64-full.zip"
if (-not (Test-Path $LiteZip) -or -not (Test-Path $FullZip)) { throw "Missing release zip artifact." }

# Privacy & integrity check: never leak data/config.json or data/history.json into release zips
Add-Type -AssemblyName System.IO.Compression.FileSystem
foreach ($zipPath in @($LiteZip, $FullZip)) {
  $z = [System.IO.Compression.ZipFile]::OpenRead($zipPath)
  try {
    $leaks = $z.Entries | Where-Object {
      $_.FullName -match '(^|[/\\])data[/\\]config\.json$' -or $_.FullName -match '(^|[/\\])data[/\\]history\.json$'
    }
    if ($leaks) {
      throw "ABORT: private data leaked in $zipPath : $($leaks.FullName -join ', ')"
    }
  } finally {
    $z.Dispose()
  }
}

$LiteSize = "$([math]::Round((Get-Item $LiteZip).Length / 1KB, 0)) KB"
$FullSize = "$([math]::Round((Get-Item $FullZip).Length / 1MB, 1)) MB"

Write-Host "[5/7] Security check (ensuring zero private data in git index)..."
git add -A
$DataTracked = git ls-files data/
if ($DataTracked) { throw "ABORT: data/ directory is tracked in git!" }

Write-Host "[6/7] Committing, tagging $Tag, and pushing to GitHub..."
git commit -m "chore: release $Tag"
if ($LASTEXITCODE -ne 0) { throw "git commit failed." }
git tag -a $Tag -m "PopTrans $Tag"
git @GitProxyArgs push origin main
if ($LASTEXITCODE -ne 0) { throw "git push main failed." }
git @GitProxyArgs push origin $Tag
if ($LASTEXITCODE -ne 0) { throw "git push tag failed." }

Write-Host "[7/7] Publishing GitHub Release $Tag with BOTH Lite & Full packages..."
$ReleaseNotes = @"
## PopTrans $Tag — 双版本绿色便携包（按需自选，解压双击即用）

### 选择适合你的版本下载

| 版本 | 压缩包 | 体积 | 特点与适用场景 |
| --- | --- | --- | --- |
| **极致轻量版（推荐）** | ``PopTrans-$Tag-win-x64-lite.zip`` | **~$LiteSize** | 原生 C# + 系统自带 WebView2，单进程、极低内存、秒下即用（Win11 / 常规 Win10 推荐） |
| **独立全量版** | ``PopTrans-$Tag-win-x64-full.zip`` | **~$FullSize** | 精简 Electron 独立内核（不依赖 WebView2）+ 内置 PP-OCRv4 高精度离线 OCR + 支持外部 JS 自定义插件热加载 |

> 两版界面（内置 18 套精选主题）、默认热键（``Alt+1`` 划词 / ``Alt+2`` 离线截图 OCR / ``Alt+A`` 唤出）、12 个内置引擎、开机静默自启及 ``data/config.json`` 配置 **100% 互通**。

### 本版更新内容
$($EntryLines -join "`n")
"@

& $GhExe release create $Tag $LiteZip $FullZip --title "PopTrans $Tag — 双版本绿色便携版 (Lite / Full)" --notes $ReleaseNotes
if ($LASTEXITCODE -ne 0) { throw "gh release create failed." }

Write-Host ""
Write-Host "Release $Tag published with BOTH Lite ($LiteSize) & Full ($FullSize) packages!"
& $GhExe release list --limit 10
