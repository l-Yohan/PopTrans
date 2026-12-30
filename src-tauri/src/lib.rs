mod config;
mod hotkey;
mod ocr;
mod platform;
mod rapid_ocr;
mod translators;
mod updater;

use config::{
    default_shortcuts, exe_dir, get_default_target_lang, get_ocr_mode, get_plugin_order,
    get_proxy_url, get_shortcuts, resolve_custom_plugins_dir, resolve_data_dir, ConfigStore,
};
use hotkey::{HotkeyAction, HotkeyManager};
use image::{ImageBuffer, Rgb, RgbImage};
use platform::{AutoStartStatus, CapturedScreen};
use rapid_ocr::RapidOcrManager;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::image::Image as TauriImage;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
#[cfg(target_os = "windows")]
use tauri::PhysicalSize;
use tauri::{AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, State, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_opener::OpenerExt;

const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

fn window_size_for_key(key: &str) -> (f64, f64) {
    match key {
        "standard" => (468.0, 632.0),
        "wide" => (640.0, 660.0),
        _ => (416.0, 572.0),
    }
}

#[derive(Clone)]
struct TranslatePrefs {
    from: String,
    to: String,
    tone: String,
}

struct AppRuntime {
    store: Arc<ConfigStore>,
    rapid_ocr: Arc<RapidOcrManager>,
    hotkeys: Arc<HotkeyManager>,
    custom_plugin_dir: std::path::PathBuf,
    is_pinned: AtomicBool,
    is_modal_open: AtomicBool,
    is_quitting: AtomicBool,
    is_revealing: AtomicBool,
    is_hotkey_busy: AtomicBool,
    pending_focus_input: AtomicBool,
    frontend_ready: AtomicBool,
    software_render: AtomicBool,
    is_installing_rapid_ocr: AtomicBool,
    snip_visible: AtomicBool,
    snip_loaded: AtomicBool,
    active_translate_req_id: AtomicU64,
    active_ocr_seq: AtomicU64,
    reveal_seq: AtomicU64,
    snip_seq: AtomicU64,
    window_resize_seq: AtomicU64,
    resize_save_suppress_until: Mutex<Option<Instant>>,
    focus_grace_until: Mutex<Option<Instant>>,
    last_shown_at: Mutex<Option<Instant>>,
    last_hotkey_at: Mutex<Option<Instant>>,
    prefs: Mutex<TranslatePrefs>,
    autostart: Mutex<AutoStartStatus>,
    latest_update: Mutex<Option<Value>>,
    updated_from: String,
    is_autostart_launch: bool,
    running_in_temp_archive: bool,
    outside_stop: Mutex<Option<Arc<AtomicBool>>>,
    cached_screen: Mutex<Option<CapturedScreen>>,
    webview_data_dir: Mutex<Option<std::path::PathBuf>>,
}

impl AppRuntime {
    fn set_outside_watcher(&self, app: &AppHandle) {
        self.stop_outside_watcher();
        if self.is_pinned.load(Ordering::Relaxed)
            || self.is_modal_open.load(Ordering::Relaxed)
            || self.is_quitting.load(Ordering::Relaxed)
        {
            return;
        }
        #[cfg(target_os = "windows")]
        {
            let Some(win) = app.get_webview_window("main") else {
                return;
            };
            let Ok(hwnd) = win.hwnd() else {
                return;
            };
            let stop = Arc::new(AtomicBool::new(false));
            *self.outside_stop.lock().unwrap_or_else(|e| e.into_inner()) = Some(stop.clone());
            let app_c = app.clone();
            platform::spawn_outside_click_watcher(hwnd.0 as isize, stop, move || {
                let rt = app_c.state::<Arc<AppRuntime>>();
                if !rt.is_pinned.load(Ordering::Relaxed)
                    && !rt.is_modal_open.load(Ordering::Relaxed)
                    && !rt.is_quitting.load(Ordering::Relaxed)
                    && !rt.is_revealing.load(Ordering::Relaxed)
                    && !rt.snip_visible.load(Ordering::Relaxed)
                {
                    hide_main_window(&app_c, &rt);
                }
            });
        }
        #[cfg(not(target_os = "windows"))]
        let _ = app;
    }

    fn stop_outside_watcher(&self) {
        if let Some(flag) = self
            .outside_stop
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            flag.store(true, Ordering::Relaxed);
        }
    }
}

fn prepare_direct_translation(
    rt: &AppRuntime,
    raw_text: &str,
) -> (u64, String, String, String, String, Value, Vec<Value>) {
    let text = raw_text.trim().to_string();
    let req_id = rt.active_translate_req_id.fetch_add(1, Ordering::SeqCst) + 1;
    let config = rt.store.load_config();
    let prefs = rt.prefs.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let from = if prefs.from.is_empty() {
        "auto".to_string()
    } else {
        prefs.from
    };
    let to = if prefs.to.is_empty() {
        get_default_target_lang(&config)
    } else {
        prefs.to
    };
    let tone = if prefs.tone.is_empty() {
        "standard".to_string()
    } else {
        prefs.tone
    };
    let active_plugins = translators::select_active_plugins(&config, &text);
    (req_id, text, from, to, tone, config, active_plugins)
}

fn spawn_translation_job(
    app: AppHandle,
    rt: Arc<AppRuntime>,
    req_id: u64,
    text: String,
    from: String,
    to: String,
    tone: String,
    config: Value,
    active_plugins: Vec<Value>,
    emit_start: bool,
) {
    tauri::async_runtime::spawn(async move {
        let emit_ev = |ev_type: &str, data: Value| {
            if rt.active_translate_req_id.load(Ordering::SeqCst) != req_id {
                return;
            }
            let _ = app.emit(
                "translate:event",
                json!({
                    "reqId": req_id,
                    "type": ev_type,
                    "data": data
                }),
            );
        };

        if text.is_empty() {
            emit_ev("done", json!({ "count": 0 }));
            return;
        }

        if emit_start {
            let meta_list: Vec<Value> = active_plugins
                .iter()
                .map(translators::plugin_meta_lite)
                .collect();
            emit_ev("start", json!({ "plugins": meta_list }));
        }

        if active_plugins.is_empty() {
            emit_ev("done", json!({ "count": 0 }));
            return;
        }

        let proxy_url = get_proxy_url(&config);
        let plugins_cfg = config.get("plugins").cloned().unwrap_or_else(|| json!({}));
        let sort_mode = config
            .pointer("/general/resultSortMode")
            .and_then(|v| v.as_str())
            .unwrap_or("custom")
            .to_string();

        let mut handles = Vec::new();
        for p in &active_plugins {
            let pid = p
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let p_cfg = plugins_cfg
                .get(&pid)
                .cloned()
                .unwrap_or_else(|| json!({}));
            let app_c = app.clone();
            let rt_c = rt.clone();
            let text_c = text.clone();
            let from_c = from.clone();
            let to_c = to.clone();
            let tone_c = tone.clone();
            let proxy_c = proxy_url.clone();

            handles.push(tokio::spawn(async move {
                let app_chunk = app_c.clone();
                let rt_chunk = rt_c.clone();
                let pid_chunk = pid.clone();
                let res = translators::translate_plugin(
                    &pid,
                    &text_c,
                    &from_c,
                    &to_c,
                    &tone_c,
                    &p_cfg,
                    &proxy_c,
                    Some(move |delta: &str, accumulated: &str| {
                        if rt_chunk.active_translate_req_id.load(Ordering::SeqCst) != req_id {
                            return;
                        }
                        let _ = app_chunk.emit(
                            "translate:event",
                            json!({
                                "reqId": req_id,
                                "type": "chunk",
                                "data": {
                                    "pluginId": pid_chunk,
                                    "delta": delta,
                                    "accumulated": accumulated
                                }
                            }),
                        );
                    }),
                )
                .await;

                if rt_c.active_translate_req_id.load(Ordering::SeqCst) != req_id {
                    return (pid, None::<String>);
                }
                match res {
                    Ok(val) => {
                        if val.get("skipped").and_then(|v| v.as_bool()).unwrap_or(false) {
                            let _ = app_c.emit(
                                "translate:event",
                                json!({
                                    "reqId": req_id,
                                    "type": "skip",
                                    "data": { "pluginId": pid }
                                }),
                            );
                            return (pid, None);
                        }
                        let text_res = val
                            .get("text")
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.is_empty())
                            .map(|s| s.to_string());
                        let mut data_obj = match val {
                            Value::Object(m) => m,
                            _ => serde_json::Map::new(),
                        };
                        data_obj.insert("pluginId".to_string(), Value::String(pid.clone()));
                        let _ = app_c.emit(
                            "translate:event",
                            json!({
                                "reqId": req_id,
                                "type": "result",
                                "data": Value::Object(data_obj)
                            }),
                        );
                        (pid, text_res)
                    }
                    Err(err_msg) => {
                        let _ = app_c.emit(
                            "translate:event",
                            json!({
                                "reqId": req_id,
                                "type": "plugin_error",
                                "data": { "pluginId": pid, "error": err_msg }
                            }),
                        );
                        (pid, None)
                    }
                }
            }));
        }

        let mut results_by_id: HashMap<String, String> = HashMap::new();
        let mut fastest = String::new();
        for h in handles {
            if let Ok((pid, Some(txt))) = h.await {
                if fastest.is_empty() {
                    fastest = txt.clone();
                }
                results_by_id.insert(pid, txt);
            }
        }

        if rt.active_translate_req_id.load(Ordering::SeqCst) != req_id {
            return;
        }

        let best = if sort_mode == "speed" {
            fastest
        } else {
            let mut chosen = String::new();
            for p in &active_plugins {
                if let Some(id) = p.get("id").and_then(|v| v.as_str()) {
                    if let Some(t) = results_by_id.get(id) {
                        chosen = t.clone();
                        break;
                    }
                }
            }
            if chosen.is_empty() { fastest } else { chosen }
        };

        let history = if !best.is_empty() {
            rt.store.add_history(&text, &best, &from, &to)
        } else {
            Value::Null
        };

        emit_ev(
            "done",
            json!({
                "count": active_plugins.len(),
                "history": history
            }),
        );
    });
}

