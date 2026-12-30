const { app, BrowserWindow, globalShortcut, ipcMain, Tray, Menu, screen, nativeImage, shell, session } = require('electron');
const path = require('path');
const fs = require('fs');
const { execFile, spawn } = require('child_process');

const ROOT_DIR = path.join(__dirname, '..');
const APP_VERSION = (() => {
  try { return require(path.join(ROOT_DIR, 'package.json')).version || '2.0.0'; }
  catch { return '2.0.0'; }
})();
const RELEASES_URL = 'https://github.com/l-Yohan/PopTrans/releases';

function resolveDataDir() {
  if (!app.isPackaged) return path.join(ROOT_DIR, 'data');
  const portableDir = path.join(path.dirname(process.execPath), 'data');
  try {
    fs.mkdirSync(portableDir, { recursive: true });
    const probe = path.join(portableDir, '.write_probe');
    fs.writeFileSync(probe, '1');
    fs.unlinkSync(probe);
    return portableDir;
  } catch {
    return path.join(app.getPath('appData'), 'PopTrans', 'data');
  }
}

const DATA_DIR = resolveDataDir();
process.env.POPTRANS_DATA_DIR = DATA_DIR;

if (app.isPackaged) {
  const portableCustomDir = path.join(path.dirname(DATA_DIR), 'custom-plugins');
  process.env.POPTRANS_CUSTOM_PLUGINS_DIR = portableCustomDir;
  try {
    fs.mkdirSync(portableCustomDir, { recursive: true });
    const sampleSrc = path.join(ROOT_DIR, 'plugins', 'custom', '_example.plugin.js.txt');
    const sampleDst = path.join(portableCustomDir, '_example.plugin.js.txt');
    if (fs.existsSync(sampleSrc) && !fs.existsSync(sampleDst)) {
      fs.copyFileSync(sampleSrc, sampleDst);
    }
  } catch {}
}

const { loadConfig, saveConfig, loadHistory, addHistory, clearHistory, DEFAULT_SHORTCUTS } = require('../lib/configStore');
const { getAllPlugins, getPluginById, getPluginsMetadata, CUSTOM_DIR } = require('../plugins');
const { runWindowsLocalOcr, runAiVisionOcr } = require('../lib/ocrService');
const rapidOcr = require('../lib/rapidOcrDaemon');
const { createAutoStartManager } = require('../lib/autoStart');
const { createUpdater } = require('../lib/updater');

const HELPER_EXE = path.join(ROOT_DIR, 'bin', 'PopTransHelper.exe');
const TEMP_DIR = path.join(DATA_DIR, 'tmp');
const ICON_PATH = path.join(ROOT_DIR, 'assets', 'icon.png');
const TRAY_ICON_PATH = path.join(ROOT_DIR, 'assets', 'tray.png');
const IS_AUTOSTART = process.argv.includes('--autostart') || process.argv.includes('--hidden');
const UPDATED_FROM = (() => {
  const arg = process.argv.find((a) => /^--updated-from=/i.test(a));
  return arg ? arg.slice('--updated-from='.length).trim() : '';
})();

app.setName('PopTrans');
if (process.platform === 'win32') app.setAppUserModelId('PopTrans');

// Keep 100% of Chromium userData & cache strictly inside PopTrans's portable data directory
app.setPath('userData', path.join(DATA_DIR, 'userdata'));

// Prevent Chromium from freezing/throttling hidden popup windows or discarding GPU surfaces after idle!
app.commandLine.appendSwitch('disable-renderer-backgrounding');
app.commandLine.appendSwitch('disable-background-timer-throttling');
app.commandLine.appendSwitch('disable-backgrounding-occluded-windows');

// Enforce single instance (NEVER duplicate processes!)
const gotLock = app.requestSingleInstanceLock();
if (!gotLock) {
  app.quit();
  process.exit(0);
}

let mainWindow = null;
let snipWindow = null;
let snipWindowLoaded = false;
let snipSeq = 0;
let tray = null;
let rebuildTrayMenu = null;
let isPinned = false;
let isQuitting = false;
let activeTranslateReqId = 0;
let lastShownAt = 0;
let isHotkeyBusy = false;
let lastHotkeyAt = 0;
let lastRegisteredStatus = {};
let helperDaemon = null;
let helperDaemonReady = false;
let helperPending = null;
let helperQueue = [];
let helperBuf = '';
let helperKeepWarmTimer = null;
let revealSeq = 0;
let isRevealing = false;
let revealFallbackTimer = null;
let pendingFocusInput = false;
let activeOcrSeq = 0;
const autoStartManager = createAutoStartManager({
  isPackaged: app.isPackaged,
  execPath: process.execPath,
  rootDir: ROOT_DIR
});
let autoStartState = {
  enabled: Boolean(loadConfig().general?.autoStart),
  disabledBySystem: false,
  command: ''
};
let autoStartReadyPromise = Promise.resolve(autoStartState);
let latestUpdateInfo = null;
let updateCheckTimer = null;

function sendUpdateEvent(payload) {
  if (mainWindow && !mainWindow.isDestroyed()) {
    mainWindow.webContents.send('update:event', payload);
  }
}

const updater = createUpdater({
  currentVersion: APP_VERSION,
  isPackaged: app.isPackaged,
  installDir: path.dirname(process.execPath),
  dataDir: DATA_DIR,
  edition: 'full',
  getProxyUrl: () => loadConfig().general?.proxyUrl || '',
  resolveProxy: (url) => session.defaultSession.resolveProxy(url),
  onProgress: (ev) => sendUpdateEvent({ type: 'progress', ...ev }),
  onQuitAndApply: () => {
    isQuitting = true;
    app.quit();
  }
});

async function runUpdateCheck({ silent = false } = {}) {
  const res = await updater.checkForUpdates();
  if (res && res.ok) {
    latestUpdateInfo = res;
    if (rebuildTrayMenu) rebuildTrayMenu();
    if (res.hasUpdate) {
      sendUpdateEvent({ type: 'available', info: res });
    }
  } else if (!silent && res) {
    sendUpdateEvent({ type: 'error', error: res.error || '检查更新失败' });
  }
  return res;
}
let currentTranslatePrefs = {
  from: 'auto',
  to: loadConfig().general?.defaultTargetLang || 'zh',
  tone: 'standard'
};
const GRAB_LOG_PATH = path.join(DATA_DIR, 'grab.log');

