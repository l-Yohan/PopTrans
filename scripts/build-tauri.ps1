$ErrorActionPreference = 'Stop'

$RootDir = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$Pkg = Get-Content (Join-Path $RootDir 'package.json') -Raw -Encoding UTF8 | ConvertFrom-Json
$Version = $Pkg.version
$CargoToml = Join-Path $RootDir 'src-tauri\Cargo.toml'
$ExePath = Join-Path $RootDir 'src-tauri\target\release\PopTrans.exe'
$DistDir = Join-Path $RootDir 'dist'
$CacheDir = Join-Path $DistDir '_cache'
$Wv2SetupPath = Join-Path $CacheDir 'MicrosoftEdgeWebview2Setup.exe'
$RapidOcrSrc = Join-Path $RootDir 'bin\rapidocr'

if (-not $env:HTTPS_PROXY -and -not $env:HTTP_PROXY) {
  try {
    $ie = Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Internet Settings' -ErrorAction SilentlyContinue
    if ($ie -and $ie.ProxyEnable -eq 1 -and -not [string]::IsNullOrWhiteSpace($ie.ProxyServer)) {
      $ps = $ie.ProxyServer.Trim()
      if ($ps -notmatch '^https?://') { $ps = "http://$ps" }
      $env:HTTP_PROXY = $ps
      $env:HTTPS_PROXY = $ps
    }
  } catch {}
}

Write-Host "[1/4] Building Rust + Tauri 2 release binary (PopTrans.exe)..."
& cargo build --release -j 2 --manifest-path $CargoToml
if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed." }
if (-not (Test-Path $ExePath)) { throw "Expected binary not found at $ExePath" }

Write-Host "[2/4] Ensuring official Microsoft Edge WebView2 Evergreen Bootstrapper..."
if (-not (Test-Path $CacheDir)) { New-Item -ItemType Directory -Path $CacheDir -Force | Out-Null }
if (-not (Test-Path $Wv2SetupPath) -or (Get-Item $Wv2SetupPath).Length -lt 500000) {
  $wv2Url = 'https://go.microsoft.com/fwlink/p/?LinkId=2124703'
  Write-Host "Downloading $wv2Url -> $Wv2SetupPath ..."
  if ($env:HTTPS_PROXY) {
    Invoke-WebRequest -Uri $wv2Url -OutFile $Wv2SetupPath -Proxy $env:HTTPS_PROXY -UseBasicParsing
  } else {
    Invoke-WebRequest -Uri $wv2Url -OutFile $Wv2SetupPath -UseBasicParsing
  }
}
$wv2Len = (Get-Item $Wv2SetupPath).Length
if ($wv2Len -lt 500000) { throw "Downloaded MicrosoftEdgeWebview2Setup.exe is unexpectedly small ($wv2Len bytes)." }
Write-Host "WebView2 Bootstrapper ready: $([math]::Round($wv2Len / 1MB, 2)) MB"

$GuideBase = @"
PopTrans v$Version — Rust + Tauri 2 跨平台轻量版 (Windows 10/11 x64)
==================================================================

【系统要求】
- Windows 10 / 11 (64 位)；缺失 WebView2 运行时可自动联网下载安装并重启。
- 若遇到老显卡/虚拟机/RDP 界面黑屏或透明异常，程序会自动降级为兼容软件渲染模式
  （也可手动使用参数 PopTrans.exe --software-render 启动）。

【默认全局快捷键】（可在界面右上角设置图标「全局热键」自定义）
- Alt + 1 ：全局划词翻译
- Alt + 2 ：全局框选截图 OCR 翻译
- Alt + A ：全局唤出 / 隐藏翻译浮窗
- Alt + C ：复制首条译文
- Esc     ：隐藏浮窗

【三个 Windows 版本说明】
1. PopTrans-v$Version-win-x64.zip（约 3 MB）
   标准绿色版，复用系统 WebView2 + 原生 WinRT OCR；缺失组件时自动联网修复/按需下载。