fn finish_reveal(app: &AppHandle, rt: &Arc<AppRuntime>, token: u64) {
    if token != rt.reveal_seq.load(Ordering::SeqCst) {
        return;
    }
    if !rt.is_revealing.swap(false, Ordering::SeqCst) {
        return;
    }
    let extended = in_focus_grace(rt);
    let grace_ms = if extended { 1500 } else { 360 };
    let watcher_delay_ms = if extended { 600 } else { 140 };
    set_focus_grace(rt, Duration::from_millis(grace_ms));
    *rt.last_shown_at.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());

    let app_ui = app.clone();
    let rt_ui = rt.clone();
    let _ = app.run_on_main_thread(move || {
        if token != rt_ui.reveal_seq.load(Ordering::SeqCst) {
            return;
        }
        let Some(win) = app_ui.get_webview_window("main") else {
            return;
        };
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_always_on_top(true);
        platform::force_focus_window(&win);
        let _ = win.set_focus();
        *rt_ui.last_shown_at.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());

        if rt_ui.pending_focus_input.swap(false, Ordering::SeqCst) {
            let _ = app_ui.emit(
                "app:quick-action",
                json!({ "type": "focus-input", "revealToken": 0 }),
            );
        }

        if !rt_ui.is_pinned.load(Ordering::Relaxed) {
            let app_c = app_ui.clone();
            let rt_c = rt_ui.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(watcher_delay_ms));
                if let Some(w) = app_c.get_webview_window("main") {
                    if w.is_visible().unwrap_or(false)
                        && !rt_c.is_pinned.load(Ordering::Relaxed)
                        && !rt_c.is_revealing.load(Ordering::Relaxed)
                        && !in_focus_grace(&rt_c)
                    {
                        rt_c.set_outside_watcher(&app_c);
                    }
                }
            });
        }
    });
}

fn position_window_near_cursor(win: &tauri::WebviewWindow) {
    let Some((cx, cy)) = platform::get_cursor_pos() else {
        let _ = win.center();
        return;
    };
    let Ok(win_sz) = win.outer_size() else {
        return;
    };
    let w = win_sz.width as i32;
    let h = win_sz.height as i32;

    let monitor = win
        .available_monitors()
        .ok()
        .and_then(|list| {
            list.into_iter().find(|m| {
                let p = m.position();
                let s = m.size();
                cx >= p.x && cx < p.x + s.width as i32 && cy >= p.y && cy < p.y + s.height as i32
            })
        })
        .or_else(|| win.primary_monitor().ok().flatten());

    if let Some(m) = monitor {
        let wa = m.work_area();
        let mut x = cx + 14;
        let mut y = cy + 18;
        if x + w > wa.position.x + wa.size.width as i32 {
            x = (cx - w - 14).max(wa.position.x + 8);
        }
        if y + h > wa.position.y + wa.size.height as i32 {
            y = (wa.position.y + wa.size.height as i32 - h - 10).max(wa.position.y + 8);
        }
        let _ = win.set_position(PhysicalPosition::new(x, y));
    }
}

fn show_main_window(
    app: &AppHandle,
    rt: &Arc<AppRuntime>,
    near_cursor: bool,
    focus_input: bool,
    clear_first: bool,
    translate_text: Option<String>,
    ocr_loading: bool,
) {
    show_main_window_ex(
        app,
        rt,
        near_cursor,
        focus_input,
        clear_first,
        translate_text,
        ocr_loading,
        false,
    );
}

fn show_main_window_ex(
    app: &AppHandle,
    rt: &Arc<AppRuntime>,
    near_cursor: bool,
    focus_input: bool,
    clear_first: bool,
    translate_text: Option<String>,
    ocr_loading: bool,
    extended_grace: bool,
) {
    let Some(win) = app.get_webview_window("main") else {
        return;
    };
    rt.stop_outside_watcher();
    if extended_grace {
        set_focus_grace(rt, Duration::from_millis(1500));
    }
    let token = rt.reveal_seq.fetch_add(1, Ordering::SeqCst) + 1;
    let already_visible = win.is_visible().unwrap_or(false);
    rt.pending_focus_input.store(focus_input, Ordering::SeqCst);

    if near_cursor {
        position_window_near_cursor(&win);
    } else if !already_visible {
        let _ = win.center();
    }

    let mut direct_job = None;
    let payload = if let Some(raw_text) = translate_text {
        let job = prepare_direct_translation(rt, &raw_text);
        let plugins_meta: Vec<Value> = job.6.iter().map(translators::plugin_meta_lite).collect();
        let pl = json!({
            "type": "translate-direct",
            "text": job.1,
            "reqId": job.0,
            "plugins": plugins_meta,
            "from": job.2,
            "to": job.3,
            "tone": job.4,
            "revealToken": if already_visible { 0 } else { token }
        });
        direct_job = Some(job);
        pl
    } else if ocr_loading {
        json!({ "type": "ocr-loading", "revealToken": if already_visible { 0 } else { token } })
    } else if clear_first {
        json!({ "type": "clear-reset", "revealToken": if already_visible { 0 } else { token } })
    } else {
        json!({ "type": "sync-frame", "revealToken": if already_visible { 0 } else { token } })
    };

    if !already_visible {
        rt.is_revealing.store(true, Ordering::SeqCst);
        let _ = win.emit("app:quick-action", payload);
        if let Some((req_id, text, from, to, tone, cfg, plugins)) = direct_job {
            if !text.is_empty() {
                spawn_translation_job(
                    app.clone(),
                    rt.clone(),
                    req_id,
                    text,
                    from,
                    to,
                    tone,
                    cfg,
                    plugins,
                    false,
                );
            }
        }
        let fallback_ms = if rt.frontend_ready.load(Ordering::SeqCst) {
            80
        } else {
            1800
        };
        let app_fb = app.clone();
        let rt_fb = rt.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(fallback_ms));
            finish_reveal(&app_fb, &rt_fb, token);
        });
    } else {
        rt.is_revealing.store(false, Ordering::SeqCst);
        set_focus_grace(
            rt,
            Duration::from_millis(if extended_grace { 1500 } else { 360 }),
        );
        let _ = win.emit("app:quick-action", payload);
        if let Some((req_id, text, from, to, tone, cfg, plugins)) = direct_job {
            if !text.is_empty() {
                spawn_translation_job(
                    app.clone(),
                    rt.clone(),
                    req_id,
                    text,
                    from,
                    to,
                    tone,
                    cfg,
                    plugins,
                    false,
                );
            }
        }
        *rt.last_shown_at.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        let app_ui = app.clone();
        let rt_ui = rt.clone();
        let _ = app.run_on_main_thread(move || {
            if let Some(w) = app_ui.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_always_on_top(true);
                platform::force_focus_window(&w);
                let _ = w.set_focus();
            }
            *rt_ui.last_shown_at.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
            if focus_input {
                rt_ui.pending_focus_input.store(false, Ordering::SeqCst);
                let _ = app_ui.emit(
                    "app:quick-action",
                    json!({ "type": "focus-input", "revealToken": 0 }),
                );
            }
            if !rt_ui.is_pinned.load(Ordering::Relaxed) {
                rt_ui.set_outside_watcher(&app_ui);
            }
        });
    }
}

fn hide_main_window(app: &AppHandle, rt: &Arc<AppRuntime>) {
    rt.reveal_seq.fetch_add(1, Ordering::SeqCst);
    rt.is_revealing.store(false, Ordering::SeqCst);
    rt.pending_focus_input.store(false, Ordering::SeqCst);
    rt.active_ocr_seq.fetch_add(1, Ordering::SeqCst);
    rt.stop_outside_watcher();
    if let Some(win) = app.get_webview_window("main") {
        if win.is_visible().unwrap_or(false) {
            let _ = win.hide();
            let _ = app.emit(
                "app:quick-action",
                json!({ "type": "clear-reset", "revealToken": 0 }),
            );
        }
    }
}

fn ensure_snip_window(app: &AppHandle, rt: &Arc<AppRuntime>) -> Option<tauri::WebviewWindow> {
    if let Some(win) = app.get_webview_window("snip") {
        return Some(win);
    }
    #[cfg_attr(not(target_os = "windows"), allow(unused_mut))]
    let mut builder = WebviewWindowBuilder::new(app, "snip", WebviewUrl::App("snip.html".into()))
        .title("PopTrans Snip")
        .decorations(false)
        .transparent(false)
        .resizable(false)
        .visible(false)
        .inner_size(320.0, 200.0);
    #[cfg(target_os = "windows")]
    {
        let wv_dir = rt
            .webview_data_dir
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .unwrap_or_else(|| rt.store.data_dir.join("ebwebview"));
        let _ = std::fs::create_dir_all(&wv_dir);
        builder = builder.data_directory(wv_dir);
        if rt.software_render.load(Ordering::Relaxed) {
            builder = builder.additional_browser_args(
                "--disable-gpu --disable-gpu-compositing --disable-direct-composition",
            );
        }
    }
    if let Ok(win) = builder.build() {
        platform::strip_windows_frame_border(&win);
        let _ = win.set_always_on_top(true);
        let _ = win.set_skip_taskbar(true);
        let rt_c = rt.clone();
        win.on_window_event(move |ev| {
            if let WindowEvent::Destroyed = ev {
                rt_c.snip_loaded.store(false, Ordering::SeqCst);
                rt_c.snip_visible.store(false, Ordering::SeqCst);
            }
        });
        return Some(win);
    }
    None
}

fn hide_snip_window(app: &AppHandle, rt: &Arc<AppRuntime>) {
    rt.snip_seq.fetch_add(1, Ordering::SeqCst);
    rt.snip_visible.store(false, Ordering::SeqCst);
    if let Some(win) = app.get_webview_window("snip") {
        let _ = win.hide();
        let _ = win.emit("snip:reset", json!({}));
    }
}

fn trigger_selection_translate(app: AppHandle, rt: Arc<AppRuntime>) {
    {
        let mut last = rt.last_hotkey_at.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(prev) = *last {
            if prev.elapsed() < Duration::from_millis(360) {
                return;
            }
        }
        if rt.is_hotkey_busy.swap(true, Ordering::SeqCst) {
            return;
        }
        *last = Some(Instant::now());
    }
    rt.active_ocr_seq.fetch_add(1, Ordering::SeqCst);

    std::thread::spawn(move || {
        let mut text = platform::grab_selection_text().trim().to_string();
        if text.chars().count() > 5000 {
            text = text.chars().take(5000).collect();
            let _ = app.emit(
                "app:quick-action",
                json!({
                    "type": "toast",
                    "message": "文本过长，已自动截取前 5000 字符防止卡顿"
                }),
            );
        }
        if !text.is_empty() {
            show_main_window(&app, &rt, true, false, false, Some(text), false);
        } else {
            show_main_window(&app, &rt, true, true, true, None, false);
        }
        *rt.last_hotkey_at.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        rt.is_hotkey_busy.store(false, Ordering::SeqCst);
    });
}