function appendGrabLog(info) {
  try {
    ensureDir(path.dirname(GRAB_LOG_PATH));
    const line = `[${new Date().toLocaleTimeString()}] ${JSON.stringify(info)}\n`;
    let lines = [];
    if (fs.existsSync(GRAB_LOG_PATH)) {
      lines = fs.readFileSync(GRAB_LOG_PATH, 'utf8').split('\n').filter(Boolean).slice(-29);
    }
    lines.push(line.trim());
    fs.writeFileSync(GRAB_LOG_PATH, lines.join('\n') + '\n', 'utf8');
  } catch {}
}

function flushHelperQueue() {
  if (!helperDaemon || !helperDaemonReady || helperPending || helperQueue.length === 0) return;
  const item = helperQueue.shift();
  const timer = setTimeout(() => {
    if (helperPending && helperPending.timer === timer) {
      helperPending = null;
      stopHelperDaemon();
      startHelperDaemon();
      item.reject(new Error('helper timeout'));
    }
  }, item.timeoutMs);
  helperPending = { resolve: item.resolve, reject: item.reject, timer };
  try {
    helperDaemon.stdin.write(item.cmdLine + '\n');
  } catch (err) {
    clearTimeout(timer);
    helperPending = null;
    item.reject(err);
    flushHelperQueue();
  }
}

function stopHelperDaemon() {
  if (helperKeepWarmTimer) {
    clearInterval(helperKeepWarmTimer);
    helperKeepWarmTimer = null;
  }
  if (helperDaemon) {
    try { helperDaemon.kill(); } catch {}
    helperDaemon = null;
    helperDaemonReady = false;
  }
  if (helperPending) {
    clearTimeout(helperPending.timer);
    helperPending.reject(new Error('helper stopped'));
    helperPending = null;
  }
  while (helperQueue.length > 0) {
    const q = helperQueue.shift();
    q.reject(new Error('helper stopped'));
  }
}

function startHelperDaemon() {
  if (helperDaemon || !fs.existsSync(HELPER_EXE)) return;
  const child = spawn(HELPER_EXE, ['daemon'], { windowsHide: true, stdio: ['pipe', 'pipe', 'ignore'] });
  helperDaemon = child;
  helperDaemonReady = false;
  helperBuf = '';

  child.stdout.on('data', (chunk) => {
    helperBuf += chunk.toString('utf8');
    let nl;
    while ((nl = helperBuf.indexOf('\n')) !== -1) {
      const line = helperBuf.slice(0, nl).trim();
      helperBuf = helperBuf.slice(nl + 1);
      if (!line) continue;
      try {
        const msg = JSON.parse(line);
        if (msg.ready) {
          helperDaemonReady = true;
          flushHelperQueue();
          continue;
        }
        if (msg.event === 'outside-click') {
          if (!isPinned && !isQuitting && !isRevealing && (!snipWindow || !snipWindow.isVisible())) {
            hideMainWindow();
          }
          continue;
        }
        if (helperPending) {
          const p = helperPending;
          helperPending = null;
          clearTimeout(p.timer);
          p.resolve(msg);
          flushHelperQueue();
        }
      } catch {}
    }
  });

  child.on('exit', () => {
    if (helperDaemon === child) {
      helperDaemon = null;
      helperDaemonReady = false;
    }
    if (helperPending) {
      const p = helperPending;
      helperPending = null;
      clearTimeout(p.timer);
      p.reject(new Error('helper exited'));
    }
    while (helperQueue.length > 0) {
      const q = helperQueue.shift();
      q.reject(new Error('helper exited'));
    }
  });

  if (!helperKeepWarmTimer) {
    // Keep PopTransHelper.exe working set hot in RAM so waking after hours of idle is instantaneous
    helperKeepWarmTimer = setInterval(() => {
      if (helperDaemon && helperDaemonReady && !helperPending && helperQueue.length === 0) {
        callHelperDaemon('ping', 1200).catch(() => {});
      }
    }, 90000);
    if (helperKeepWarmTimer.unref) helperKeepWarmTimer.unref();
  }
}

function callHelperDaemon(cmdLine, timeoutMs = 2500) {
  return new Promise((resolve, reject) => {
    if (!helperDaemon || !helperDaemonReady) {
      const parts = cmdLine.split(' ');
      if (parts[0] === 'ping' || parts[0] === 'watch-outside' || parts[0] === 'stop-outside') {
        return resolve({ ok: false });
      }
      return runHelper([parts[0], ...(parts.length > 1 ? [cmdLine.slice(parts[0].length + 1)] : [])], timeoutMs).then(resolve, reject);
    }
    helperQueue.push({ cmdLine, timeoutMs, resolve, reject });
    flushHelperQueue();
  });
}

function getMainHwndInt() {
  if (!mainWindow || mainWindow.isDestroyed()) return null;
  const buf = mainWindow.getNativeWindowHandle();
  if (!buf) return null;
  if (buf.length >= 8 && typeof buf.readBigUInt64LE === 'function') {
    return buf.readBigUInt64LE(0).toString();
  }
  return String(buf.readUInt32LE(0));
}

function stopOutsidePoller() {
  if (helperDaemon && helperDaemonReady) {
    callHelperDaemon('stop-outside', 1200).catch(() => {});
  }
}

function startOutsidePoller() {
  if (isPinned || isQuitting || !mainWindow || mainWindow.isDestroyed()) return;
  const hwnd = getMainHwndInt();
  if (!hwnd || !helperDaemon || !helperDaemonReady) return;
  callHelperDaemon(`watch-outside ${hwnd}`, 1200).catch(() => {});
}

const SIZE_MAP = {
  compact: { width: 416, height: 572 },
  standard: { width: 468, height: 632 },
  wide: { width: 640, height: 660 }
};

function ensureDir(dir) {
  if (!fs.existsSync(dir)) fs.mkdirSync(dir, { recursive: true });
}

function runHelper(args, timeoutMs = 2000) {
  return new Promise((resolve, reject) => {
    if (!fs.existsSync(HELPER_EXE)) return reject(new Error('PopTransHelper.exe 缺失'));
    execFile(HELPER_EXE, args, { encoding: 'utf8', windowsHide: true, timeout: timeoutMs }, (err, stdout) => {
      if (err && !stdout) return reject(err);
      try { resolve(JSON.parse((stdout || '').trim())); }
      catch { reject(new Error('Helper 输出解析失败')); }
    });
  });
}

function getWindowDimensions() {
  const cfg = loadConfig();
  return SIZE_MAP[cfg.general?.windowSize] || SIZE_MAP.compact;
}

