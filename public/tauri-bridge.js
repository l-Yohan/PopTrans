// Tauri 2 bridge — implements the exact window.poptrans API used by index.html.
// When running inside Electron or a plain browser, this file is a no-op.
(function () {
  if (!window.__TAURI__ || !window.__TAURI__.core) return;
  if (window.poptrans && window.poptrans.isDesktop) return;

  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;
  const getCurrentWindow = window.__TAURI__.window && window.__TAURI__.window.getCurrentWindow;

  function makeEventSub(eventName, cb) {
    let unlisten = null;
    let disposed = false;
    listen(eventName, (ev) => {
      if (!disposed) cb(ev.payload);
    }).then((fn) => {
      if (disposed) fn();
      else unlisten = fn;
    }).catch(() => {});
    return () => {
      disposed = true;
      if (unlisten) unlisten();
    };
  }

  window.poptrans = {
    isDesktop: true,
    isTauri: true,
    isWebView2: false,
    bootstrap: () => invoke('app_bootstrap'),
    saveConfig: (patch) => invoke('config_save', { patch }),
    recheckHotkeys: () => invoke('hotkeys_recheck'),
    testPlugin: (payload) => invoke('plugin_test', { body: payload }),
    clearHistory: () => invoke('history_clear'),
    runOcr: (payload) => invoke('ocr_run', { body: payload }),
    startSnip: () => invoke('ocr_snip_start'),
    installRapidOcr: () => invoke('ocr_install_rapid'),
    onOcrInstallEvent: (cb) => makeEventSub('ocr:install-event', cb),
    startTranslate: (payload) => invoke('translate_start', { body: payload }),
    cancelTranslate: (reqId) => { invoke('translate_cancel', { reqId: Number(reqId) || 0 }).catch(() => {}); },
    onTranslateEvent: (cb) => makeEventSub('translate:event', cb),
    onQuickAction: (cb) => makeEventSub('app:quick-action', cb),
    notifyFrameReady: (token) => { invoke('app_frame_ready', { token: Number(token) || 0 }).catch(() => {}); },
    syncTranslatePrefs: (prefs) => { invoke('translate_prefs', { prefs }).catch(() => {}); },
    windowControl: (action, payload) => invoke('window_control', { action, payload: payload === undefined ? null : payload }),
    startResize: (direction) => { if (getCurrentWindow) getCurrentWindow().startResizeDragging(direction).catch(() => {}); },
    setModalLock: (locked) => { invoke('window_set_modal_lock', { locked: Boolean(locked) }).catch(() => {}); },
    setAutoStart: (enabled) => invoke('app_set_autostart', { enabled: Boolean(enabled) }),
    checkUpdate: () => invoke('update_check'),
    startUpdate: () => invoke('update_start'),
    onUpdateEvent: (cb) => makeEventSub('update:event', cb),
    openExternal: (url) => invoke('app_open_external', { url: String(url || '') })
  };

  // Wire frameless window dragging & 8-way resize handles.
  const bindDragAndResize = () => {
    const handle = document.getElementById('windowDragHandle');
    if (handle && getCurrentWindow) {
      handle.addEventListener('mousedown', (e) => {
        if (e.button !== 0) return;
        if (e.target.closest('button, input, select, textarea, a, .no-drag')) return;
        try {
          getCurrentWindow().startDragging().catch(() => {});
        } catch {}
      });
    }
    document.querySelectorAll('[data-resize-dir]').forEach((el) => {
      el.addEventListener('mousedown', (e) => {
        if (e.button !== 0) return;
        e.preventDefault();
        e.stopPropagation();
        const dir = el.getAttribute('data-resize-dir');
        if (dir && window.poptrans.startResize) window.poptrans.startResize(dir);
      });
    });
  };
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', bindDragAndResize, { once: true });
  } else {
    bindDragAndResize();
  }
})();
