const fs = require('fs');
const path = require('path');
const http = require('http');
const https = require('https');
const tls = require('tls');
const crypto = require('crypto');
const { URL } = require('url');
const { execFile, spawn } = require('child_process');

const REPO_OWNER = 'l-Yohan';
const REPO_NAME = 'PopTrans';
const REPO_API_URL = `https://api.github.com/repos/${REPO_OWNER}/${REPO_NAME}/releases/latest`;
const REPO_LATEST_URL = `https://github.com/${REPO_OWNER}/${REPO_NAME}/releases/latest`;
const REPO_RELEASES_URL = `https://github.com/${REPO_OWNER}/${REPO_NAME}/releases`;

function normalizeVersion(v) {
  const s = String(v || '').trim().replace(/^v/i, '').replace(/\s*\(.*?\)\s*$/, '').trim();
  const m = s.match(/(\d+)\.(\d+)\.(\d+)/);
  return m ? `${Number(m[1])}.${Number(m[2])}.${Number(m[3])}` : s;
}

function compareSemVer(a, b) {
  const pa = normalizeVersion(a).split('.').map((n) => parseInt(n, 10) || 0);
  const pb = normalizeVersion(b).split('.').map((n) => parseInt(n, 10) || 0);
  for (let i = 0; i < 3; i++) {
    const na = pa[i] || 0;
    const nb = pb[i] || 0;
    if (na > nb) return 1;
    if (na < nb) return -1;
  }
  return 0;
}

function parseProxyUrl(raw) {
  const s = String(raw || '').trim();
  if (!s) return null;
  if (/^DIRECT$/i.test(s)) return null;

  let candidate = s;
  // Handle Chromium resolveProxy format like "PROXY 127.0.0.1:7890; DIRECT"
  const pacMatch = s.match(/(?:^|;\s*)(?:PROXY|HTTPS)\s+([^\s;]+)/i);
  if (pacMatch) candidate = pacMatch[1];

  try {
    const u = new URL(candidate.includes('://') ? candidate : `http://${candidate}`);
    if (!u.hostname || (u.protocol !== 'http:' && u.protocol !== 'https:')) return null;
    return {
      protocol: u.protocol,
      hostname: u.hostname,
      port: Number(u.port) || (u.protocol === 'https:' ? 443 : 80),
      auth: u.username ? `${decodeURIComponent(u.username)}:${decodeURIComponent(u.password)}` : ''
    };
  } catch {
    return null;
  }
}

function openProxiedTlsSocket(proxy, targetHost, targetPort, timeoutMs) {
  return new Promise((resolve, reject) => {
    const headers = { Host: `${targetHost}:${targetPort}` };
    if (proxy.auth) {
      headers['Proxy-Authorization'] = 'Basic ' + Buffer.from(proxy.auth).toString('base64');
    }
    const req = http.request({
      host: proxy.hostname,
      port: proxy.port,
      method: 'CONNECT',
      path: `${targetHost}:${targetPort}`,
      headers,
      timeout: timeoutMs
    });
    req.on('connect', (res, socket) => {
      if (res.statusCode !== 200) {
        socket.destroy();
        return reject(new Error(`代理连接失败 (HTTP ${res.statusCode})`));
      }
      const tlsSocket = tls.connect({ socket, servername: targetHost }, () => {
        tlsSocket.setTimeout(0);
        resolve(tlsSocket);
      });
      tlsSocket.setTimeout(timeoutMs, () => tlsSocket.destroy(new Error('TLS 连接超时')));
      tlsSocket.on('error', reject);
    });
    req.on('timeout', () => req.destroy(new Error('代理连接超时')));
    req.on('error', reject);
    req.end();
  });
}