function finishReveal(token) {
  if (token !== revealSeq) return;
  clearTimeout(revealFallbackTimer);
  revealFallbackTimer = null;
  isRevealing = false;
  if (!mainWindow || mainWindow.isDestroyed()) return;
  if (!mainWindow.isVisible()) mainWindow.show();
  mainWindow.setOpacity(1);
  mainWindow.focus();
  lastShownAt = Date.now();
  if (pendingFocusInput) {
    pendingFocusInput = false;
    mainWindow.webContents.send('app:quick-action', { type: 'focus-input' });
  }
  if (!isPinned) {
    setTimeout(() => {
      if (mainWindow && !mainWindow.isDestroyed() && mainWindow.isVisible() && !isPinned && !isRevealing) {
        startOutsidePoller();
      }
    }, 120);
  }
}

ipcMain.on('app:frame-ready', (_, token) => {
  finishReveal(Number(token) || 0);
});

ipcMain.on('translate:prefs', (_, prefs) => {
  if (!prefs || typeof prefs !== 'object') return;
  if (prefs.from) currentTranslatePrefs.from = String(prefs.from);
  if (prefs.to) currentTranslatePrefs.to = String(prefs.to);
  if (prefs.tone) currentTranslatePrefs.tone = String(prefs.tone);
});

function prepareDirectTranslation(rawText) {
  const text = String(rawText || '').trim();
  const reqId = ++activeTranslateReqId;
  const config = loadConfig();
  const from = currentTranslatePrefs.from || 'auto';
  const to = currentTranslatePrefs.to || config.general?.defaultTargetLang || 'zh';
  const tone = currentTranslatePrefs.tone || 'standard';
  const activePlugins = text ? getAllPlugins(config.general?.pluginOrder).filter((plugin) => {
    const pCfg = config.plugins?.[plugin.id] || {};
    if (!pCfg.enabled) return false;
    if (typeof plugin.isApplicable === 'function' && !plugin.isApplicable(text)) return false;
    return true;
  }) : [];
  const pluginsMeta = activePlugins.map((p) => ({
    id: p.id, name: p.name, badge: p.badge, iconText: p.iconText, iconClass: p.iconClass
  }));
  return {
    reqId,
    text,
    from,
    to,
    tone,
    pluginsMeta,
    startNow() {
      if (!mainWindow || mainWindow.isDestroyed() || !text) return;
      executeTranslation({
        reqId,
        text,
        from,
        to,
        tone,
        sender: mainWindow.webContents,
        emitStart: false,
        precomputedConfig: config,
        precomputedPlugins: activePlugins
      });
    }
  };
}

// True Zero-Flicker Atomic Paint-Gated Reveal:
// Renderer paints the FINAL DOM (source text + auto-grown height + skeleton cards) at opacity 0 first,
// commits 2 rAF frames to GPU, and ONLY THEN reveals the window in ONE clean atomic frame!
function showMainWindow({ nearCursor = true, focusInput = false, clearFirst = false, translateText = null, ocrLoading = false } = {}) {
  if (!mainWindow || mainWindow.isDestroyed()) return;

  clearTimeout(revealFallbackTimer);
  revealFallbackTimer = null;
  stopOutsidePoller();
  const token = ++revealSeq;
  const alreadyVisible = mainWindow.isVisible() && mainWindow.getOpacity() > 0.5;
  pendingFocusInput = Boolean(focusInput);

  let targetBounds = null;
  if (nearCursor) {
    const cursor = screen.getCursorScreenPoint();
    const display = screen.getDisplayNearestPoint(cursor);
    const wa = display.workArea;
    const [w, h] = mainWindow.getSize();
    let x = cursor.x + 14;
    let y = cursor.y + 18;
    if (x + w > wa.x + wa.width) x = Math.max(wa.x + 8, cursor.x - w - 14);
    if (y + h > wa.y + wa.height) y = Math.max(wa.y + 8, wa.y + wa.height - h - 10);
    targetBounds = { x: Math.round(x), y: Math.round(y), width: w, height: h };
  }

  let directJob = null;
  let actionPayload = null;
  if (translateText !== null) {
    directJob = prepareDirectTranslation(translateText);
    actionPayload = {
      type: 'translate-direct',
      text: directJob.text,
      reqId: directJob.reqId,
      plugins: directJob.pluginsMeta,
      from: directJob.from,
      to: directJob.to,
      tone: directJob.tone,
      revealToken: alreadyVisible ? 0 : token
    };
  } else if (ocrLoading) {
    actionPayload = { type: 'ocr-loading', revealToken: alreadyVisible ? 0 : token };
  } else if (clearFirst) {
    actionPayload = { type: 'clear-reset', revealToken: alreadyVisible ? 0 : token };
  } else {
    actionPayload = { type: 'sync-frame', revealToken: alreadyVisible ? 0 : token };
  }

  if (!alreadyVisible) {
    isRevealing = true;
    mainWindow.setOpacity(0);
    if (mainWindow.isMinimized()) mainWindow.restore();
    if (targetBounds) mainWindow.setBounds(targetBounds, false);
    // showInactive() wakes Chromium's swap chain cleanly at opacity 0 without premature focus/DWM flash
    mainWindow.showInactive();
    mainWindow.webContents.send('app:quick-action', actionPayload);
    if (directJob) directJob.startNow();
    revealFallbackTimer = setTimeout(() => finishReveal(token), 140);
  } else {
    isRevealing = false;
    if (targetBounds) mainWindow.setBounds(targetBounds, false);
    mainWindow.webContents.send('app:quick-action', actionPayload);
    if (directJob) directJob.startNow();
    mainWindow.setOpacity(1);
    mainWindow.focus();
    lastShownAt = Date.now();
    if (focusInput) {
      pendingFocusInput = false;
      mainWindow.webContents.send('app:quick-action', { type: 'focus-input' });
    }
    if (!isPinned) {
      setTimeout(() => {
        if (mainWindow && !mainWindow.isDestroyed() && mainWindow.isVisible() && !isPinned) {
          startOutsidePoller();
        }
      }, 120);
    }
  }
}

function hideMainWindow() {
  clearTimeout(revealFallbackTimer);
  revealFallbackTimer = null;
  revealSeq++;
  isRevealing = false;
  pendingFocusInput = false;
  activeOcrSeq++;
  stopOutsidePoller();
  if (mainWindow && !mainWindow.isDestroyed() && mainWindow.isVisible()) {
    mainWindow.setOpacity(0);
    mainWindow.hide();
    // With backgroundThrottling: false, renderer clears DOM immediately while hidden so stale text never flashes
    mainWindow.webContents.send('app:quick-action', { type: 'clear-reset', revealToken: 0 });
  }
}