fn trigger_snip_ocr(app: AppHandle, rt: Arc<AppRuntime>) {
    if rt.is_hotkey_busy.swap(true, Ordering::SeqCst) {
        return;
    }

    std::thread::spawn(move || {
        #[cfg(target_os = "macos")]
        {
            if let Some(win) = app.get_webview_window("main") {
                if win.is_visible().unwrap_or(false) {
                    let _ = win.hide();
                    std::thread::sleep(Duration::from_millis(30));
                }
            }
            let tmp = rt.store.temp_dir().join(format!(
                "snip_{}.png",
                chrono::Utc::now().timestamp_millis()
            ));
            match platform::capture_interactive_snip_macos(&tmp) {
                Ok(Some(cropped)) => {
                    let cfg = rt.store.load_config();
                    let mode = get_ocr_mode(&cfg);
                    if mode == "ai" {
                        if let Ok(data_url) = ocr::rgb_to_data_url(&cropped) {
                            show_main_window(&app, &rt, true, false, false, None, false);
                            let _ = app.emit(
                                "app:quick-action",
                                json!({ "type": "ocr-image", "dataUrl": data_url }),
                            );
                        }
                    } else {
                        show_main_window(&app, &rt, true, false, false, None, true);
                        let ocr_seq = rt.active_ocr_seq.fetch_add(1, Ordering::SeqCst) + 1;
                        let temp_dir = rt.store.temp_dir();
                        match ocr::run_local_ocr_best(&cropped, &rt.rapid_ocr, &temp_dir) {
                            Ok((_, text)) => {
                                if rt.active_ocr_seq.load(Ordering::SeqCst) == ocr_seq {
                                    let t = text.trim().to_string();
                                    if !t.is_empty() {
                                        let job = prepare_direct_translation(&rt, &t);
                                        let meta: Vec<Value> = job
                                            .6
                                            .iter()
                                            .map(translators::plugin_meta_lite)
                                            .collect();
                                        let _ = app.emit(
                                            "app:quick-action",
                                            json!({
                                                "type": "translate-direct",
                                                "text": job.1,
                                                "reqId": job.0,
                                                "plugins": meta,
                                                "from": job.2,
                                                "to": job.3,
                                                "tone": job.4,
                                                "revealToken": 0
                                            }),
                                        );
                                        spawn_translation_job(
                                            app.clone(),
                                            rt.clone(),
                                            job.0,
                                            job.1,
                                            job.2,
                                            job.3,
                                            job.4,
                                            job.5,
                                            job.6,
                                            false,
                                        );
                                    } else {
                                        let _ = app.emit(
                                            "app:quick-action",
                                            json!({ "type": "ocr-empty", "message": "未检测到文字" }),
                                        );
                                    }
                                }
                            }
                            Err(e) => {
                                let _ = app.emit(
                                    "app:quick-action",
                                    json!({ "type": "ocr-empty", "message": e }),
                                );
                            }
                        }
                    }
                }
                Ok(None) => {}
                Err(e) => {
                    show_main_window(&app, &rt, false, true, true, None, false);
                    let _ = app.emit(
                        "app:quick-action",
                        json!({ "type": "toast", "message": format!("截图启动失败: {}", e) }),
                    );
                }
            }
            rt.is_hotkey_busy.store(false, Ordering::SeqCst);
            return;
        }

        #[cfg(not(target_os = "macos"))]
        {
            let was_visible = app
                .get_webview_window("main")
                .and_then(|w| w.is_visible().ok())
                .unwrap_or(false);
            if was_visible {
                rt.stop_outside_watcher();
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.hide();
                }
                std::thread::sleep(Duration::from_millis(24));
            }

            let captured = match platform::capture_virtual_screen() {
                Ok(c) => c,
                Err(e) => {
                    if was_visible {
                        show_main_window(&app, &rt, false, false, false, None, false);
                    }
                    let _ = app.emit(
                        "app:quick-action",
                        json!({ "type": "toast", "message": format!("截图启动失败: {}", e) }),
                    );
                    rt.is_hotkey_busy.store(false, Ordering::SeqCst);
                    return;
                }
            };

            let x = captured.x;
            let y = captured.y;
            let w = captured.width as u32;
            let h = captured.height as u32;
            let data_url = {
                use base64::Engine;
                format!(
                    "data:image/jpeg;base64,{}",
                    base64::engine::general_purpose::STANDARD.encode(&captured.jpeg_bytes)
                )
            };
            *rt.cached_screen.lock().unwrap_or_else(|e| e.into_inner()) = Some(captured);

            let Some(snip_win) = ensure_snip_window(&app, &rt) else {
                rt.is_hotkey_busy.store(false, Ordering::SeqCst);
                return;
            };

            // Give newly created snip webview a moment to finish loading
            for _ in 0..30 {
                if rt.snip_loaded.load(Ordering::SeqCst) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(25));
            }

            let seq = rt.snip_seq.fetch_add(1, Ordering::SeqCst) + 1;
            rt.snip_visible.store(true, Ordering::SeqCst);
            let _ = snip_win.set_position(PhysicalPosition::new(x, y));
            let _ = snip_win.set_size(PhysicalSize::new(w, h));
            let _ = snip_win.emit("snip:init", json!({ "imageUrl": data_url, "seq": seq }));
            let _ = snip_win.show();
            let _ = snip_win.set_always_on_top(true);
            let _ = snip_win.set_focus();
            rt.is_hotkey_busy.store(false, Ordering::SeqCst);
        }
    });
}

fn crop_rgb(src: &RgbImage, x: i64, y: i64, w: i64, h: i64) -> RgbImage {
    let sw = src.width() as i64;
    let sh = src.height() as i64;
    let cx = x.clamp(0, (sw - 1).max(0));
    let cy = y.clamp(0, (sh - 1).max(0));
    let cw = w.clamp(1, (sw - cx).max(1));
    let ch = h.clamp(1, (sh - cy).max(1));
    let mut out = ImageBuffer::<Rgb<u8>, Vec<u8>>::new(cw as u32, ch as u32);
    for dy in 0..ch {
        for dx in 0..cw {
            out.put_pixel(dx as u32, dy as u32, *src.get_pixel((cx + dx) as u32, (cy + dy) as u32));
        }
    }
    out
}

fn rebuild_tray_menu(app: &AppHandle, rt: &Arc<AppRuntime>) {
    let Some(tray) = app.tray_by_id("main-tray") else {
        return;
    };
    let cfg = rt.store.load_config();
    let sc = get_shortcuts(&cfg);
    let sc_get = |k: &str, d: &str| {
        sc.get(k)
            .and_then(|v| v.as_str())
            .unwrap_or(d)
            .to_string()
    };

    let pinned = rt.is_pinned.load(Ordering::Relaxed);
    let autostart = rt
        .autostart
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .enabled;
    let upd = rt
        .latest_update
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();

    let hk_status = rt.hotkeys.status();
    let is_conflict = |k: &str| matches!(hk_status.get(k), Some(false));
    let fmt_hk = |k: &str, d: &str| {
        let combo = sc_get(k, d);
        if is_conflict(k) {
            format!("{} · 冲突", combo)
        } else {
            combo
        }
    };

    let mut conflict_combos: Vec<String> = Vec::new();
    for (k, d) in [
        ("selectionTranslate", "Alt+1"),
        ("ocrModal", "Alt+2"),
        ("focusInput", "Alt+A"),
    ] {
        if is_conflict(k) {
            conflict_combos.push(sc_get(k, d));
        }
    }
    let tooltip_text = if conflict_combos.is_empty() {
        format!("PopTrans v{} — 极速划词翻译器", APP_VERSION)
    } else {
        format!(
            "PopTrans v{} — 热键冲突: {}（打开设置可修改）",
            APP_VERSION,
            conflict_combos.join(" / ")
        )
    };
    let _ = tray.set_tooltip(Some(tooltip_text));

    let show_item = MenuItem::with_id(
        app,
        "tray_toggle",
        format!("唤出 / 隐藏 PopTrans ({})", fmt_hk("focusInput", "Alt+A")),
        true,
        None::<&str>,
    );
    let sel_item = MenuItem::with_id(
        app,
        "tray_sel",
        format!("全局划词翻译 ({})", fmt_hk("selectionTranslate", "Alt+1")),
        true,
        None::<&str>,
    );
    let ocr_item = MenuItem::with_id(
        app,
        "tray_ocr",
        format!("全局截图 OCR ({})", fmt_hk("ocrModal", "Alt+2")),
        true,
        None::<&str>,
    );
    let pin_item = CheckMenuItem::with_id(
        app,
        "tray_pin",
        "固定窗口（失焦不自动关闭）",
        true,
        pinned,
        None::<&str>,
    );
    let auto_item = CheckMenuItem::with_id(
        app,
        "tray_autostart",
        "开机自动启动（静默驻留托盘）",
        true,
        autostart,
        None::<&str>,
    );
    let upd_label = match upd.as_ref().and_then(|u| {
        if u.get("hasUpdate").and_then(|v| v.as_bool()).unwrap_or(false) {
            u.get("latestVersion").and_then(|v| v.as_str())
        } else {
            None
        }
    }) {
        Some(ver) => format!("发现新版本 v{} · 点击立即更新", ver),
        None => format!("版本 v{} · 检查更新", APP_VERSION),
    };
    let upd_item = MenuItem::with_id(app, "tray_update", upd_label, true, None::<&str>);
    let quit_item = MenuItem::with_id(app, "tray_quit", "退出 PopTrans", true, None::<&str>);
    let sep1 = PredefinedMenuItem::separator(app);
    let sep2 = PredefinedMenuItem::separator(app);

    if let (Ok(m1), Ok(m2), Ok(m3), Ok(s1), Ok(mp), Ok(ma), Ok(s2), Ok(mu), Ok(mq)) = (
        show_item, sel_item, ocr_item, sep1, pin_item, auto_item, sep2, upd_item, quit_item,
    ) {
        if let Ok(menu) = Menu::with_items(app, &[&m1, &m2, &m3, &s1, &mp, &ma, &s2, &mu, &mq]) {
            let _ = tray.set_menu(Some(menu));
        }
    }
}

