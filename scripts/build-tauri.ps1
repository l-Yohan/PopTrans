$ErrorActionPreference = 'Stop'

$RootDir = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$Pkg = Get-Content (Join-Path $RootDir 'package.json') -Raw -Encoding UTF8 | ConvertFrom-Json
$Version = $Pkg.version
$CargoToml = Join-Path $RootDir 'src-tauri\Cargo.toml'
$ExePath = Join-Path $RootDir 'src-tauri\target\release\PopTrans.exe'
$DistDir = Join-Path $RootDir 'dist'
$StageName = "PopTrans-v$Version-win-x64"
$StageDir = Join-Path $DistDir $StageName
$ZipPath = Join-Path $DistDir "$StageName.zip"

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

Write-Host "[1/3] Building Rust + Tauri 2 release binary (PopTrans.exe)..."
& cargo build --release -j 2 --manifest-path $CargoToml
if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed." }
if (-not (Test-Path $ExePath)) { throw "Expected binary not found at $ExePath" }

Write-Host "[2/3] Staging portable package -> $StageDir ..."
if (Test-Path $StageDir) { Remove-Item $StageDir -Recurse -Force }
if (Test-Path $ZipPath) { Remove-Item $ZipPath -Force }
New-Item -ItemType Directory -Path $StageDir -Force | Out-Null

Copy-Item $ExePath (Join-Path $StageDir 'PopTrans.exe') -Force

# Compile legacy WinBob.exe compatibility forwarder (~13 KB) so old WinBob v2.x shortcuts & updaters keep working
$CscExe = 'C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe'
$LegacySrc = Join-Path $RootDir 'native\LegacyWinBobLauncher.cs'
$IcoPath = Join-Path $RootDir 'assets\poptrans.ico'
if ((Test-Path $CscExe) -and (Test-Path $LegacySrc)) {
  $WinBobOut = Join-Path $StageDir 'WinBob.exe'
  $cscArgs = @('/nologo', '/optimize+', '/target:winexe', '/platform:x64', "/out:$WinBobOut", $LegacySrc)
  if (Test-Path $IcoPath) { $cscArgs = @("/win32icon:$IcoPath") + $cscArgs }
  & $CscExe @cscArgs
  if ($LASTEXITCODE -ne 0) { Write-Warning "Failed to compile legacy WinBob.exe forwarder." }
}

$Guide = @"
PopTrans v$Version — Rust + Tauri 2 跨平台轻量版 (Windows x64)
==============================================================

【特点】
- 基于 Rust + Tauri 2 原生重构，彻底告别百兆 Electron，单文件绿色便携、低内存、启动飞快。
- 复用系统 Edge WebView2 渲染，内置全部 12 个主流翻译引擎 + Windows 原生离线 OCR。
- 可选高精度 OCR：将 RapidOCR-json.exe 与 PP-OCRv4 models 放入同目录 data\rapidocr\ 即可自动启用。
- 绿色便携：配置、历史与缓存均保存在同目录 data\ 文件夹内，完全兼容旧版配置。

【默认全局快捷键】（可在界面右上角设置图标「全局热键」自定义）
- Alt + 1 ：全局划词翻译
- Alt + 2 ：全局框选截图 OCR 翻译
- Alt + A ：全局唤出 / 隐藏翻译浮窗
- Alt + C ：复制首条译文
- Esc     ：隐藏浮窗
"@
[System.IO.File]::WriteAllText((Join-Path $StageDir '使用说明.txt'), $Guide, (New-Object System.Text.UTF8Encoding($false)))

Write-Host "[3/3] Creating ZIP archive -> $ZipPath ..."
Add-Type -AssemblyName System.IO.Compression.FileSystem
[System.IO.Compression.ZipFile]::CreateFromDirectory($StageDir, $ZipPath, [System.IO.Compression.CompressionLevel]::Optimal, $true)

# Privacy check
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

$ExeMB = [math]::Round((Get-Item $ExePath).Length / 1MB, 2)
$ZipMB = [math]::Round((Get-Item $ZipPath).Length / 1MB, 2)
Write-Host "Done! PopTrans.exe = $ExeMB MB | $StageName.zip = $ZipMB MB"
