$ErrorActionPreference = 'Stop'

$RootDir = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$Pkg = Get-Content (Join-Path $RootDir 'package.json') -Raw | ConvertFrom-Json
$Version = $Pkg.version
$DistDir = Join-Path $RootDir 'dist'
$StageName = "PopTrans-v$Version-win-x64-lite"
$StageDir = Join-Path $DistDir $StageName
$ZipPath = Join-Path $DistDir "$StageName.zip"

# Ensure Microsoft.Web.WebView2 NuGet package is cached under .cache/webview2
$WvCache = Join-Path $RootDir '.cache\webview2'
$WvPkgDir = Join-Path $WvCache 'pkg'
$CoreDll = Join-Path $WvPkgDir 'lib\net462\Microsoft.Web.WebView2.Core.dll'
$WinFormsDll = Join-Path $WvPkgDir 'lib\net462\Microsoft.Web.WebView2.WinForms.dll'
$LoaderDll = Join-Path $WvPkgDir 'runtimes\win-x64\native\WebView2Loader.dll'

if (-not (Test-Path $CoreDll) -or -not (Test-Path $WinFormsDll) -or -not (Test-Path $LoaderDll)) {
  Write-Host "[0/4] Fetching official Microsoft.Web.WebView2 SDK..."
  New-Item -ItemType Directory -Path $WvCache -Force | Out-Null
  $nupkg = Join-Path $WvCache 'webview2.nupkg'
  $wvVer = '1.0.2903.40'
  Invoke-WebRequest -Uri "https://api.nuget.org/v3-flatcontainer/microsoft.web.webview2/$wvVer/microsoft.web.webview2.$wvVer.nupkg" -OutFile $nupkg -UseBasicParsing -TimeoutSec 30
  Add-Type -AssemblyName System.IO.Compression.FileSystem
  if (Test-Path $WvPkgDir) { Remove-Item $WvPkgDir -Recurse -Force }
  [System.IO.Compression.ZipFile]::ExtractToDirectory($nupkg, $WvPkgDir)
}

if (Test-Path $StageDir) { Remove-Item $StageDir -Recurse -Force }
if (Test-Path $ZipPath) { Remove-Item $ZipPath -Force }
New-Item -ItemType Directory -Path $StageDir -Force | Out-Null

# Convert assets/icon.png -> temporary .ico so PopTrans.exe has our crisp icon in Windows Explorer!
$IcoPath = Join-Path $WvCache 'poptrans.ico'
$IconPng = Join-Path $RootDir 'assets\icon.png'
if (Test-Path $IconPng) {
  Add-Type -AssemblyName System.Drawing
  $pngBytes = [System.IO.File]::ReadAllBytes($IconPng)
  $bmp = [System.Drawing.Bitmap]::FromFile($IconPng)
  $w = [byte]($(if ($bmp.Width -ge 256) { 0 } else { $bmp.Width }))
  $h = [byte]($(if ($bmp.Height -ge 256) { 0 } else { $bmp.Height }))
  $bmp.Dispose()
  $ms = New-Object System.IO.MemoryStream
  $bw = New-Object System.IO.BinaryWriter($ms)
  $bw.Write([UInt16]0); $bw.Write([UInt16]1); $bw.Write([UInt16]1)
  $bw.Write($w); $bw.Write($h); $bw.Write([byte]0); $bw.Write([byte]0)
  $bw.Write([UInt16]1); $bw.Write([UInt16]32)
  $bw.Write([UInt32]$pngBytes.Length); $bw.Write([UInt32]22)
  $bw.Write($pngBytes)
  $bw.Flush()
  [System.IO.File]::WriteAllBytes($IcoPath, $ms.ToArray())
  $bw.Dispose(); $ms.Dispose()
}

Write-Host "[1/4] Compiling native WebView2 PopTrans.exe (Lite)..."
$csc = 'C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe'
$fw = 'C:\Windows\Microsoft.NET\Framework64\v4.0.30319'
$wm = 'C:\Windows\System32\WinMetadata'
$OutExe = Join-Path $StageDir 'PopTrans.exe'
$SrcDir = Join-Path $RootDir 'native\PopTransLite'

# Embed real version metadata into PopTrans.exe Windows Properties
$AsmInfoPath = Join-Path $WvCache 'AssemblyInfo.cs'
$AsmVer = "$Version.0"
$AsmInfo = @"
using System.Reflection;
[assembly: AssemblyTitle("PopTrans")]
[assembly: AssemblyDescription("PopTrans Lite - Ultra-Fast Desktop Translator & Native OCR")]
[assembly: AssemblyProduct("PopTrans Lite")]
[assembly: AssemblyVersion("$AsmVer")]
[assembly: AssemblyFileVersion("$AsmVer")]
"@
[System.IO.File]::WriteAllText($AsmInfoPath, $AsmInfo, (New-Object System.Text.UTF8Encoding($false)))