function createMainWindow() {
  const dims = getWindowDimensions();
  const cfg = loadConfig();
  isPinned = Boolean(cfg.general?.alwaysOnTop);

  mainWindow = new BrowserWindow({
    width: dims.width,
    height: dims.height,
    minWidth: 376,
    minHeight: 420,
    frame: false,
    transparent: true,
    hasShadow: false,
    resizable: true,
    alwaysOnTop: true,
    skipTaskbar: true,
    show: false,
    backgroundColor: '#00000000',
    icon: fs.existsSync(ICON_PATH) ? ICON_PATH : undefined,
    webPreferences: {
      preload: path.join(__dirname, 'preload.js'),
      contextIsolation: true,
      nodeIntegration: false,
      spellcheck: false,
      backgroundThrottling: false
    }
  });
  mainWindow.setAlwaysOnTop(true, 'pop-up-menu');

  mainWindow.loadFile(path.join(ROOT_DIR, 'public', 'index.html'));

  mainWindow.once('ready-to-show', () => {
    mainWindow.center();
    if (!IS_AUTOSTART) {
      showMainWindow({ nearCursor: false, focusInput: true, clearFirst: true });
    }
  });

  mainWindow.on('blur', () => {
    if (isRevealing || Date.now() - lastShownAt < 320) return;
    if (!isPinned && !isQuitting && (!snipWindow || !snipWindow.isVisible())) {
      hideMainWindow();
    }
  });

  mainWindow.on('close', (e) => {
    if (!isQuitting) {
      e.preventDefault();
      hideMainWindow();
    }
  });
}

function hideSnipWindow() {
  snipSeq++;
  if (snipWindow && !snipWindow.isDestroyed()) {
    snipWindow.setOpacity(0);
    snipWindow.hide();
    try { snipWindow.webContents.send('snip:reset'); } catch {}
  }
}

function destroySnipWindow() {
  snipSeq++;
  snipWindowLoaded = false;
  if (snipWindow && !snipWindow.isDestroyed()) {
    snipWindow.destroy();
  }
  snipWindow = null;
}

function createSnipWindow() {
  if (snipWindow && !snipWindow.isDestroyed()) return snipWindow;
  snipWindowLoaded = false;
  snipWindow = new BrowserWindow({
    width: 320,
    height: 200,
    frame: false,
    transparent: false,
    fullscreen: false,
    alwaysOnTop: true,
    skipTaskbar: true,
    resizable: false,
    movable: false,
    show: false,
    backgroundColor: '#000000',
    enableLargerThanScreen: true,
    webPreferences: {
      nodeIntegration: true,
      contextIsolation: false,
      backgroundThrottling: false
    }
  });
  snipWindow.setAlwaysOnTop(true, 'screen-saver');
  snipWindow.webContents.once('did-finish-load', () => {
    snipWindowLoaded = true;
  });
  snipWindow.loadFile(path.join(__dirname, 'snip.html'));
  snipWindow.on('closed', () => {
    snipWindow = null;
    snipWindowLoaded = false;
  });
  return snipWindow;
}

async function ensureSnipWindowReady() {
  if (!snipWindow || snipWindow.isDestroyed()) {
    createSnipWindow();
  }
  if (!snipWindowLoaded && snipWindow && !snipWindow.isDestroyed()) {
    await new Promise((resolve) => {
      if (snipWindowLoaded) return resolve();
      const t = setTimeout(resolve, 1500);
      snipWindow.webContents.once('did-finish-load', () => {
        clearTimeout(t);
        snipWindowLoaded = true;
        resolve();
      });
    });
  }
}

async function triggerSelectionTranslate() {
  const now = Date.now();
  // Strict re-entrancy lock + 360ms cooldown prevents key auto-repeat flood!
  if (isHotkeyBusy || now - lastHotkeyAt < 360) return;
  isHotkeyBusy = true;
  lastHotkeyAt = now;
  activeOcrSeq++;

  try {
    const res = await callHelperDaemon('grab-selection', 2400);
    appendGrabLog({
      changed: res?.changed,
      altDown: res?.altDown,
      retriedEsc: res?.retriedEsc,
      sent: res?.sent,
      fgClass: res?.fgClass,
      fgTitle: (res?.fgTitle || '').slice(0, 40),
      len: (res?.text || '').length
    });
    let text = (res && res.text ? res.text : '').trim();
    if (text.length > 5000) {
      text = text.slice(0, 5000);
      mainWindow.webContents.send('app:quick-action', { type: 'toast', message: '文本过长，已自动截取前 5000 字符防止卡顿' });
    }
    if (text) {
      showMainWindow({ nearCursor: true, focusInput: false, clearFirst: false, translateText: text });
    } else {
      showMainWindow({ nearCursor: true, focusInput: true, clearFirst: true });
    }
  } catch (err) {
    showMainWindow({ nearCursor: true, focusInput: true, clearFirst: true });
    mainWindow.webContents.send('app:quick-action', { type: 'toast', message: `划词未获取到文本，可直接粘贴翻译` });
  } finally {
    lastHotkeyAt = Date.now();
    isHotkeyBusy = false;
  }
}

async function triggerSnipOcr() {
  if (isHotkeyBusy) return;
  isHotkeyBusy = true;
  try {
    ensureDir(TEMP_DIR);
    const wasVisible = mainWindow && mainWindow.isVisible();
    if (wasVisible) {
      stopOutsidePoller();
      mainWindow.setOpacity(0);
      mainWindow.hide();
      await new Promise((r) => setTimeout(r, 16));
    }

    const displays = screen.getAllDisplays();
    let minX = Infinity, minY = Infinity, maxX = -Infinity, maxY = -Infinity;
    for (const d of displays) {
      minX = Math.min(minX, d.bounds.x);
      minY = Math.min(minY, d.bounds.y);
      maxX = Math.max(maxX, d.bounds.x + d.bounds.width);
      maxY = Math.max(maxY, d.bounds.y + d.bounds.height);
    }

    // Fast JPEG (~17ms & ~150KB vs 19.5MB BMP!) for instant preview while keeping 100% lossless Bitmap in memory for OCR!
    const snapFile = path.join(TEMP_DIR, `snap_${Date.now()}.jpg`);
    const [info] = await Promise.all([
      callHelperDaemon(`capture-screen ${snapFile}`, 4000),
      ensureSnipWindowReady()
    ]);

    if (!info || !info.ok || !fs.existsSync(snapFile) || !snipWindow || snipWindow.isDestroyed()) {
      hideSnipWindow();
      if (wasVisible) showMainWindow({ nearCursor: false });
      return;
    }

    const seq = ++snipSeq;
    const imgUrl = `file:///${snapFile.replace(/\\/g, '/')}?t=${Date.now()}`;
    snipWindow.setOpacity(0);
    snipWindow.setBounds({ x: minX, y: minY, width: maxX - minX, height: maxY - minY }, false);
    snipWindow.showInactive();

    await new Promise((resolve) => {
      const t = setTimeout(resolve, 180);
      const onReady = (_, readySeq) => {
        if (readySeq !== seq) return;
        ipcMain.removeListener('snip:ready', onReady);
        clearTimeout(t);
        resolve();
      };
      ipcMain.on('snip:ready', onReady);
      snipWindow.webContents.send('snip:init', { imageUrl: imgUrl, seq });
    });

    if (snipWindow && !snipWindow.isDestroyed() && seq === snipSeq) {
      snipWindow.setAlwaysOnTop(true, 'screen-saver');
      snipWindow.setOpacity(1);
      snipWindow.focus();
    }
  } catch (err) {
    hideSnipWindow();
    showMainWindow({ nearCursor: false });
    mainWindow.webContents.send('app:quick-action', { type: 'toast', message: `截图启动失败: ${err.message}` });
  } finally {
    isHotkeyBusy = false;
  }
}