async function openRequest(urlStr, { headers = {}, timeoutMs = 15000, proxy = null } = {}) {
  const urlObj = new URL(urlStr);
  const isHttps = urlObj.protocol === 'https:';
  const reqHeaders = { Connection: 'close', ...headers };

  let transport;
  let reqOptions;
  let tunnelSocket = null;
  if (proxy && isHttps) {
    tunnelSocket = await openProxiedTlsSocket(proxy, urlObj.hostname, Number(urlObj.port) || 443, timeoutMs);
    transport = https;
    reqOptions = {
      method: 'GET',
      hostname: urlObj.hostname,
      port: Number(urlObj.port) || 443,
      path: urlObj.pathname + urlObj.search,
      headers: reqHeaders,
      agent: false,
      createConnection: () => tunnelSocket
    };
  } else if (proxy && !isHttps) {
    transport = http;
    if (proxy.auth) reqHeaders['Proxy-Authorization'] = 'Basic ' + Buffer.from(proxy.auth).toString('base64');
    reqHeaders.Host = urlObj.host;
    reqOptions = {
      method: 'GET',
      hostname: proxy.hostname,
      port: proxy.port,
      path: urlStr,
      headers: reqHeaders,
      agent: false
    };
  } else {
    transport = isHttps ? https : http;
    reqOptions = {
      method: 'GET',
      hostname: urlObj.hostname,
      port: Number(urlObj.port) || (isHttps ? 443 : 80),
      path: urlObj.pathname + urlObj.search,
      headers: reqHeaders,
      agent: false
    };
  }

  return new Promise((resolve, reject) => {
    const req = transport.request(reqOptions, (res) => {
      if (tunnelSocket) {
        res.once('end', () => { try { tunnelSocket.destroy(); } catch {} });
        res.once('close', () => { try { tunnelSocket.destroy(); } catch {} });
      }
      resolve({ req, res, tunnelSocket });
    });
    req.setTimeout(timeoutMs, () => req.destroy(new Error(`请求超时 (${Math.round(timeoutMs / 1000)}s)`)));
    req.on('error', (err) => {
      if (tunnelSocket) { try { tunnelSocket.destroy(); } catch {} }
      reject(new Error(err.message || '网络请求失败'));
    });
    req.end();
  });
}

function extractZipWithPowerShell(zipPath, stageDir) {
  return new Promise((resolve, reject) => {
    const ps = `
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem
if (Test-Path -LiteralPath $env:POPTRANS_UPD_STAGE) {
  Remove-Item -LiteralPath $env:POPTRANS_UPD_STAGE -Recurse -Force
}
New-Item -ItemType Directory -Path $env:POPTRANS_UPD_STAGE -Force | Out-Null
[System.IO.Compression.ZipFile]::ExtractToDirectory($env:POPTRANS_UPD_ZIP, $env:POPTRANS_UPD_STAGE)
`;
    execFile(
      'powershell.exe',
      ['-NoProfile', '-NonInteractive', '-Command', ps],
      {
        encoding: 'utf8',
        windowsHide: true,
        timeout: 120000,
        env: { ...process.env, POPTRANS_UPD_ZIP: zipPath, POPTRANS_UPD_STAGE: stageDir }
      },
      (err, _stdout, stderr) => {
        if (err) {
          return reject(new Error(`解压更新包失败：${(stderr || err.message || '').trim()}`));
        }
        resolve();
      }
    );
  });
}

function findExtractedAppRoot(stageDir) {
  const directExe = path.join(stageDir, 'PopTrans.exe');
  if (fs.existsSync(directExe)) return stageDir;
  const entries = fs.readdirSync(stageDir, { withFileTypes: true });
  for (const ent of entries) {
    if (ent.isDirectory()) {
      const candidate = path.join(stageDir, ent.name);
      if (fs.existsSync(path.join(candidate, 'PopTrans.exe'))) return candidate;
    }
  }
  return '';
}