fn bind_hotkeys(app: &AppHandle, rt: &Arc<AppRuntime>) -> HashMap<String, bool> {
    let cfg = rt.store.load_config();
    let sc = get_shortcuts(&cfg);
    let app_c = app.clone();
    let rt_c = rt.clone();
    rt.hotkeys.rebind(
        &sc,
        Arc::new(move |action| match action {
            HotkeyAction::SelectionTranslate => {
                trigger_selection_translate(app_c.clone(), rt_c.clone());
            }
            HotkeyAction::OcrSnip => {
                trigger_snip_ocr(app_c.clone(), rt_c.clone());
            }
            HotkeyAction::ToggleWindow => {
                if let Some(win) = app_c.get_webview_window("main") {
                    if win.is_visible().unwrap_or(false) && win.is_focused().unwrap_or(false) {
                        hide_main_window(&app_c, &rt_c);
                    } else {
                        show_main_window(&app_c, &rt_c, true, true, true, None, false);
                    }
                }
            }
        }),
    )
}

fn run_update_check_async(app: AppHandle, rt: Arc<AppRuntime>, silent: bool) {
    tauri::async_runtime::spawn(async move {
        let proxy = get_proxy_url(&rt.store.load_config());
        let res = updater::check_for_updates(APP_VERSION, &proxy).await;
        if res.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
            *rt.latest_update.lock().unwrap_or_else(|e| e.into_inner()) = Some(res.clone());
            rebuild_tray_menu(&app, &rt);
            if res
                .get("hasUpdate")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                let _ = app.emit("update:event", json!({ "type": "available", "info": res }));
            }
        } else if !silent {
            let err = res
                .get("error")
                .and_then(|v| v.as_str())
                .unwrap_or("检查更新失败");
            let _ = app.emit("update:event", json!({ "type": "error", "error": err }));
        }
    });
}

fn apply_autostart_setting(app: &AppHandle, rt: &Arc<AppRuntime>, enable: bool) -> Value {
    #[cfg(target_os = "macos")]
    let res = {
        use tauri_plugin_autostart::ManagerExt;
        let mgr = app.autolaunch();
        let r = if enable { mgr.enable() } else { mgr.disable() };
        r.map(|_| AutoStartStatus {
            enabled: mgr.is_enabled().unwrap_or(enable),
            disabled_by_system: false,
        })
        .map_err(|e| e.to_string())
    };
    #[cfg(not(target_os = "macos"))]
    let res = platform::set_autostart(enable);

    match res {
        Ok(st) => {
            *rt.autostart.lock().unwrap_or_else(|e| e.into_inner()) = st.clone();
            rt.store
                .save_config(&json!({ "general": { "autoStart": st.enabled } }));
            rebuild_tray_menu(app, rt);
            let _ = app.emit(
                "app:quick-action",
                json!({
                    "type": "autoStart-sync",
                    "enabled": st.enabled,
                    "disabledBySystem": st.disabled_by_system
                }),
            );
            json!({
                "ok": true,
                "enabled": st.enabled,
                "disabledBySystem": st.disabled_by_system
            })
        }
        Err(e) => json!({ "ok": false, "error": e }),
    }
}

// =========================================================
// Tauri Commands
// =========================================================
#[tauri::command]
fn app_bootstrap(rt: State<'_, Arc<AppRuntime>>) -> Value {
    let cfg = rt.store.load_config();
    let order = get_plugin_order(&cfg);
    let autostart = rt.autostart.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let upd = rt
        .latest_update
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let hotkey_status = rt.hotkeys.status();

    json!({
        "isDesktop": true,
        "isTauri": true,
        "version": APP_VERSION,
        "releasesUrl": updater::REPO_RELEASES_URL,
        "dataDir": rt.store.data_dir.to_string_lossy(),
        "plugins": translators::get_plugins_metadata(&order),
        "config": cfg,
        "history": rt.store.load_history(),
        "defaultShortcuts": default_shortcuts(),
        "customPluginDir": rt.custom_plugin_dir.to_string_lossy(),
        "pinned": rt.is_pinned.load(Ordering::Relaxed),
        "autoStart": autostart.enabled,
        "autoStartBlocked": autostart.disabled_by_system,
        "updateInfo": upd,
        "canSelfUpdate": cfg!(target_os = "windows"),
        "updatedFrom": rt.updated_from,
        "hotkeyStatus": hotkey_status,
        "rapidOcrAvailable": rt.rapid_ocr.is_available(),
        "softwareRender": rt.software_render.load(Ordering::Relaxed),
        "runningInTempArchive": rt.running_in_temp_archive,
        "platform": std::env::consts::OS
    })
}

fn set_focus_grace(rt: &AppRuntime, dur: Duration) {
    if let Ok(mut g) = rt.focus_grace_until.lock() {
        let next = Instant::now() + dur;
        *g = Some(match *g {
            Some(prev) if prev > next => prev,
            _ => next,
        });
    }
}

fn in_focus_grace(rt: &AppRuntime) -> bool {
    rt.focus_grace_until
        .lock()
        .ok()
        .and_then(|g| *g)
        .map(|until| Instant::now() < until)
        .unwrap_or(false)
}

fn suppress_resize_save(rt: &AppRuntime, dur: Duration) {
    if let Ok(mut g) = rt.resize_save_suppress_until.lock() {
        let next = Instant::now() + dur;
        *g = Some(match *g {
            Some(prev) if prev > next => prev,
            _ => next,
        });
    }
}

fn is_resize_save_suppressed(rt: &AppRuntime) -> bool {
    rt.resize_save_suppress_until
        .lock()
        .ok()
        .and_then(|g| *g)
        .map(|until| Instant::now() < until)
        .unwrap_or(false)
}

#[tauri::command]
fn config_save(app: AppHandle, rt: State<'_, Arc<AppRuntime>>, patch: Value) -> Value {
    let mut final_patch = patch.clone();
    let explicit_preset = patch.pointer("/general/windowSize").and_then(|v| v.as_str());
    let custom_w_is_set = patch
        .pointer("/general/customWindowWidth")
        .map(|v| v.is_number())
        .unwrap_or(false);
    if explicit_preset.is_some() && !custom_w_is_set {
        if let Some(gen_obj) = final_patch
            .get_mut("general")
            .and_then(|g| g.as_object_mut())
        {
            gen_obj.insert("customWindowWidth".to_string(), Value::Null);
            gen_obj.insert("customWindowHeight".to_string(), Value::Null);
        }
    }
    let saved = rt.store.save_config(&final_patch);
    if patch.get("shortcuts").is_some() {
        bind_hotkeys(&app, &rt);
        rebuild_tray_menu(&app, &rt);
    }
    if let Some(sz_key) = explicit_preset {
        if !custom_w_is_set {
            suppress_resize_save(&rt, Duration::from_millis(500));
            if let Some(win) = app.get_webview_window("main") {
                let (w, h) = window_size_for_key(sz_key);
                let _ = win.set_size(LogicalSize::new(w, h));
            }
        }
    }
    if let Some(pinned) = patch.pointer("/general/alwaysOnTop").and_then(|v| v.as_bool()) {
        rt.is_pinned.store(pinned, Ordering::Relaxed);
        rebuild_tray_menu(&app, &rt);
    }
    json!({
        "ok": true,
        "config": saved,
        "hotkeyStatus": rt.hotkeys.status()
    })
}

#[tauri::command]
fn hotkeys_recheck(app: AppHandle, rt: State<'_, Arc<AppRuntime>>) -> Value {
    let st = bind_hotkeys(&app, &rt);
    rebuild_tray_menu(&app, &rt);
    json!({
        "ok": true,
        "hotkeyStatus": st
    })
}

#[tauri::command]
async fn plugin_test(rt: State<'_, Arc<AppRuntime>>, body: Value) -> Result<Value, String> {
    let plugin_id = body.get("pluginId").and_then(|v| v.as_str()).unwrap_or("");
    if plugin_id.is_empty() {
        return Ok(json!({ "ok": false, "error": "未找到该插件" }));
    }
    let cfg = rt.store.load_config();
    let plugin_cfg = body
        .get("pluginConfig")
        .cloned()
        .or_else(|| cfg.pointer(&format!("/plugins/{}", plugin_id)).cloned())
        .unwrap_or_else(|| json!({}));
    let proxy_url = body
        .get("proxyUrl")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| get_proxy_url(&cfg));
    let sample_text = if plugin_id == "dict_free" {
        "serendipity"
    } else {
        "Hello, world!"
    };
    match translators::translate_plugin(
        plugin_id,
        sample_text,
        "en",
        "zh",
        "standard",
        &plugin_cfg,
        &proxy_url,
        None::<fn(&str, &str)>,
    )
    .await
    {
        Ok(res) => Ok(json!({
            "ok": true,
            "preview": res.get("text").and_then(|v| v.as_str()).unwrap_or("连接成功"),
            "latencyMs": res.get("latencyMs").and_then(|v| v.as_u64()).unwrap_or(0)
        })),
        Err(e) => Ok(json!({ "ok": false, "error": e })),
    }
}

#[tauri::command]
fn history_clear(rt: State<'_, Arc<AppRuntime>>) -> Value {
    json!({
        "ok": true,
        "history": rt.store.clear_history()
    })
}

#[tauri::command]
async fn ocr_run(rt: State<'_, Arc<AppRuntime>>, body: Value) -> Result<Value, String> {
    let cfg = rt.store.load_config();
    let mode = body
        .get("mode")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| get_ocr_mode(&cfg));
    let proxy_url = get_proxy_url(&cfg);
    let image_b64 = body
        .get("imageBase64")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let from_clipboard = body
        .get("fromClipboard")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    if mode == "ai" {
        let ai_cfg = cfg.pointer("/plugins/ai_llm").cloned().unwrap_or_else(|| json!({}));
        let data_url = if !image_b64.is_empty() {
            image_b64
        } else if from_clipboard {
            match tokio::task::spawn_blocking(platform::read_clipboard_image_rgb)
                .await
                .map_err(|e| e.to_string())?
            {
                Ok(rgb) => ocr::rgb_to_data_url(&rgb)?,
                Err(e) => return Ok(json!({ "ok": false, "error": e })),
            }
        } else {
            return Ok(json!({ "ok": false, "error": "请粘贴或上传一张图片" }));
        };
        return match ocr::run_ai_vision_ocr(&data_url, &ai_cfg, &proxy_url).await {
            Ok(mut val) => {
                if let Value::Object(ref mut m) = val {
                    m.insert("ok".to_string(), Value::Bool(true));
                }
                Ok(val)
            }
            Err(e) => Ok(json!({ "ok": false, "error": e })),
        };
    }

    let t0 = Instant::now();
    let rapid = rt.rapid_ocr.clone();
    let temp_dir = rt.store.temp_dir();
    let local_res = tokio::task::spawn_blocking(move || -> Result<(String, String), String> {
        let rgb = if from_clipboard {
            platform::read_clipboard_image_rgb()?
        } else {
            if image_b64.is_empty() {
                return Err("请提供截图图片或先截屏后再读取剪贴板".to_string());
            }
            let (_, _, img) = ocr::decode_data_url_to_rgb(&image_b64)?;
            img
        };
        ocr::run_local_ocr_best(&rgb, &rapid, &temp_dir)
    })
    .await
    .map_err(|e| e.to_string())?;

    match local_res {
        Ok((engine, text)) => Ok(json!({
            "ok": true,
            "mode": "local",
            "engine": engine,
            "text": text,
            "latencyMs": t0.elapsed().as_millis() as u64
        })),
        Err(e) => Ok(json!({ "ok": false, "error": e })),
    }
}