function toElectronAccelerator(combo) {
  if (!combo) return '';
  return String(combo)
    .replace(/\bCtrl\b/gi, 'CommandOrControl')
    .replace(/\bMeta\b/gi, 'Super')
    .replace(/~/g, '`')
    .trim();
}

function registerGlobalShortcuts() {
  globalShortcut.unregisterAll();
  const cfg = loadConfig();
  const sc = { ...DEFAULT_SHORTCUTS, ...(cfg.shortcuts || {}) };

  const bindings = [
    { key: 'selectionTranslate', combo: sc.selectionTranslate || 'Alt+1', fn: () => triggerSelectionTranslate() },
    { key: 'ocrModal', combo: sc.ocrModal || 'Alt+2', fn: () => triggerSnipOcr() },
    {
      key: 'focusInput',
      combo: sc.focusInput || 'Alt+A',
      fn: () => {
        if (mainWindow && mainWindow.isVisible() && mainWindow.isFocused()) {
          hideMainWindow();
        } else {
          showMainWindow({ nearCursor: true, focusInput: true, clearFirst: true });
        }
      }
    }
  ];

  const status = {};
  for (const b of bindings) {
    const acc = toElectronAccelerator(b.combo);
    if (!acc || acc === 'Enter') { status[b.key] = false; continue; }
    try {
      status[b.key] = globalShortcut.register(acc, b.fn);
    } catch {
      status[b.key] = false;
    }
  }
  lastRegisteredStatus = status;
  return status;
}

async function applyAutoStart(enable) {
  const res = await autoStartManager.setEnabled(Boolean(enable));
  if (res && res.ok) {
    autoStartState = {
      enabled: Boolean(res.enabled),
      disabledBySystem: Boolean(res.disabledBySystem),
      command: res.command || ''
    };
    saveConfig({ general: { autoStart: autoStartState.enabled } });
  }
  if (rebuildTrayMenu) rebuildTrayMenu();
  if (mainWindow && !mainWindow.isDestroyed()) {
    mainWindow.webContents.send('app:quick-action', {
      type: 'autoStart-sync',
      enabled: autoStartState.enabled,
      disabledBySystem: autoStartState.disabledBySystem
    });
  }
  return res;
}

function createTray() {
  const iconImg = fs.existsSync(TRAY_ICON_PATH)
    ? nativeImage.createFromPath(TRAY_ICON_PATH)
    : nativeImage.createFromPath(ICON_PATH);

  tray = new Tray(iconImg);
  tray.setToolTip(`PopTrans v${APP_VERSION} — 极速划词翻译器`);

  const buildMenu = () => {
    const cfg = loadConfig();
    const sc = { ...DEFAULT_SHORTCUTS, ...(cfg.shortcuts || {}) };
    return Menu.buildFromTemplate([
      { label: `唤出 / 隐藏 PopTrans (${sc.focusInput || 'Alt+A'})`, click: () => (mainWindow.isVisible() ? hideMainWindow() : showMainWindow({ nearCursor: false, focusInput: true, clearFirst: true })) },
      { label: `全局划词翻译 (${sc.selectionTranslate || 'Alt+1'})`, click: () => triggerSelectionTranslate() },
      { label: `全局截图 OCR (${sc.ocrModal || 'Alt+2'})`, click: () => triggerSnipOcr() },
      { type: 'separator' },
      {
        label: '固定窗口（失焦不自动关闭）',
        type: 'checkbox',
        checked: isPinned,
        click: (item) => {
          isPinned = item.checked;
          saveConfig({ general: { alwaysOnTop: isPinned } });
          mainWindow.webContents.send('app:quick-action', { type: 'pin-sync', pinned: isPinned });
        }
      },
      {
        label: '开机自动启动（静默驻留托盘）',
        type: 'checkbox',
        checked: Boolean(autoStartState.enabled),
        click: (item) => {
          applyAutoStart(item.checked).then((res) => {
            if (!res || !res.ok) {
              if (mainWindow && !mainWindow.isDestroyed()) {
                mainWindow.webContents.send('app:quick-action', {
                  type: 'toast',
                  message: `设置开机自启失败：${res?.error || '未知错误'}`
                });
              }
            }
          }).catch(() => {});
        }
      },
      { type: 'separator' },
      (latestUpdateInfo && latestUpdateInfo.hasUpdate)
        ? {
            label: `发现新版本 v${latestUpdateInfo.latestVersion} · 点击立即更新`,
            click: () => {
              showMainWindow({ nearCursor: false, focusInput: false, clearFirst: false });
              if (mainWindow && !mainWindow.isDestroyed()) {
                mainWindow.webContents.send('app:quick-action', { type: 'open-update' });
              }
            }
          }
        : {
            label: `版本 v${APP_VERSION} · 检查更新`,
            click: () => {
              showMainWindow({ nearCursor: false, focusInput: false, clearFirst: false });
              runUpdateCheck({ silent: false }).then((res) => {
                if (!mainWindow || mainWindow.isDestroyed()) return;
                if (res && res.ok && res.hasUpdate) {
                  mainWindow.webContents.send('app:quick-action', { type: 'open-update' });
                } else if (res && res.ok) {
                  mainWindow.webContents.send('app:quick-action', { type: 'toast', message: `当前已是最新版本 v${APP_VERSION}` });
                } else {
                  mainWindow.webContents.send('app:quick-action', { type: 'toast', message: `检查更新失败：${res?.error || '请检查网络'}` });
                }
              }).catch(() => {});
            }
          },
      { label: '退出 PopTrans', click: () => { isQuitting = true; app.quit(); } }
    ]);
  };

  rebuildTrayMenu = () => tray && tray.setContextMenu(buildMenu());
  rebuildTrayMenu();
  tray.on('click', () => {
    if (mainWindow.isVisible()) hideMainWindow();
    else showMainWindow({ nearCursor: false, focusInput: true, clearFirst: true });
  });
}