function buildApplyScript({ parentPid, installDir, stageRoot, updateDir, logPath, oldVersion, noRelaunch = false }) {
  const esc = (s) => String(s || '').replace(/'/g, "''");
  return `$ErrorActionPreference = 'Stop'
$ParentPid = ${Number(parentPid) || 0}
$InstallDir = '${esc(installDir)}'
$StageDir = '${esc(stageRoot)}'
$UpdateDir = '${esc(updateDir)}'
$LogPath = '${esc(logPath)}'
$OldVer = '${esc(oldVersion)}'
$NoRelaunch = ${noRelaunch ? '$true' : '$false'}

function Write-Log([string]$msg) {
  try {
    $line = "[$(Get-Date -Format 'yyyy-MM-dd HH:mm:ss')] $msg"
    Add-Content -LiteralPath $LogPath -Value $line -Encoding UTF8
  } catch {}
}

try {
  if ($ParentPid -gt 0) {
    for ($i = 0; $i -lt 24; $i++) {
      $p = Get-Process -Id $ParentPid -ErrorAction SilentlyContinue
      if (-not $p) { break }
      Start-Sleep -Milliseconds 250
    }
  }

  # Ensure no lingering processes from installDir hold DLL/EXE locks
  $normInstall = $InstallDir.TrimEnd('\\', '/') + '\\'
  try {
    Get-CimInstance Win32_Process | Where-Object {
      $_.ExecutablePath -and $_.ExecutablePath.StartsWith($normInstall, [StringComparison]::OrdinalIgnoreCase)
    } | ForEach-Object {
      try { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue } catch {}
    }
  } catch {}
  Start-Sleep -Milliseconds 400

  # Preserve custom shortcut icon if not present in the new package
  $icoNames = @('poptrans.ico', 'winbob.ico')
  $icoBackups = @()
  foreach ($icoName in $icoNames) {
    $icoPath = Join-Path $InstallDir ("resources\\app\\assets\\" + $icoName)
    $stageIco = Join-Path $StageDir ("resources\\app\\assets\\" + $icoName)
    $icoBackup = Join-Path $UpdateDir ("_backup_" + $icoName)
    if ((Test-Path -LiteralPath $icoPath) -and -not (Test-Path -LiteralPath $stageIco)) {
      try {
        Copy-Item -LiteralPath $icoPath -Destination $icoBackup -Force
        $icoBackups += @{ target = $icoPath; backup = $icoBackup }
      } catch {}
    }
  }

  $items = Get-ChildItem -LiteralPath $StageDir -Force | Where-Object {
    $_.Name -notin @('data', 'custom-plugins')
  }

  $lastErr = $null
  $copied = $false
  for ($attempt = 1; $attempt -le 8; $attempt++) {
    try {
      foreach ($it in $items) {
        $target = Join-Path $InstallDir $it.Name
        if ($it.PSIsContainer) {
          if (-not (Test-Path -LiteralPath $target)) {
            New-Item -ItemType Directory -Path $target -Force | Out-Null
          }
          Copy-Item -Path (Join-Path $it.FullName '*') -Destination $target -Recurse -Force
        } else {
          Copy-Item -LiteralPath $it.FullName -Destination $target -Force
        }
      }
      $copied = $true
      break
    } catch {
      $lastErr = $_
      Write-Log "Attempt $attempt failed: $($_.Exception.Message)"
      Start-Sleep -Milliseconds 500
    }
  }

  if (-not $copied -and $null -ne $lastErr) {
    throw $lastErr
  }

  foreach ($entry in $icoBackups) {
    if (Test-Path -LiteralPath $entry.backup) {
      try {
        $icoParent = Split-Path -Parent $entry.target
        if (-not (Test-Path -LiteralPath $icoParent)) { New-Item -ItemType Directory -Path $icoParent -Force | Out-Null }
        Copy-Item -LiteralPath $entry.backup -Destination $entry.target -Force
      } catch {}
    }
  }

  if (-not $NoRelaunch) {
    $exePath = Join-Path $InstallDir 'PopTrans.exe'
    if (Test-Path -LiteralPath $exePath) {
      Start-Process -FilePath $exePath -ArgumentList "--updated-from=$OldVer" -WorkingDirectory $InstallDir
    }
  }

  # Clean up temp update directory (best effort)
  try {
    Start-Sleep -Milliseconds 300
    Remove-Item -LiteralPath $UpdateDir -Recurse -Force -ErrorAction SilentlyContinue
  } catch {}
} catch {
  Write-Log "FATAL: $($_.Exception.Message)"
  if (-not $NoRelaunch) {
    try {
      $exePath = Join-Path $InstallDir 'PopTrans.exe'
      if (Test-Path -LiteralPath $exePath) {
        Start-Process -FilePath $exePath -WorkingDirectory $InstallDir
      }
    } catch {}
  }
  exit 1
}
`;
}

function createUpdater({
  currentVersion,
  isPackaged = false,
  installDir,
  dataDir,
  edition = 'full',
  getProxyUrl = () => '',
  resolveProxy = null,
  onProgress = () => {},
  onQuitAndApply = () => {}
}) {
  const cleanCurrent = normalizeVersion(currentVersion || '0.0.0');
  const assetSuffix = `-win-x64-${edition}.zip`.toLowerCase();
  let isUpdating = false;
  let lastInfo = null;

  async function resolveEffectiveProxy(urlStr) {
    const manual = parseProxyUrl(getProxyUrl ? getProxyUrl() : '');
    if (manual) return manual;

    const envProxy = parseProxyUrl(process.env.HTTPS_PROXY || process.env.HTTP_PROXY || process.env.ALL_PROXY || '');
    if (envProxy) return envProxy;

    if (typeof resolveProxy === 'function') {
      try {
        const res = await resolveProxy(urlStr);
        const sys = parseProxyUrl(res);
        if (sys) return sys;
      } catch {}
    }
    return null;
  }

  async function fetchTextWithRedirects(urlStr, headers, timeoutMs = 15000, followRedirects = true, redirectCount = 0) {
    const proxy = await resolveEffectiveProxy(urlStr);
    const { res } = await openRequest(urlStr, { headers, timeoutMs, proxy });

    if (followRedirects && [301, 302, 303, 307, 308].includes(res.statusCode) && res.headers.location && redirectCount < 8) {
      const nextUrl = new URL(res.headers.location, urlStr).toString();
      res.resume();
      return fetchTextWithRedirects(nextUrl, headers, timeoutMs, followRedirects, redirectCount + 1);
    }

    return new Promise((resolve, reject) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => resolve({ status: res.statusCode, headers: res.headers, text: Buffer.concat(chunks).toString('utf8') }));
      res.on('error', reject);
    });
  }

  async function downloadFileWithRedirects(urlStr, destPath, timeoutMs = 120000, redirectCount = 0) {
    const proxy = await resolveEffectiveProxy(urlStr);
    const { res } = await openRequest(urlStr, {
      headers: {
        'User-Agent': `PopTrans/${cleanCurrent}`,
        'Accept': 'application/octet-stream, */*'
      },
      timeoutMs,
      proxy
    });

    if ([301, 302, 303, 307, 308].includes(res.statusCode) && res.headers.location && redirectCount < 8) {
      const nextUrl = new URL(res.headers.location, urlStr).toString();
      res.resume();
      return downloadFileWithRedirects(nextUrl, destPath, timeoutMs, redirectCount + 1);
    }

    if (res.statusCode !== 200) {
      res.resume();
      throw new Error(`下载更新包失败 (HTTP ${res.statusCode})`);
    }

    const totalBytes = Number(res.headers['content-length']) || 0;
    const hash = crypto.createHash('sha256');
    let downloadedBytes = 0;
    let lastEmitAt = 0;

    return new Promise((resolve, reject) => {
      const out = fs.createWriteStream(destPath);
      let settled = false;
      const fail = (err) => {
        if (settled) return;
        settled = true;
        out.destroy();
        res.destroy();
        reject(err);
      };

      res.on('data', (chunk) => {
        downloadedBytes += chunk.length;
        hash.update(chunk);
        const now = Date.now();
        if (now - lastEmitAt >= 120 || (totalBytes > 0 && downloadedBytes >= totalBytes)) {
          lastEmitAt = now;
          const percent = totalBytes > 0 ? Math.min(99, Math.round((downloadedBytes / totalBytes) * 100)) : 0;
          onProgress({
            stage: 'downloading',
            percent,
            downloadedBytes,
            totalBytes
          });
        }
      });

      res.on('error', fail);
      out.on('error', fail);
      out.on('finish', () => {
        if (settled) return;
        settled = true;
        onProgress({
          stage: 'downloading',
          percent: 100,
          downloadedBytes,
          totalBytes: totalBytes || downloadedBytes
        });
        resolve({
          downloadedBytes,
          sha256: hash.digest('hex').toLowerCase()
        });
      });

      res.pipe(out);
    });
  }

  async function checkForUpdates() {
    const checkedAt = new Date().toISOString();
    try {
      const res = await fetchTextWithRedirects(
        REPO_API_URL,
        {
          'User-Agent': `PopTrans/${cleanCurrent}`,
          'Accept': 'application/vnd.github+json'
        },
        15000,
        true
      );

      if (res.status === 200) {
        const data = JSON.parse(res.text);
        const tag = String(data.tag_name || '').trim();
        const latestVersion = normalizeVersion(tag);
        if (!latestVersion) throw new Error('无法解析最新版本号');

        const assets = Array.isArray(data.assets) ? data.assets : [];
        const asset = assets.find((a) => String(a.name || '').toLowerCase().endsWith(assetSuffix)) || null;
        let sha256 = '';
        if (asset && typeof asset.digest === 'string' && asset.digest.toLowerCase().startsWith('sha256:')) {
          sha256 = asset.digest.slice(7).trim().toLowerCase();
        }

        const info = {
          ok: true,
          hasUpdate: compareSemVer(latestVersion, cleanCurrent) > 0,
          currentVersion: cleanCurrent,
          latestVersion,
          tag: tag || `v${latestVersion}`,
          notes: String(data.body || '').trim(),
          releaseUrl: String(data.html_url || `${REPO_RELEASES_URL}/tag/${tag}`),
          downloadUrl: asset ? String(asset.browser_download_url || '') : '',
          assetName: asset ? String(asset.name || '') : '',
          size: asset ? (Number(asset.size) || 0) : 0,
          sha256,
          canSelfUpdate: Boolean(isPackaged),
          checkedAt,
          error: ''
        };
        lastInfo = info;
        return info;
      }

      // Fallback on GitHub API rate limit (403/429)
      if (res.status === 403 || res.status === 429) {
        const fb = await fetchTextWithRedirects(
          REPO_LATEST_URL,
          { 'User-Agent': `PopTrans/${cleanCurrent}` },
          15000,
          false
        );
        const loc = String(fb.headers.location || '');
        const m = loc.match(/\/releases\/tag\/([^/?#]+)/i);
        if (!m) throw new Error(`GitHub 接口限流 (HTTP ${res.status})`);
        const tag = decodeURIComponent(m[1]).trim();
        const latestVersion = normalizeVersion(tag);
        const assetName = `PopTrans-${tag}-win-x64-${edition}.zip`;
        const info = {
          ok: true,
          hasUpdate: compareSemVer(latestVersion, cleanCurrent) > 0,
          currentVersion: cleanCurrent,
          latestVersion,
          tag,
          notes: '',
          releaseUrl: `https://github.com/${REPO_OWNER}/${REPO_NAME}/releases/tag/${tag}`,
          downloadUrl: `https://github.com/${REPO_OWNER}/${REPO_NAME}/releases/download/${tag}/${assetName}`,
          assetName,
          size: 0,
          sha256: '',
          canSelfUpdate: Boolean(isPackaged),
          checkedAt,
          error: ''
        };
        lastInfo = info;
        return info;
      }

      throw new Error(`检查更新失败 (HTTP ${res.status})`);
    } catch (err) {
      return {
        ok: false,
        hasUpdate: false,
        currentVersion: cleanCurrent,
        latestVersion: '',
        tag: '',
        notes: '',
        releaseUrl: REPO_RELEASES_URL,
        downloadUrl: '',
        assetName: '',
        size: 0,
        sha256: '',
        canSelfUpdate: Boolean(isPackaged),
        checkedAt,
        error: err.message || '网络请求失败，请检查网络或代理设置'
      };
    }
  }

  async function downloadAndApplyUpdate(infoArg, opts = {}) {
    if (isUpdating) return { ok: false, error: '更新正在进行中，请稍候' };
    if (!isPackaged && !opts.allowDev) {
      return { ok: false, error: '当前为源码开发模式，请直接运行打包版或前往 Releases 下载' };
    }

    const info = infoArg || lastInfo;
    if (!info || !info.downloadUrl) {
      return { ok: false, error: '未获取到有效的更新包下载地址，请先检查更新' };
    }

    const targetInstallDir = path.resolve(opts.installDir || installDir);
    const probeFile = path.join(targetInstallDir, '.update_write_probe');
    try {
      fs.writeFileSync(probeFile, '1');
      fs.unlinkSync(probeFile);
    } catch {
      return { ok: false, error: '当前程序目录无写入权限，请移动到非系统目录或点击「前往下载」手动更新' };
    }

    isUpdating = true;
    const updateDir = path.join(dataDir, 'tmp', 'update');
    const zipPath = path.join(updateDir, info.assetName || `PopTrans-v${info.latestVersion}.zip`);
    const stageDir = path.join(updateDir, 'stage');
    const scriptPath = path.join(updateDir, '_apply_update.ps1');
    const logPath = path.join(dataDir, 'tmp', 'update.log');

    try {
      if (fs.existsSync(updateDir)) fs.rmSync(updateDir, { recursive: true, force: true });
      fs.mkdirSync(updateDir, { recursive: true });

      onProgress({ stage: 'downloading', percent: 0, downloadedBytes: 0, totalBytes: info.size || 0 });
      const dl = await downloadFileWithRedirects(info.downloadUrl, zipPath, 120000);

      if (dl.downloadedBytes < 50000) {
        throw new Error('下载的更新包体积异常，请重试');
      }
      if (info.sha256 && dl.sha256 !== info.sha256.toLowerCase()) {
        throw new Error('更新包 SHA-256 校验失败，已取消更新以确保安全');
      }

      onProgress({ stage: 'extracting', percent: 100, message: '正在校验并解压更新包...' });
      await extractZipWithPowerShell(zipPath, stageDir);

      const extractedRoot = findExtractedAppRoot(stageDir);
      if (!extractedRoot) {
        throw new Error('更新包结构异常，未找到 PopTrans.exe');
      }

      onProgress({ stage: 'applying', percent: 100, message: '即将重启并完成更新...' });
      const psScript = buildApplyScript({
        parentPid: opts.noRelaunch ? 0 : process.pid,
        installDir: targetInstallDir,
        stageRoot: extractedRoot,
        updateDir,
        logPath,
        oldVersion: cleanCurrent,
        noRelaunch: Boolean(opts.noRelaunch)
      });
      // Write UTF-8 with BOM for Windows PowerShell 5.1 compatibility
      fs.writeFileSync(scriptPath, '\uFEFF' + psScript, 'utf8');

      if (opts.noRelaunch) {
        return { ok: true, zipPath, stageDir, extractedRoot, scriptPath };
      }

      const child = spawn(
        'powershell.exe',
        ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', scriptPath],
        {
          detached: true,
          windowsHide: true,
          stdio: 'ignore'
        }
      );
      child.unref();

      await new Promise((r) => setTimeout(r, 250));
      onQuitAndApply();
      return { ok: true };
    } catch (err) {
      isUpdating = false;
      const msg = err.message || '更新失败';
      onProgress({ stage: 'error', percent: 0, message: msg });
      return { ok: false, error: msg };
    }
  }

  return {
    checkForUpdates,
    downloadAndApplyUpdate,
    getLastInfo: () => lastInfo,
    isUpdating: () => isUpdating
  };
}

module.exports = {
  normalizeVersion,
  compareSemVer,
  parseProxyUrl,
  createUpdater,
  extractZipWithPowerShell,
  findExtractedAppRoot,
  buildApplyScript,
  REPO_API_URL,
  REPO_LATEST_URL,
  REPO_RELEASES_URL
};