#[tauri::command]
fn ocr_snip_start(app: AppHandle, rt: State<'_, Arc<AppRuntime>>) -> Value {
    trigger_snip_ocr(app, rt.inner().clone());
    json!({ "ok": true })
}

#[tauri::command]
async fn ocr_install_rapid(app: AppHandle, rt: State<'_, Arc<AppRuntime>>) -> Result<Value, String> {
    if rt.is_installing_rapid_ocr.swap(true, Ordering::SeqCst) {
        return Ok(json!({ "ok": false, "error": "正在下载安装 RapidOCR，请稍候..." }));
    }
    let proxy = get_proxy_url(&rt.store.load_config());
    let data_dir = rt.store.data_dir.clone();
    let app_c = app.clone();
    let res = rapid_ocr::install_rapid_ocr_windows(&data_dir, &proxy, move |ev| {
        let _ = app_c.emit("ocr:install-event", ev);
    })
    .await;
    rt.is_installing_rapid_ocr.store(false, Ordering::SeqCst);

    match res {
        Ok(()) => {
            let rapid = rt.rapid_ocr.clone();
            std::thread::spawn(move || {
                rapid.warmup();
            });
            Ok(json!({
                "ok": true,
                "rapidOcrAvailable": rt.rapid_ocr.is_available()
            }))
        }
        Err(e) => {
            let _ = app.emit(
                "ocr:install-event",
                json!({ "stage": "error", "error": e }),
            );
            Ok(json!({ "ok": false, "error": e }))
        }
    }
}

#[tauri::command]
fn translate_start(rt: State<'_, Arc<AppRuntime>>, app: AppHandle, body: Value) -> Value {
    let req_id = body
        .get("reqId")
        .and_then(|v| v.as_u64())
        .unwrap_or_else(|| rt.active_translate_req_id.fetch_add(1, Ordering::SeqCst) + 1);
    rt.active_translate_req_id.store(req_id, Ordering::SeqCst);

    let text = body
        .get("text")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let from = body
        .get("from")
        .and_then(|v| v.as_str())
        .unwrap_or("auto")
        .to_string();
    let to = body
        .get("to")
        .and_then(|v| v.as_str())
        .unwrap_or("zh")
        .to_string();
    let tone = body
        .get("tone")
        .and_then(|v| v.as_str())
        .unwrap_or("standard")
        .to_string();

    *rt.prefs.lock().unwrap_or_else(|e| e.into_inner()) = TranslatePrefs {
        from: from.clone(),
        to: to.clone(),
        tone: tone.clone(),
    };

    let cfg = rt.store.load_config();
    let active_plugins = translators::select_active_plugins(&cfg, &text);
    spawn_translation_job(
        app,
        rt.inner().clone(),
        req_id,
        text,
        from,
        to,
        tone,
        cfg,
        active_plugins,
        true,
    );
    json!({ "reqId": req_id })
}

#[tauri::command]
fn translate_cancel(rt: State<'_, Arc<AppRuntime>>, req_id: u64) {
    if rt.active_translate_req_id.load(Ordering::SeqCst) == req_id {
        rt.active_translate_req_id.fetch_add(1, Ordering::SeqCst);
    }
}

#[tauri::command]
fn translate_prefs(rt: State<'_, Arc<AppRuntime>>, prefs: Value) {
    let mut g = rt.prefs.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(f) = prefs.get("from").and_then(|v| v.as_str()) {
        g.from = f.to_string();
    }
    if let Some(t) = prefs.get("to").and_then(|v| v.as_str()) {
        g.to = t.to_string();
    }
    if let Some(tn) = prefs.get("tone").and_then(|v| v.as_str()) {
        g.tone = tn.to_string();
    }
}

#[tauri::command]
fn app_frame_ready(app: AppHandle, rt: State<'_, Arc<AppRuntime>>, token: u64) {
    rt.frontend_ready.store(true, Ordering::SeqCst);
    let effective_token = if token == 0 {
        rt.reveal_seq.load(Ordering::SeqCst)
    } else {
        token
    };
    if effective_token > 0 {
        finish_reveal(&app, rt.inner(), effective_token);
    }
}

#[tauri::command]
fn window_set_modal_lock(app: AppHandle, rt: State<'_, Arc<AppRuntime>>, locked: bool) {
    rt.is_modal_open.store(locked, Ordering::Relaxed);
    if locked {
        rt.stop_outside_watcher();
    } else if !rt.is_pinned.load(Ordering::Relaxed) {
        if let Some(win) = app.get_webview_window("main") {
            if win.is_visible().unwrap_or(false) {
                rt.set_outside_watcher(&app);
            }
        }
    }
}

#[tauri::command]
fn window_control(
    app: AppHandle,
    rt: State<'_, Arc<AppRuntime>>,
    action: String,
    payload: Option<Value>,
) -> Value {
    match action.as_str() {
        "hide" => {
            hide_main_window(&app, rt.inner());
            json!({ "ok": true })
        }
        "pin" => {
            let next = payload
                .and_then(|v| v.as_bool())
                .unwrap_or_else(|| !rt.is_pinned.load(Ordering::Relaxed));
            rt.is_pinned.store(next, Ordering::Relaxed);
            rt.store
                .save_config(&json!({ "general": { "alwaysOnTop": next } }));
            if next {
                rt.stop_outside_watcher();
            } else {
                rt.set_outside_watcher(&app);
            }
            rebuild_tray_menu(&app, rt.inner());
            json!({ "ok": true, "pinned": next })
        }
        "quit" => {
            rt.is_quitting.store(true, Ordering::SeqCst);
            rt.hotkeys.stop();
            rt.rapid_ocr.stop();
            app.exit(0);
            json!({ "ok": true })
        }
        _ => json!({ "ok": false }),
    }
}

#[tauri::command]
fn app_set_autostart(app: AppHandle, rt: State<'_, Arc<AppRuntime>>, enabled: bool) -> Value {
    apply_autostart_setting(&app, rt.inner(), enabled)
}

#[tauri::command]
async fn update_check(app: AppHandle, rt: State<'_, Arc<AppRuntime>>) -> Result<Value, String> {
    let proxy = get_proxy_url(&rt.store.load_config());
    let res = updater::check_for_updates(APP_VERSION, &proxy).await;
    if res.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
        *rt.latest_update.lock().unwrap_or_else(|e| e.into_inner()) = Some(res.clone());
        rebuild_tray_menu(&app, rt.inner());
        if res
            .get("hasUpdate")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            let _ = app.emit("update:event", json!({ "type": "available", "info": res }));
        }
    } else {
        let err = res
            .get("error")
            .and_then(|v| v.as_str())
            .unwrap_or("检查更新失败");
        let _ = app.emit("update:event", json!({ "type": "error", "error": err }));
    }
    Ok(res)
}

#[tauri::command]
async fn update_start(app: AppHandle, rt: State<'_, Arc<AppRuntime>>) -> Result<Value, String> {
    let info = rt
        .latest_update
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let Some(info_val) = info else {
        return Ok(json!({ "ok": false, "error": "请先检查更新" }));
    };
    let proxy = get_proxy_url(&rt.store.load_config());
    let install_dir = exe_dir();
    let data_dir = rt.store.data_dir.clone();
    let app_c = app.clone();
    match updater::download_and_apply_update(
        &info_val,
        APP_VERSION,
        &data_dir,
        &install_dir,
        &proxy,
        move |ev| {
            let mut obj = match ev {
                Value::Object(m) => m,
                _ => serde_json::Map::new(),
            };
            obj.insert("type".to_string(), Value::String("progress".to_string()));
            let _ = app_c.emit("update:event", Value::Object(obj));
        },
    )
    .await
    {
        Ok(()) => {
            #[cfg(target_os = "windows")]
            {
                rt.is_quitting.store(true, Ordering::SeqCst);
                rt.hotkeys.stop();
                rt.rapid_ocr.stop();
                app.exit(0);
            }
            Ok(json!({ "ok": true }))
        }
        Err(e) => {
            let _ = app.emit(
                "update:event",
                json!({ "type": "progress", "stage": "error", "percent": 0, "message": e }),
            );
            Ok(json!({ "ok": false, "error": e }))
        }
    }
}

#[tauri::command]
fn app_open_external(app: AppHandle, url: String) -> Value {
    let trimmed = url.trim();
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        let _ = app.opener().open_url(trimmed, None::<&str>);
        return json!({ "ok": true });
    }
    json!({ "ok": false })
}

#[tauri::command]
fn snip_ready(rt: State<'_, Arc<AppRuntime>>, _seq: u64) {
    rt.snip_loaded.store(true, Ordering::SeqCst);
}