// =========================================================
// IPC Handlers
// =========================================================
ipcMain.handle('app:bootstrap', () => {
  const cfg = loadConfig();
  return {
    isDesktop: true,
    version: APP_VERSION,
    releasesUrl: RELEASES_URL,
    dataDir: DATA_DIR,
    plugins: getPluginsMetadata(cfg.general?.pluginOrder),
    config: cfg,
    history: loadHistory(),
    defaultShortcuts: { ...DEFAULT_SHORTCUTS },
    customPluginDir: CUSTOM_DIR,
    pinned: isPinned,
    autoStart: autoStartState.enabled,
    autoStartBlocked: autoStartState.disabledBySystem,
    updateInfo: latestUpdateInfo,
    canSelfUpdate: app.isPackaged,
    updatedFrom: UPDATED_FROM,
    hotkeyStatus: lastRegisteredStatus
  };
});

ipcMain.handle('app:set-autostart', async (_, enabled) => applyAutoStart(Boolean(enabled)));
ipcMain.handle('update:check', () => runUpdateCheck({ silent: false }));
ipcMain.handle('update:start', async () => updater.downloadAndApplyUpdate(latestUpdateInfo));

ipcMain.handle('app:open-external', (_, url) => {
  if (/^https?:\/\//i.test(String(url || ''))) {
    shell.openExternal(String(url));
    return { ok: true };
  }
  return { ok: false };
});

ipcMain.handle('config:save', (_, patch) => {
  const saved = saveConfig(patch);
  if (patch && patch.shortcuts) {
    registerGlobalShortcuts();
    if (rebuildTrayMenu) rebuildTrayMenu();
  }
  if (patch && patch.general && patch.general.windowSize && mainWindow && !mainWindow.isDestroyed()) {
    const dims = SIZE_MAP[patch.general.windowSize] || SIZE_MAP.compact;
    mainWindow.setSize(dims.width, dims.height, false);
  }
  if (patch && patch.general && typeof patch.general.alwaysOnTop === 'boolean') {
    isPinned = patch.general.alwaysOnTop;
  }
  return { ok: true, config: saved, hotkeyStatus: lastRegisteredStatus };
});

ipcMain.handle('plugin:test', async (_, body) => {
  const plugin = getPluginById(body.pluginId);
  if (!plugin) return { ok: false, error: '未找到该插件' };
  const config = loadConfig();
  const pluginConfig = body.pluginConfig || config.plugins?.[plugin.id] || {};
  const proxyUrl = body.proxyUrl !== undefined ? body.proxyUrl : (config.general?.proxyUrl || '');
  try {
    const sampleText = plugin.wordOnly ? 'serendipity' : 'Hello, world!';
    const result = await plugin.translate({
      text: sampleText, from: 'en', to: 'zh', tone: 'standard', pluginConfig, proxyUrl
    });
    return { ok: true, preview: result.text || '连接成功', latencyMs: result.latencyMs || 0 };
  } catch (err) {
    return { ok: false, error: err.message || '测试失败' };
  }
});

ipcMain.handle('history:clear', () => ({ ok: true, history: clearHistory() }));
ipcMain.handle('ocr:snip-start', () => { triggerSnipOcr(); return { ok: true }; });

async function runFastLocalOcrViaDaemon({ imageBase64 = '', fromClipboard = false }) {
  const t0 = Date.now();
  ensureDir(TEMP_DIR);

  // 1) Prefer high-accuracy offline PP-OCRv4 (RapidOCR) when available!
  if (rapidOcr.isAvailable()) {
    const tmpFile = path.join(TEMP_DIR, `ocr_${Date.now()}_${Math.random().toString(36).slice(2, 7)}.png`);
    try {
      if (fromClipboard) {
        if (!helperDaemon || !helperDaemonReady) {
          throw new Error('helper not ready');
        }
        const saved = await callHelperDaemon(`save-clipboard-image ${tmpFile}`, 6000);
        if (!saved || !saved.ok) {
          throw new Error(saved?.error || '剪贴板里当前没有图片，请先截图（Win+Shift+S）或复制一张图片后再试。');
        }
      } else {
        if (!imageBase64) throw new Error('请提供截图图片或先截屏后再读取剪贴板');
        const m = String(imageBase64).match(/^data:(image\/[a-zA-Z0-9.+-]+);base64,(.+)$/);
        const buf = Buffer.from(m ? m[2] : String(imageBase64), 'base64');
        fs.writeFileSync(tmpFile, buf);
      }
      const res = await rapidOcr.recognizeFile(tmpFile, 12000);
      return {
        mode: 'local',
        engine: res.engine || 'PP-OCRv4 高精度离线 OCR',
        text: res.text || '',
        latencyMs: Date.now() - t0
      };
    } catch (err) {
      if (fromClipboard && /剪贴板里/.test(err.message || '')) throw err;
      // Otherwise fall through gracefully to WinRT OCR
    } finally {
      try { if (fs.existsSync(tmpFile)) fs.unlinkSync(tmpFile); } catch {}
    }
  }

  // 2) Fallback: Windows native WinRT OCR via PopTransHelper daemon
  if (!helperDaemon || !helperDaemonReady) {
    return runWindowsLocalOcr({ imageBase64, fromClipboard });
  }
  if (fromClipboard) {
    const res = await callHelperDaemon('ocr-clipboard', 10000);
    if (!res.ok) throw new Error(res.error || '本地 OCR 未识别出文字');
    return {
      mode: 'local',
      engine: `Windows 本地离线 OCR (${res.language || '系统默认'})`,
      text: res.text || '',
      latencyMs: typeof res.ocrMs === 'number' ? res.ocrMs : (Date.now() - t0)
    };
  }
  if (!imageBase64) throw new Error('请提供截图图片或先截屏后再读取剪贴板');
  const m = String(imageBase64).match(/^data:(image\/[a-zA-Z0-9.+-]+);base64,(.+)$/);
  const mime = m ? m[1] : 'image/png';
  const buf = Buffer.from(m ? m[2] : String(imageBase64), 'base64');
  const ext = mime.includes('jpeg') || mime.includes('jpg') ? '.jpg' : '.png';
  const tmpFile = path.join(TEMP_DIR, `ocr_${Date.now()}_${Math.random().toString(36).slice(2, 7)}${ext}`);
  try {
    fs.writeFileSync(tmpFile, buf);
    const res = await callHelperDaemon(`ocr-file ${tmpFile}`, 10000);
    if (!res.ok) throw new Error(res.error || '本地 OCR 未识别出文字');
    return {
      mode: 'local',
      engine: `Windows 本地离线 OCR (${res.language || '系统默认'})`,
      text: res.text || '',
      latencyMs: typeof res.ocrMs === 'number' ? res.ocrMs : (Date.now() - t0)
    };
  } finally {
    try { if (fs.existsSync(tmpFile)) fs.unlinkSync(tmpFile); } catch {}
  }
}