2. PopTrans-v$Version-win-x64-auto-webview2.zip（约 5 MB）
   绿色版 + 内置微软官方 WebView2 引导器（MicrosoftEdgeWebview2Setup.exe），缺环境时直接本地拉起安装。
3. PopTrans-v$Version-win-x64-ocr.zip（约 24 MB）
   绿色版 + 内置 WebView2 引导器 + 内置 PP-OCRv4 高精度离线 OCR 模型，解压即享最高精度离线识字。

【数据目录】
- 绿色便携：配置、历史与缓存均保存在同目录 data\ 文件夹内，完全兼容旧版配置。
- 更新时直接替换 PopTrans.exe 即可，请勿删除 data\ 目录。
"@

$Utf8NoBom = New-Object System.Text.UTF8Encoding($false)
Add-Type -AssemblyName System.IO.Compression.FileSystem

function Build-PortableZip {
  param(
    [string]$StageName,
    [bool]$IncludeWv2,
    [bool]$IncludeOcr
  )
  $StageDir = Join-Path $DistDir $StageName
  $ZipPath = Join-Path $DistDir "$StageName.zip"
  if (Test-Path $StageDir) { Remove-Item $StageDir -Recurse -Force }
  if (Test-Path $ZipPath) { Remove-Item $ZipPath -Force }
  New-Item -ItemType Directory -Path $StageDir -Force | Out-Null

  Copy-Item -LiteralPath $ExePath -Destination (Join-Path $StageDir 'PopTrans.exe') -Force
  if ($IncludeWv2) {
    Copy-Item -LiteralPath $Wv2SetupPath -Destination (Join-Path $StageDir 'MicrosoftEdgeWebview2Setup.exe') -Force
  }
  if ($IncludeOcr) {
    if (-not (Test-Path (Join-Path $RapidOcrSrc 'RapidOCR-json.exe'))) {
      throw "Missing bin\rapidocr\RapidOCR-json.exe for OCR variant!"
    }
    $ocrDst = Join-Path $StageDir 'rapidocr'
    New-Item -ItemType Directory -Path $ocrDst -Force | Out-Null
    Copy-Item -Path (Join-Path $RapidOcrSrc '*') -Destination $ocrDst -Recurse -Force
  }
  [System.IO.File]::WriteAllText((Join-Path $StageDir '使用说明.txt'), $GuideBase, $Utf8NoBom)

  [System.IO.Compression.ZipFile]::CreateFromDirectory($StageDir, $ZipPath, [System.IO.Compression.CompressionLevel]::Optimal, $true)
  Remove-Item $StageDir -Recurse -Force

  # Privacy leak check
  $z = [System.IO.Compression.ZipFile]::OpenRead($ZipPath)
  try {
    $leaks = $z.Entries | Where-Object {
      $_.FullName -match '(^|[/\\])data[/\\]config\.json$' -or $_.FullName -match '(^|[/\\])data[/\\]history\.json$'
    }
    if ($leaks) {
      throw "ABORT: private data leaked in $ZipPath : $($leaks.FullName -join ', ')"
    }
  } finally {
    $z.Dispose()
  }

  $mb = [math]::Round((Get-Item $ZipPath).Length / 1MB, 2)
  Write-Host "  -> $StageName.zip = $mb MB"
}

Write-Host "[3/4] Packaging 3 Windows portable variants..."
Build-PortableZip -StageName "PopTrans-v$Version-win-x64" -IncludeWv2 $false -IncludeOcr $false
Build-PortableZip -StageName "PopTrans-v$Version-win-x64-auto-webview2" -IncludeWv2 $true -IncludeOcr $false
Build-PortableZip -StageName "PopTrans-v$Version-win-x64-ocr" -IncludeWv2 $true -IncludeOcr $true

$ExeMB = [math]::Round((Get-Item $ExePath).Length / 1MB, 2)
Write-Host "[4/4] Done! PopTrans.exe = $ExeMB MB"