#[tauri::command]
fn snip_cancel(app: AppHandle, rt: State<'_, Arc<AppRuntime>>) {
    hide_snip_window(&app, rt.inner());
    *rt.cached_screen.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

#[tauri::command]
fn snip_complete(app: AppHandle, rt: State<'_, Arc<AppRuntime>>, x: f64, y: f64, w: f64, h: f64) {
    hide_snip_window(&app, rt.inner());
    let screen = rt
        .cached_screen
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
    let Some(cap) = screen else {
        show_main_window(&app, rt.inner(), false, true, true, None, false);
        return;
    };

    let cropped = crop_rgb(&cap.image, x.round() as i64, y.round() as i64, w.round() as i64, h.round() as i64);
    let ocr_seq = rt.active_ocr_seq.fetch_add(1, Ordering::SeqCst) + 1;
    let cfg = rt.store.load_config();
    let mode = get_ocr_mode(&cfg);

    if mode == "ai" {
        show_main_window(&app, rt.inner(), true, false, false, None, true);
        let app_c = app.clone();
        let rt_c = rt.inner().clone();
        std::thread::spawn(move || {
            if rt_c.active_ocr_seq.load(Ordering::SeqCst) != ocr_seq {
                return;
            }
            match ocr::rgb_to_data_url(&cropped) {
                Ok(data_url) => {
                    let _ = app_c.emit(
                        "app:quick-action",
                        json!({ "type": "ocr-image", "dataUrl": data_url }),
                    );
                }
                Err(e) => {
                    let _ = app_c.emit(
                        "app:quick-action",
                        json!({ "type": "ocr-empty", "message": e }),
                    );
                }
            }
        });
        return;
    }

    show_main_window(&app, rt.inner(), true, false, false, None, true);
    let app_c = app.clone();
    let rt_c = rt.inner().clone();
    let rapid = rt.rapid_ocr.clone();
    let temp_dir = rt.store.temp_dir();
    std::thread::spawn(move || {
        let res = ocr::run_local_ocr_best(&cropped, &rapid, &temp_dir);
        if rt_c.active_ocr_seq.load(Ordering::SeqCst) != ocr_seq {
            return;
        }
        match res {
            Ok((_, text)) => {
                let t = text.trim().to_string();
                if !t.is_empty() {
                    let job = prepare_direct_translation(&rt_c, &t);
                    let meta: Vec<Value> = job
                        .6
                        .iter()
                        .map(translators::plugin_meta_lite)
                        .collect();
                    let _ = app_c.emit(
                        "app:quick-action",
                        json!({
                            "type": "translate-direct",
                            "text": job.1,
                            "reqId": job.0,
                            "plugins": meta,
                            "from": job.2,
                            "to": job.3,
                            "tone": job.4,
                            "revealToken": 0
                        }),
                    );
                    spawn_translation_job(
                        app_c.clone(),
                        rt_c.clone(),
                        job.0,
                        job.1,
                        job.2,
                        job.3,
                        job.4,
                        job.5,
                        job.6,
                        false,
                    );
                } else {
                    let _ = app_c.emit(
                        "app:quick-action",
                        json!({ "type": "ocr-empty", "message": "未检测到文字" }),
                    );
                }
            }
            Err(e) => {
                let _ = app_c.emit(
                    "app:quick-action",
                    json!({ "type": "ocr-empty", "message": format!("OCR 识别失败: {}", e) }),
                );
            }
        }
    });
}

#[cfg(target_os = "windows")]
fn copy_dir_recursive(src: &std::path::Path, dst: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let target = dst.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir_recursive(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn migrate_and_cleanup_legacy_install(
    install_dir: &std::path::Path,
    data_dir: &std::path::Path,
) {
    // Safety guard: never touch a development workspace.
    if install_dir.join("package.json").exists() || install_dir.join("src-tauri").exists() {
        return;
    }

    // 1. Migrate legacy Electron Full PP-OCRv4 (RapidOCR) into data/rapidocr
    let legacy_rapid_dir = install_dir
        .join("resources")
        .join("app")
        .join("bin")
        .join("rapidocr");
    let legacy_rapid_exe = legacy_rapid_dir.join("RapidOCR-json.exe");
    let target_rapid_dir = data_dir.join("rapidocr");
    let target_rapid_exe = target_rapid_dir.join("RapidOCR-json.exe");

    if legacy_rapid_exe.is_file() && !target_rapid_exe.is_file() {
        let _ = std::fs::create_dir_all(data_dir);
        if std::fs::rename(&legacy_rapid_dir, &target_rapid_dir).is_err() {
            let _ = copy_dir_recursive(&legacy_rapid_dir, &target_rapid_dir);
        }
    }

    let can_remove_resources = !legacy_rapid_exe.is_file() || target_rapid_exe.is_file();

    // 2. Remove known legacy directories (never touch data, custom-plugins, or assets)
    if can_remove_resources {
        let _ = std::fs::remove_dir_all(install_dir.join("resources"));
    }
    for dir_name in ["locales", "swiftshader", "public"] {
        let p = install_dir.join(dir_name);
        if p.is_dir() {
            let _ = std::fs::remove_dir_all(p);
        }
    }

    // 3. Remove known legacy Electron Full & Lite files
    let legacy_files = [
        // Electron Full
        "chrome_100_percent.pak",
        "chrome_200_percent.pak",
        "d3dcompiler_47.dll",
        "ffmpeg.dll",
        "icudtl.dat",
        "libEGL.dll",
        "libGLESv2.dll",
        "LICENSE",
        "LICENSES.chromium.html",
        "resources.pak",
        "snapshot_blob.bin",
        "v8_context_snapshot.bin",
        "version",
        "vk_swiftshader.dll",
        "vk_swiftshader_icd.json",
        "vulkan-1.dll",
        // Lite (keep WinBob.exe compatibility forwarder for old v2.x shortcuts)
        "Microsoft.Web.WebView2.Core.dll",
        "Microsoft.Web.WebView2.WinForms.dll",
        "WebView2Loader.dll",
        "PopTrans.exe.config",
        "version.txt",
    ];
    for file_name in legacy_files {
        let p = install_dir.join(file_name);
        if p.is_file() {
            let _ = std::fs::remove_file(p);
        }
    }
}

fn write_startup_error_log(data_dir: &std::path::Path, detail: &str) -> std::path::PathBuf {
    let ts = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    let entry = format!("[{}] v{} {}\n", ts, APP_VERSION, detail);
    let primary = data_dir.join("tmp").join("startup-error.log");
    if let Some(parent) = primary.parent() {
        if std::fs::create_dir_all(parent).is_ok() {
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&primary)
            {
                if f.write_all(entry.as_bytes()).is_ok() {
                    return primary;
                }
            }
        }
    }
    let fallback = std::env::temp_dir().join("poptrans-startup-error.log");
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&fallback)
    {
        let _ = f.write_all(entry.as_bytes());
    }
    fallback
}

fn build_main_window_with_fallback(
    app: &tauri::App,
    data_dir: &std::path::Path,
    w: f64,
    h: f64,
    prefer_software: bool,
) -> Result<(tauri::WebviewWindow, Option<std::path::PathBuf>, bool), String> {
    #[cfg(target_os = "windows")]
    let candidates: Vec<Option<std::path::PathBuf>> = {
        let mut list = vec![Some(data_dir.join("ebwebview"))];
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            list.push(Some(
                std::path::PathBuf::from(local)
                    .join("PopTrans")
                    .join("EBWebView"),
            ));
        }
        list.push(Some(std::env::temp_dir().join("PopTrans-EBWebView")));
        list.push(None);
        list
    };
    #[cfg(not(target_os = "windows"))]
    let candidates: Vec<Option<std::path::PathBuf>> = {
        let _ = data_dir;
        vec![None]
    };

    #[cfg(target_os = "windows")]
    let modes: Vec<bool> = if prefer_software {
        vec![true]
    } else {
        vec![false, true]
    };
    #[cfg(not(target_os = "windows"))]
    let modes: Vec<bool> = vec![prefer_software];

    let mut errors: Vec<String> = Vec::new();
    for use_software in modes {
        let mode_label = if use_software { "sw" } else { "gpu" };
        for cand in &candidates {
            if let Some(existing) = app.get_webview_window("main") {
                let _ = existing.destroy();
            }
            #[cfg_attr(not(target_os = "windows"), allow(unused_mut))]
            let mut win_builder =
                WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                    .title("PopTrans")
                    .inner_size(w, h)
                    .min_inner_size(376.0, 420.0)
                    .decorations(false)
                    .transparent(!use_software)
                    .shadow(false)
                    .resizable(true)
                    .center()
                    .visible(false)
                    .disable_drag_drop_handler();
            #[cfg(target_os = "windows")]
            {
                if let Some(ref dir) = cand {
                    if let Err(e) = std::fs::create_dir_all(dir) {
                        errors.push(format!(
                            "[{}] create_dir_all({}): {}",
                            mode_label,
                            dir.display(),
                            e
                        ));
                        continue;
                    }
                    win_builder = win_builder.data_directory(dir.clone());
                }
                if use_software {
                    win_builder = win_builder.additional_browser_args(
                        "--disable-gpu --disable-gpu-compositing --disable-direct-composition",
                    );
                }
            }
            match win_builder.build() {
                Ok(win) => return Ok((win, cand.clone(), use_software)),
                Err(e) => {
                    let label = cand
                        .as_ref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_else(|| "<default>".to_string());
                    errors.push(format!("[{}:{}] {}", mode_label, label, e));
                }
            }
        }
    }
    Err(errors.join(" | "))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let data_dir = resolve_data_dir();
    let data_dir_for_err = data_dir.clone();
    let fatal_dialog_shown = Arc::new(AtomicBool::new(false));
    let fatal_dialog_setup = fatal_dialog_shown.clone();

    let args: Vec<String> = std::env::args().collect();
    let is_autostart = args.iter().any(|a| a == "--autostart" || a == "--hidden");
    let prefer_sw_arg = args.iter().any(|a| a == "--software-render");
    let updated_from = args
        .iter()
        .find_map(|a| a.strip_prefix("--updated-from="))
        .unwrap_or("")
        .to_string();

    #[cfg(target_os = "windows")]
    if !updated_from.is_empty() {
        migrate_and_cleanup_legacy_install(&exe_dir(), &data_dir);
    }

    let store = Arc::new(ConfigStore::new(data_dir.clone()));
    let cfg = store.load_config();
    let pinned_init = cfg
        .pointer("/general/alwaysOnTop")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let prefer_software = prefer_sw_arg
        || cfg
            .pointer("/general/softwareRender")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
    let running_in_temp = platform::is_running_in_temp_archive_dir();
    let proxy_for_setup = get_proxy_url(&cfg);
    let autostart_flag = cfg.pointer("/general/autoStart").and_then(|v| v.as_bool());
    let autostart_init = platform::reconcile_autostart(autostart_flag);
    let target_lang = get_default_target_lang(&cfg);

    let rt = Arc::new(AppRuntime {
        rapid_ocr: Arc::new(RapidOcrManager::new(data_dir.clone(), exe_dir())),
        custom_plugin_dir: resolve_custom_plugins_dir(&data_dir),
        store,
        hotkeys: Arc::new(HotkeyManager::default()),
        is_pinned: AtomicBool::new(pinned_init),
        is_modal_open: AtomicBool::new(false),
        is_quitting: AtomicBool::new(false),
        is_revealing: AtomicBool::new(false),
        is_hotkey_busy: AtomicBool::new(false),
        pending_focus_input: AtomicBool::new(false),
        frontend_ready: AtomicBool::new(false),
        software_render: AtomicBool::new(prefer_software),
        is_installing_rapid_ocr: AtomicBool::new(false),
        snip_visible: AtomicBool::new(false),
        snip_loaded: AtomicBool::new(false),
        active_translate_req_id: AtomicU64::new(0),
        active_ocr_seq: AtomicU64::new(0),
        reveal_seq: AtomicU64::new(0),
        snip_seq: AtomicU64::new(0),
        window_resize_seq: AtomicU64::new(0),
        resize_save_suppress_until: Mutex::new(None),
        focus_grace_until: Mutex::new(None),
        last_shown_at: Mutex::new(None),
        last_hotkey_at: Mutex::new(None),
        prefs: Mutex::new(TranslatePrefs {
            from: "auto".to_string(),
            to: target_lang,
            tone: "standard".to_string(),
        }),
        autostart: Mutex::new(autostart_init),
        latest_update: Mutex::new(None),
        updated_from,
        is_autostart_launch: is_autostart,
        running_in_temp_archive: running_in_temp,
        outside_stop: Mutex::new(None),
        cached_screen: Mutex::new(None),
        webview_data_dir: Mutex::new(None),
    });

    let rt_setup = rt.clone();
    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
    let mut builder = tauri::Builder::default()
        .manage(rt.clone())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--autostart"]),
        ))
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            let rt = app.state::<Arc<AppRuntime>>();
            show_main_window_ex(app, &rt, false, true, true, None, false, true);
        }));

    #[cfg(target_os = "macos")]
    {
        builder = builder.plugin(tauri_plugin_global_shortcut::Builder::new().build());
    }

    let builder = builder
        .invoke_handler(tauri::generate_handler![
            app_bootstrap,
            config_save,
            hotkeys_recheck,
            plugin_test,
            history_clear,
            ocr_run,
            ocr_snip_start,
            ocr_install_rapid,
            translate_start,
            translate_cancel,
            translate_prefs,
            app_frame_ready,
            window_control,
            window_set_modal_lock,
            app_set_autostart,
            update_check,
            update_start,
            app_open_external,
            snip_ready,
            snip_cancel,
            snip_complete
        ])
        .setup(move |app| {
            let handle = app.handle().clone();

            #[cfg(target_os = "windows")]
            if !platform::is_webview2_installed() {
                let _ = write_startup_error_log(
                    &rt_setup.store.data_dir,
                    "WebView2 runtime not detected before window init",
                );
                fatal_dialog_setup.store(true, Ordering::SeqCst);
                let _ = platform::prompt_and_repair_webview2(
                    "PopTrans 缺少运行环境",
                    "检测到当前系统未安装 Microsoft Edge WebView2 运行时，PopTrans 无法打开界面。\n\n是否立即自动下载并安装微软官方 WebView2 运行时（引导器约 1.7 MB，装完将自动重新打开 PopTrans）？",
                    &proxy_for_setup,
                );
                return Err(Box::new(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    "WebView2 runtime not installed",
                )));
            }

            #[cfg(target_os = "macos")]
            {
                use tauri_plugin_autostart::ManagerExt;
                rt_setup.hotkeys.attach_app(handle.clone());
                let enabled = handle.autolaunch().is_enabled().unwrap_or(false);
                *rt_setup.autostart.lock().unwrap_or_else(|e| e.into_inner()) = AutoStartStatus {
                    enabled,
                    disabled_by_system: false,
                };
            }

            // Build system tray icon BEFORE WebView2 init so tray is always visible first
            let tray_bytes = include_bytes!("../icons/tray.png");
            let tray_icon = TauriImage::from_bytes(tray_bytes).ok();
            let mut tray_builder = TrayIconBuilder::with_id("main-tray")
                .tooltip(format!("PopTrans v{} — 极速划词翻译器", APP_VERSION))
                .show_menu_on_left_click(false);
            if let Some(ico) = tray_icon {
                tray_builder = tray_builder.icon(ico);
            }

            let h_menu = handle.clone();
            let rt_menu = rt_setup.clone();
            let h_click = handle.clone();
            let rt_click = rt_setup.clone();
            if let Err(e) = tray_builder
                .on_menu_event(move |_app, event| match event.id().as_ref() {
                    "tray_toggle" => {
                        if let Some(w) = h_menu.get_webview_window("main") {
                            if w.is_visible().unwrap_or(false) {
                                hide_main_window(&h_menu, &rt_menu);
                            } else {
                                show_main_window(&h_menu, &rt_menu, false, true, true, None, false);
                            }
                        }
                    }
                    "tray_sel" => trigger_selection_translate(h_menu.clone(), rt_menu.clone()),
                    "tray_ocr" => trigger_snip_ocr(h_menu.clone(), rt_menu.clone()),
                    "tray_pin" => {
                        let next = !rt_menu.is_pinned.load(Ordering::Relaxed);
                        rt_menu.is_pinned.store(next, Ordering::Relaxed);
                        rt_menu
                            .store
                            .save_config(&json!({ "general": { "alwaysOnTop": next } }));
                        if next {
                            rt_menu.stop_outside_watcher();
                        } else {
                            rt_menu.set_outside_watcher(&h_menu);
                        }
                        let _ = h_menu.emit(
                            "app:quick-action",
                            json!({ "type": "pin-sync", "pinned": next }),
                        );
                        rebuild_tray_menu(&h_menu, &rt_menu);
                    }
                    "tray_autostart" => {
                        let cur = rt_menu
                            .autostart
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .enabled;
                        let res = apply_autostart_setting(&h_menu, &rt_menu, !cur);
                        if !res.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
                            let err = res
                                .get("error")
                                .and_then(|v| v.as_str())
                                .unwrap_or("未知错误");
                            let _ = h_menu.emit(
                                "app:quick-action",
                                json!({
                                    "type": "toast",
                                    "message": format!("设置开机自启失败：{}", err)
                                }),
                            );
                        }
                    }
                    "tray_update" => {
                        show_main_window(&h_menu, &rt_menu, false, false, false, None, false);
                        let has_upd = rt_menu
                            .latest_update
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .as_ref()
                            .and_then(|u| u.get("hasUpdate"))
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        if has_upd {
                            let _ = h_menu.emit(
                                "app:quick-action",
                                json!({ "type": "open-update" }),
                            );
                        } else {
                            run_update_check_async(h_menu.clone(), rt_menu.clone(), false);
                        }
                    }
                    "tray_quit" => {
                        rt_menu.is_quitting.store(true, Ordering::SeqCst);
                        rt_menu.hotkeys.stop();
                        rt_menu.rapid_ocr.stop();
                        h_menu.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(move |_tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        if let Some(w) = h_click.get_webview_window("main") {
                            if w.is_visible().unwrap_or(false) {
                                hide_main_window(&h_click, &rt_click);
                            } else {
                                show_main_window(
                                    &h_click, &rt_click, false, true, true, None, false,
                                );
                            }
                        }
                    }
                })
                .build(app)
            {
                let _ = write_startup_error_log(
                    &rt_setup.store.data_dir,
                    &format!("Tray icon build failed: {}", e),
                );
            } else {
                rebuild_tray_menu(&handle, &rt_setup);
            }

            let init_cfg = rt_setup.store.load_config();
            let sz_key = init_cfg
                .pointer("/general/windowSize")
                .and_then(|v| v.as_str())
                .unwrap_or("compact")
                .to_string();
            let (preset_w, preset_h) = window_size_for_key(&sz_key);
            let (w, h) = match (
                init_cfg
                    .pointer("/general/customWindowWidth")
                    .and_then(|v| v.as_f64()),
                init_cfg
                    .pointer("/general/customWindowHeight")
                    .and_then(|v| v.as_f64()),
            ) {
                (Some(cw), Some(ch)) if cw >= 376.0 && ch >= 420.0 => {
                    (cw.clamp(376.0, 1400.0), ch.clamp(420.0, 1100.0))
                }
                _ => (preset_w, preset_h),
            };
            suppress_resize_save(&rt_setup, Duration::from_millis(700));

            #[cfg(target_os = "windows")]
            let wv_init_done = Arc::new(AtomicBool::new(false));
            #[cfg(target_os = "windows")]
            {
                let done_wd = wv_init_done.clone();
                let rt_wd = rt_setup.clone();
                let data_dir_wd = rt_setup.store.data_dir.clone();
                let proxy_wd = proxy_for_setup.clone();
                std::thread::spawn(move || {
                    for _ in 0..60 {
                        if done_wd.load(Ordering::SeqCst)
                            || rt_wd.is_quitting.load(Ordering::SeqCst)
                        {
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(200));
                    }
                    if !done_wd.load(Ordering::SeqCst) && !rt_wd.is_quitting.load(Ordering::SeqCst)
                    {
                        let log_path = write_startup_error_log(
                            &data_dir_wd,
                            &format!(
                                "WebView2 init timed out (>12s) | exe={} | data_dir={} | webview2_reg={}",
                                exe_dir().display(),
                                data_dir_wd.display(),
                                platform::is_webview2_installed()
                            ),
                        );
                        let _ = platform::prompt_and_repair_webview2(
                            "PopTrans 窗口初始化超时",
                            &format!(
                                "WebView2 界面引擎初始化超过 12 秒无响应，程序已自动保护退出。\n\n常见原因：\n1. Microsoft Edge WebView2 运行时损坏或版本异常\n2. 杀毒软件拦截了 msedgewebview2.exe 子进程\n3. 当前目录权限受限或直接从压缩包内运行\n\n诊断日志已保存至：\n{}\n\n是否立即自动安装/修复微软官方 WebView2 运行时并重试？",
                                log_path.display()
                            ),
                            &proxy_wd,
                        );
                        std::process::exit(1);
                    }
                });
            }

            let build_res = build_main_window_with_fallback(
                app,
                &rt_setup.store.data_dir,
                w,
                h,
                prefer_software,
            );
            #[cfg(target_os = "windows")]
            wv_init_done.store(true, Ordering::SeqCst);

            let (win, chosen_wv_dir, used_software) = match build_res {
                Ok(res) => res,
                Err(err_msg) => {
                    let log_path =
                        write_startup_error_log(&rt_setup.store.data_dir, &err_msg);
                    fatal_dialog_setup.store(true, Ordering::SeqCst);
                    let _ = platform::prompt_and_repair_webview2(
                        "PopTrans 启动失败",
                        &format!(
                            "初始化主窗口失败（已自动尝试软件渲染降级）：{}\n\n错误日志已保存至：\n{}\n\n是否立即自动安装/修复微软官方 WebView2 运行时并重启？",
                            err_msg,
                            log_path.display()
                        ),
                        &proxy_for_setup,
                    );
                    return Err(Box::new(std::io::Error::new(
                        std::io::ErrorKind::Other,
                        err_msg,
                    )));
                }
            };
            rt_setup
                .software_render
                .store(used_software, Ordering::Relaxed);
            if used_software && !prefer_software {
                let _ = write_startup_error_log(
                    &rt_setup.store.data_dir,
                    "Fallback to software rendering succeeded; persisting general.softwareRender=true",
                );
                rt_setup
                    .store
                    .save_config(&json!({ "general": { "softwareRender": true } }));
            }
            *rt_setup
                .webview_data_dir
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = chosen_wv_dir;
            {
                let bg_color = if used_software {
                    tauri::window::Color(248, 250, 252, 255)
                } else {
                    tauri::window::Color(0, 0, 0, 0)
                };
                let _ = win.set_background_color(Some(bg_color));
                platform::strip_windows_frame_border(&win);
                let _ = win.set_always_on_top(true);
                let _ = win.set_skip_taskbar(true);

                let h_ev = handle.clone();
                let rt_ev = rt_setup.clone();
                win.on_window_event(move |ev| match ev {
                    WindowEvent::CloseRequested { api, .. } => {
                        if !rt_ev.is_quitting.load(Ordering::SeqCst) {
                            api.prevent_close();
                            hide_main_window(&h_ev, &rt_ev);
                        }
                    }
                    WindowEvent::Focused(false) => {
                        if rt_ev.is_revealing.load(Ordering::SeqCst)
                            || rt_ev.is_pinned.load(Ordering::Relaxed)
                            || rt_ev.is_modal_open.load(Ordering::Relaxed)
                            || rt_ev.is_quitting.load(Ordering::Relaxed)
                            || rt_ev.snip_visible.load(Ordering::Relaxed)
                            || in_focus_grace(&rt_ev)
                        {
                            return;
                        }
                        let recently_shown = rt_ev
                            .last_shown_at
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .map(|t| t.elapsed() < Duration::from_millis(320))
                            .unwrap_or(false);
                        if recently_shown {
                            return;
                        }
                        let h_check = h_ev.clone();
                        let rt_check = rt_ev.clone();
                        std::thread::spawn(move || {
                            std::thread::sleep(Duration::from_millis(40));
                            if platform::is_foreground_system_flyout() {
                                return;
                            }
                            if rt_check.is_revealing.load(Ordering::SeqCst)
                                || rt_check.is_pinned.load(Ordering::Relaxed)
                                || rt_check.is_modal_open.load(Ordering::Relaxed)
                                || rt_check.is_quitting.load(Ordering::Relaxed)
                                || rt_check.snip_visible.load(Ordering::Relaxed)
                                || in_focus_grace(&rt_check)
                            {
                                return;
                            }
                            if let Some(w) = h_check.get_webview_window("main") {
                                if w.is_focused().unwrap_or(false) {
                                    return;
                                }
                            }
                            hide_main_window(&h_check, &rt_check);
                        });
                    }
                    WindowEvent::Resized(phys_size) => {
                        if phys_size.width == 0
                            || phys_size.height == 0
                            || is_resize_save_suppressed(&rt_ev)
                        {
                            return;
                        }
                        if let Some(w) = h_ev.get_webview_window("main") {
                            if !w.is_visible().unwrap_or(false) {
                                return;
                            }
                        }
                        let seq = rt_ev.window_resize_seq.fetch_add(1, Ordering::SeqCst) + 1;
                        let h_save = h_ev.clone();
                        let rt_save = rt_ev.clone();
                        let pw = phys_size.width as f64;
                        let ph = phys_size.height as f64;
                        std::thread::spawn(move || {
                            std::thread::sleep(Duration::from_millis(350));
                            if rt_save.window_resize_seq.load(Ordering::SeqCst) != seq
                                || is_resize_save_suppressed(&rt_save)
                            {
                                return;
                            }
                            let scale = h_save
                                .get_webview_window("main")
                                .and_then(|w| w.scale_factor().ok())
                                .unwrap_or(1.0)
                                .max(0.5);
                            let lw = (pw / scale).round().clamp(376.0, 1400.0) as u32;
                            let lh = (ph / scale).round().clamp(420.0, 1100.0) as u32;
                            rt_save.store.save_config(&json!({
                                "general": {
                                    "customWindowWidth": lw,
                                    "customWindowHeight": lh
                                }
                            }));
                        });
                    }
                    _ => {}
                });
            }

            bind_hotkeys(&handle, &rt_setup);
            rebuild_tray_menu(&handle, &rt_setup);

            // Show main window on normal launch; stay silently in tray on --autostart
            if !rt_setup.is_autostart_launch {
                show_main_window_ex(&handle, &rt_setup, false, true, true, None, false, true);
            }

            // Pre-warm hidden snip window on Windows for instant Alt+2 response
            #[cfg(target_os = "windows")]
            {
                let h_snip = handle.clone();
                let rt_snip = rt_setup.clone();
                let delay = if rt_setup.is_autostart_launch {
                    2500
                } else {
                    900
                };
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(delay));
                    if !rt_snip.is_quitting.load(Ordering::SeqCst) {
                        let h_main = h_snip.clone();
                        let rt_main = rt_snip.clone();
                        let _ = h_snip.run_on_main_thread(move || {
                            let _ = ensure_snip_window(&h_main, &rt_main);
                        });
                    }
                });
            }

            // Pre-warm optional RapidOCR (PP-OCRv4) daemon if installed in data/rapidocr
            {
                let rt_ocr = rt_setup.clone();
                let delay = if rt_setup.is_autostart_launch {
                    2500
                } else {
                    1500
                };
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(delay));
                    if !rt_ocr.is_quitting.load(Ordering::SeqCst) && rt_ocr.rapid_ocr.is_available() {
                        rt_ocr.rapid_ocr.warmup();
                    }
                });
            }

            // Silent background update check
            let auto_upd = rt_setup
                .store
                .load_config()
                .pointer("/general/autoCheckUpdate")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            if auto_upd {
                let h_upd = handle.clone();
                let rt_upd = rt_setup.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs(6));
                    if !rt_upd.is_quitting.load(Ordering::SeqCst) {
                        run_update_check_async(h_upd, rt_upd, true);
                    }
                });
            }

            Ok(())
        });

    if let Err(e) = builder.run(tauri::generate_context!()) {
        let msg = format!("Tauri runtime error: {}", e);
        let log_path = write_startup_error_log(&data_dir_for_err, &msg);
        if !fatal_dialog_shown.load(Ordering::SeqCst) {
            if !platform::is_webview2_installed() {
                platform::show_fatal_error_dialog(
                    "PopTrans 缺少运行环境",
                    "检测到当前系统未安装 Microsoft Edge WebView2 运行时，PopTrans 无法打开界面。\n\n是否立即打开微软官方页面下载安装（约 2 MB，装完即可打开）？",
                    true,
                );
            } else {
                platform::show_fatal_error_dialog(
                    "PopTrans 启动失败",
                    &format!(
                        "程序启动异常：{}\n\n错误日志已保存至：\n{}",
                        msg,
                        log_path.display()
                    ),
                    false,
                );
            }
        }
    }
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::migrate_and_cleanup_legacy_install;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_dir(label: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "poptrans_migrate_test_{}_{}_{}",
            label,
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn migrates_rapidocr_and_cleans_legacy_files() {
        let root = make_temp_dir("upgrade");
        let data_dir = root.join("data");
        let legacy_rapid = root.join("resources").join("app").join("bin").join("rapidocr");

        fs::create_dir_all(&legacy_rapid).unwrap();
        fs::create_dir_all(root.join("locales")).unwrap();
        fs::create_dir_all(root.join("public")).unwrap();
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(root.join("custom-plugins")).unwrap();
        fs::create_dir_all(root.join("assets")).unwrap();

        fs::write(legacy_rapid.join("RapidOCR-json.exe"), b"rapid").unwrap();
        fs::write(root.join("locales").join("zh-CN.pak"), b"pak").unwrap();
        fs::write(root.join("public").join("index.html"), b"html").unwrap();
        fs::write(root.join("ffmpeg.dll"), b"dll").unwrap();
        fs::write(root.join("WebView2Loader.dll"), b"wv2").unwrap();
        fs::write(root.join("WinBob.exe"), b"wb").unwrap();
        fs::write(root.join("PopTrans.exe"), b"new").unwrap();
        fs::write(data_dir.join("config.json"), b"{}").unwrap();
        fs::write(root.join("custom-plugins").join("a.js"), b"//").unwrap();
        fs::write(root.join("assets").join("poptrans.ico"), b"ico").unwrap();

        migrate_and_cleanup_legacy_install(&root, &data_dir);

        assert!(data_dir.join("rapidocr").join("RapidOCR-json.exe").is_file());
        assert!(!root.join("resources").exists());
        assert!(!root.join("locales").exists());
        assert!(!root.join("public").exists());
        assert!(!root.join("ffmpeg.dll").exists());
        assert!(!root.join("WebView2Loader.dll").exists());
        assert!(root.join("WinBob.exe").is_file());

        assert!(root.join("PopTrans.exe").is_file());
        assert!(data_dir.join("config.json").is_file());
        assert!(root.join("custom-plugins").join("a.js").is_file());
        assert!(root.join("assets").join("poptrans.ico").is_file());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn skips_cleanup_in_dev_workspace() {
        let root = make_temp_dir("devguard");
        let data_dir = root.join("data");
        fs::create_dir_all(root.join("public")).unwrap();
        fs::write(root.join("package.json"), b"{}").unwrap();
        fs::write(root.join("ffmpeg.dll"), b"dll").unwrap();

        migrate_and_cleanup_legacy_install(&root, &data_dir);

        assert!(root.join("public").is_dir());
        assert!(root.join("ffmpeg.dll").is_file());

        let _ = fs::remove_dir_all(&root);
    }
}