ipcMain.handle('ocr:run', async (_, body) => {
  const config = loadConfig();
  const mode = body.mode || config.general?.ocrMode || 'local';
  const proxyUrl = config.general?.proxyUrl || '';
  try {
    let result;
    if (mode === 'ai') {
      let imgB64 = body.imageBase64 || '';
      if (!imgB64 && body.fromClipboard && helperDaemon && helperDaemonReady) {
        const clipRes = await callHelperDaemon('clipboard-image-dataurl', 6000);
        if (!clipRes.ok) throw new Error(clipRes.error || '剪贴板里没有图片');
        imgB64 = clipRes.dataUrl || '';
      }
      result = await runAiVisionOcr({ imageBase64: imgB64, fromClipboard: !imgB64 && Boolean(body.fromClipboard), aiConfig: config.plugins?.ai_llm || {}, proxyUrl });
    } else {
      result = await runFastLocalOcrViaDaemon({ imageBase64: body.imageBase64 || '', fromClipboard: Boolean(body.fromClipboard) });
    }
    return { ok: true, ...result };
  } catch (err) {
    return { ok: false, error: err.message || 'OCR 识别失败' };
  }
});

ipcMain.handle('window:control', (_, action, payload) => {
  if (!mainWindow || mainWindow.isDestroyed()) return { ok: false };
  if (action === 'hide') hideMainWindow();
  else if (action === 'pin') {
    isPinned = typeof payload === 'boolean' ? payload : !isPinned;
    saveConfig({ general: { alwaysOnTop: isPinned } });
    if (isPinned) stopOutsidePoller();
    else if (mainWindow.isVisible()) startOutsidePoller();
    if (rebuildTrayMenu) rebuildTrayMenu();
    return { ok: true, pinned: isPinned };
  } else if (action === 'quit') {
    isQuitting = true;
    app.quit();
  }
  return { ok: true };
});

ipcMain.on('translate:cancel', (_, reqId) => {
  if (reqId === activeTranslateReqId) activeTranslateReqId++;
});

function executeTranslation({
  reqId, text, from, to, tone, sender, emitStart = true, precomputedConfig = null, precomputedPlugins = null
}) {
  const emit = (type, data) => {
    if (reqId !== activeTranslateReqId || !sender || sender.isDestroyed()) return;
    sender.send('translate:event', { reqId, type, data });
  };

  if (!text) { emit('done', { count: 0 }); return; }

  const config = precomputedConfig || loadConfig();
  const proxyUrl = config.general?.proxyUrl || '';
  const activePlugins = precomputedPlugins || getAllPlugins(config.general?.pluginOrder).filter((plugin) => {
    const pCfg = config.plugins?.[plugin.id] || {};
    if (!pCfg.enabled) return false;
    if (typeof plugin.isApplicable === 'function' && !plugin.isApplicable(text)) return false;
    return true;
  });

  if (emitStart) {
    emit('start', {
      plugins: activePlugins.map((p) => ({
        id: p.id, name: p.name, badge: p.badge, iconText: p.iconText, iconClass: p.iconClass
      }))
    });
  }

  if (activePlugins.length === 0) { emit('done', { count: 0 }); return; }

  const resultsById = new Map();
  let fastestGoodTranslation = '';

  Promise.allSettled(
    activePlugins.map(async (plugin) => {
      const pCfg = config.plugins?.[plugin.id] || {};
      try {
        const result = await plugin.translate({
          text, from, to, tone, pluginConfig: pCfg, proxyUrl,
          onChunk: (delta, accumulated) => emit('chunk', { pluginId: plugin.id, delta, accumulated })
        });
        if (result && result.skipped) { emit('skip', { pluginId: plugin.id }); return; }
        if (result && result.text) {
          resultsById.set(plugin.id, result.text);
          if (!fastestGoodTranslation) fastestGoodTranslation = result.text;
        }
        emit('result', { pluginId: plugin.id, ...result });
      } catch (err) {
        emit('plugin_error', { pluginId: plugin.id, error: err.message || '翻译失败' });
      }
    })
  ).then(() => {
    if (reqId !== activeTranslateReqId) return;
    let bestTranslation = fastestGoodTranslation;
    if ((config.general?.resultSortMode || 'custom') !== 'speed') {
      for (const p of activePlugins) {
        if (resultsById.has(p.id)) { bestTranslation = resultsById.get(p.id); break; }
      }
    }
    const history = bestTranslation ? addHistory({ src: text, dst: bestTranslation, from, to }) : null;
    emit('done', { count: activePlugins.length, history });
  });
}

ipcMain.handle('translate:start', async (event, body) => {
  const reqId = Number(body.reqId) || (++activeTranslateReqId);
  activeTranslateReqId = reqId;
  const text = String(body.text || '').trim();
  const from = body.from || 'auto';
  const to = body.to || 'zh';
  const tone = body.tone || 'standard';
  currentTranslatePrefs = { from, to, tone };

  executeTranslation({ reqId, text, from, to, tone, sender: event.sender, emitStart: true });
  return { reqId };
});

ipcMain.on('snip:cancel', () => {
  hideSnipWindow();
  callHelperDaemon('clear-screen', 1000).catch(() => {});
  cleanTempSnaps();
});