$cscArgs = @(
  '/nologo', '/optimize+', '/target:winexe', '/platform:x64',
  "/out:$OutExe",
  '/r:System.dll',
  '/r:System.Core.dll',
  '/r:System.Drawing.dll',
  '/r:System.Windows.Forms.dll',
  '/r:System.Web.Extensions.dll',
  '/r:System.IO.Compression.dll',
  '/r:System.IO.Compression.FileSystem.dll',
  "/r:$fw\System.Runtime.dll",
  "/r:$wm\Windows.Foundation.winmd",
  "/r:$wm\Windows.Graphics.winmd",
  "/r:$wm\Windows.Media.winmd",
  "/r:$wm\Windows.Globalization.winmd",
  "/r:$wm\Windows.Storage.winmd",
  "/r:$CoreDll",
  "/r:$WinFormsDll",
  $AsmInfoPath,
  (Join-Path $SrcDir 'ConfigStore.cs'),
  (Join-Path $SrcDir 'NativeServices.cs'),
  (Join-Path $SrcDir 'AutoUpdater.cs'),
  (Join-Path $SrcDir 'Translators.cs'),
  (Join-Path $SrcDir 'Program.cs')
)
if (Test-Path $IcoPath) { $cscArgs = @("/win32icon:$IcoPath") + $cscArgs }

& $csc @cscArgs
if ($LASTEXITCODE -ne 0) { throw "Failed to compile PopTrans Lite." }

# Build tiny WinBob.exe compatibility shim so older WinBob (v2.3.x / v2.4.0) auto-updaters and shortcuts launch PopTrans.exe seamlessly
$ShimSrc = Join-Path $RootDir 'native\LegacyWinBobLauncher.cs'
if (Test-Path $ShimSrc) {
  $ShimOut = Join-Path $StageDir 'WinBob.exe'
  $ShimAsmPath = Join-Path $WvCache 'LegacyLauncherAssemblyInfo.cs'
  $ShimAsm = @"
using System.Reflection;
[assembly: AssemblyTitle("PopTrans Launcher")]
[assembly: AssemblyDescription("Compatibility launcher forwarding WinBob.exe to PopTrans.exe")]
[assembly: AssemblyProduct("PopTrans")]
[assembly: AssemblyVersion("$AsmVer")]
[assembly: AssemblyFileVersion("$AsmVer")]
"@
  [System.IO.File]::WriteAllText($ShimAsmPath, $ShimAsm, (New-Object System.Text.UTF8Encoding($false)))
  $shimArgs = @(
    '/nologo', '/optimize+', '/target:winexe', '/platform:x64',
    "/out:$ShimOut",
    '/r:System.dll',
    $ShimAsmPath,
    $ShimSrc
  )
  if (Test-Path $IcoPath) { $shimArgs = @("/win32icon:$IcoPath") + $shimArgs }
  & $csc @shimArgs
  if ($LASTEXITCODE -ne 0) { throw "Failed to compile WinBob.exe compatibility launcher." }
}

Write-Host "[2/4] Copying lightweight WebView2 runtime bridge & UI assets..."
Copy-Item $CoreDll $StageDir -Force
Copy-Item $WinFormsDll $StageDir -Force
Copy-Item $LoaderDll $StageDir -Force
Copy-Item (Join-Path $RootDir 'public') (Join-Path $StageDir 'public') -Recurse -Force
Copy-Item (Join-Path $RootDir 'assets') (Join-Path $StageDir 'assets') -Recurse -Force
[System.IO.File]::WriteAllText((Join-Path $StageDir 'version.txt'), $Version, (New-Object System.Text.UTF8Encoding($false)))

$Guide = @"
PopTrans v$Version — 极致轻量版 (Lite · Windows 原生 WebView2)
==============================================================

【特点】
- 体积不到 1 MB！复用 Windows 10/11 系统自带 Edge WebView2 内核，单进程、内存更低、启动更快。
- 完整保留 18 套精选主题、译文排序、12 个内置引擎、全局划词与 35ms 原生离线截图 OCR。
- 绿色便携：配置、历史与缓存均保存在同目录 data\ 文件夹内，与 Full 全量版配置 100% 互通。

【默认全局快捷键】（可在界面右上角设置图标「全局热键」自定义）
- Alt + 1 ：全局划词翻译
- Alt + 2 ：全局框选截图 OCR 翻译
- Alt + A ：全局唤出 / 隐藏翻译浮窗
- Alt + C ：复制首条译文
- Esc     ：隐藏浮窗

【说明】
- Win11 及常规更新后的 Win10 均已预装 WebView2，双击 PopTrans.exe 即可直接运行。
- 如极少数精简版旧系统提示缺少 WebView2，可按提示一键安装，或改下载同版本 Full 全量独立版。
"@
[System.IO.File]::WriteAllText((Join-Path $StageDir '使用说明.txt'), $Guide, (New-Object System.Text.UTF8Encoding($false)))

Write-Host "[3/4] Creating Lite ZIP archive..."
Add-Type -AssemblyName System.IO.Compression.FileSystem
[System.IO.Compression.ZipFile]::CreateFromDirectory($StageDir, $ZipPath, [System.IO.Compression.CompressionLevel]::Optimal, $true)

$SizeKB = [math]::Round((Get-Item $ZipPath).Length / 1KB, 1)
$SizeMB = [math]::Round((Get-Item $ZipPath).Length / 1MB, 2)
Write-Host "[4/4] Done! Built Lite package: $ZipPath ($SizeKB KB / $SizeMB MB)"