ipcMain.on('snip:complete', async (_, crop) => {
  // 0ms: instantly hide reusable snip overlay (NO destroy!) so screen unfreezes immediately
  hideSnipWindow();
  cleanTempSnaps();

  const ocrSeq = ++activeOcrSeq;
  const config = loadConfig();
  const mode = config.general?.ocrMode || 'local';
  const x = Math.max(0, Math.round(Number(crop?.x) || 0));
  const y = Math.max(0, Math.round(Number(crop?.y) || 0));
  const w = Math.max(1, Math.round(Number(crop?.w) || 1));
  const h = Math.max(1, Math.round(Number(crop?.h) || 1));

  if (mode === 'ai') {
    showMainWindow({ nearCursor: true, focusInput: false, ocrLoading: true });
    try {
      const res = await callHelperDaemon(`crop-dataurl ${x} ${y} ${w} ${h}`, 5000);
      if (ocrSeq !== activeOcrSeq || !mainWindow || mainWindow.isDestroyed()) return;
      if (!mainWindow.isVisible() && !isRevealing) return;
      if (res && res.ok && res.dataUrl) {
        mainWindow.webContents.send('app:quick-action', { type: 'ocr-image', dataUrl: res.dataUrl });
        return;
      }
      mainWindow.webContents.send('app:quick-action', { type: 'ocr-empty', message: res?.error || '截图裁剪失败' });
    } catch (err) {
      if (ocrSeq !== activeOcrSeq || !mainWindow || mainWindow.isDestroyed()) return;
      mainWindow.webContents.send('app:quick-action', { type: 'ocr-empty', message: `截图失败: ${err.message}` });
    }
    return;
  }

  // Instant visual response: reveal PopTrans immediately in "正在极速识字..." state while PP-OCRv4 runs in parallel!
  showMainWindow({ nearCursor: true, focusInput: false, ocrLoading: true });

  try {
    let text = '';
    let errMsg = '';
    if (rapidOcr.isAvailable()) {
      ensureDir(TEMP_DIR);
      const cropFile = path.join(TEMP_DIR, `crop_${Date.now()}.bmp`);
      try {
        const cropped = await callHelperDaemon(`crop-for-ocr ${x} ${y} ${w} ${h} ${cropFile}`, 5000);
        if (cropped && cropped.ok && fs.existsSync(cropFile)) {
          const ocrRes = await rapidOcr.recognizeFile(cropFile, 12000);
          text = (ocrRes && ocrRes.text ? ocrRes.text : '').trim();
        } else {
          errMsg = cropped?.error || '';
        }
      } finally {
        try { if (fs.existsSync(cropFile)) fs.unlinkSync(cropFile); } catch {}
      }
    } else {
      const res = await callHelperDaemon(`ocr-crop ${x} ${y} ${w} ${h}`, 10000);
      text = (res && res.ok && res.text ? res.text : '').trim();
      if (res && !res.ok && res.error) errMsg = res.error;
    }

    if (ocrSeq !== activeOcrSeq || !mainWindow || mainWindow.isDestroyed()) return;
    if (!mainWindow.isVisible() && !isRevealing) return;

    if (text) {
      // Zero-roundtrip instant fill & parallel translation start!
      const job = prepareDirectTranslation(text);
      mainWindow.webContents.send('app:quick-action', {
        type: 'translate-direct',
        text: job.text,
        reqId: job.reqId,
        plugins: job.pluginsMeta,
        from: job.from,
        to: job.to,
        tone: job.tone,
        revealToken: 0
      });
      job.startNow();
    } else {
      mainWindow.webContents.send('app:quick-action', { type: 'ocr-empty', message: errMsg || '未检测到文字' });
    }
  } catch (err) {
    if (ocrSeq !== activeOcrSeq || !mainWindow || mainWindow.isDestroyed()) return;
    mainWindow.webContents.send('app:quick-action', { type: 'ocr-empty', message: `OCR 识别失败: ${err.message}` });
  }
});

function cleanTempSnaps() {
  try {
    if (!fs.existsSync(TEMP_DIR)) return;
    for (const f of fs.readdirSync(TEMP_DIR)) {
      if (f.startsWith('snap_') || f.startsWith('crop_')) { try { fs.unlinkSync(path.join(TEMP_DIR, f)); } catch {} }
    }
  } catch {}
}

app.on('second-instance', () => showMainWindow({ nearCursor: false, focusInput: true, clearFirst: true }));

app.whenReady().then(() => {
  const cfg = loadConfig();
  const configFlag = typeof cfg.general?.autoStart === 'boolean'
    ? (cfg.general.autoStart ? 'true' : 'false')
    : 'unset';
  autoStartReadyPromise = autoStartManager.reconcile(configFlag).then((res) => {
    if (res && res.ok) {
      autoStartState = {
        enabled: Boolean(res.enabled),
        disabledBySystem: Boolean(res.disabledBySystem),
        command: res.command || ''
      };
      if (res.migrated || res.repaired || (res.enabled && cfg.general?.autoStart !== true)) {
        saveConfig({ general: { autoStart: res.enabled } });
      }
    }
    if (rebuildTrayMenu) rebuildTrayMenu();
    if (mainWindow && !mainWindow.isDestroyed()) {
      mainWindow.webContents.send('app:quick-action', {
        type: 'autoStart-sync',
        enabled: autoStartState.enabled,
        disabledBySystem: autoStartState.disabledBySystem
      });
    }
    return autoStartState;
  }).catch(() => autoStartState);

  startHelperDaemon();
  if (IS_AUTOSTART) {
    setTimeout(() => {
      if (!isQuitting) rapidOcr.start();
    }, 2500);
  } else {
    rapidOcr.start();
  }
  createMainWindow();
  createTray();
  registerGlobalShortcuts();
  // Pre-warm reusable snipWindow after startup so Alt+2 opens in ~40ms instead of spawning a new renderer!
  setTimeout(() => {
    if (!isQuitting && !snipWindow) createSnipWindow();
  }, IS_AUTOSTART ? 3000 : 900);

  // Silent background update check (6s after startup, then every 6 hours)
  if (cfg.general?.autoCheckUpdate !== false) {
    setTimeout(() => {
      if (!isQuitting && loadConfig().general?.autoCheckUpdate !== false) {
        runUpdateCheck({ silent: true }).catch(() => {});
      }
    }, 6000);
  }
  updateCheckTimer = setInterval(() => {
    if (!isQuitting && loadConfig().general?.autoCheckUpdate !== false) {
      runUpdateCheck({ silent: true }).catch(() => {});
    }
  }, 6 * 60 * 60 * 1000);
  if (updateCheckTimer.unref) updateCheckTimer.unref();
});

app.on('will-quit', () => {
  if (updateCheckTimer) {
    clearInterval(updateCheckTimer);
    updateCheckTimer = null;
  }
  stopOutsidePoller();
  stopHelperDaemon();
  rapidOcr.stop();
  destroySnipWindow();
  globalShortcut.unregisterAll();
  cleanTempSnaps();
});

app.on('window-all-closed', (e) => { if (!isQuitting) e.preventDefault(); });
