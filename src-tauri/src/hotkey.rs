use serde_json::Map;
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyAction {
    SelectionTranslate,
    OcrSnip,
    ToggleWindow,
}

impl HotkeyAction {
    pub fn config_key(self) -> &'static str {
        match self {
            HotkeyAction::SelectionTranslate => "selectionTranslate",
            HotkeyAction::OcrSnip => "ocrModal",
            HotkeyAction::ToggleWindow => "focusInput",
        }
    }

    pub fn id(self) -> i32 {
        match self {
            HotkeyAction::SelectionTranslate => 1,
            HotkeyAction::OcrSnip => 2,
            HotkeyAction::ToggleWindow => 3,
        }
    }

    pub fn from_id(id: i32) -> Option<Self> {
        match id {
            1 => Some(HotkeyAction::SelectionTranslate),
            2 => Some(HotkeyAction::OcrSnip),
            3 => Some(HotkeyAction::ToggleWindow),
            _ => None,
        }
    }
}

pub const MOD_ALT: u32 = 0x0001;
pub const MOD_CONTROL: u32 = 0x0002;
pub const MOD_SHIFT: u32 = 0x0004;
pub const MOD_WIN: u32 = 0x0008;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedShortcut {
    pub mods: u32,
    pub vk: u32,
    pub normalized: String,
}

pub fn parse_shortcut(combo: &str) -> Result<ParsedShortcut, String> {
    let raw = combo.trim();
    if raw.is_empty() || raw.eq_ignore_ascii_case("enter") {
        return Err("无效的全局快捷键".to_string());
    }

    let mut mods = 0u32;
    let mut main_key: Option<(u32, String)> = None;

    for part in raw.split('+').map(|s| s.trim()).filter(|s| !s.is_empty()) {
        let lower = part.to_ascii_lowercase();
        match lower.as_str() {
            "ctrl" | "control" | "commandorcontrol" => mods |= MOD_CONTROL,
            "alt" | "option" => mods |= MOD_ALT,
            "shift" => mods |= MOD_SHIFT,
            "win" | "meta" | "super" | "cmd" | "command" => mods |= MOD_WIN,
            _ => {
                if main_key.is_some() {
                    return Err(format!("组合键包含多个主键: {}", part));
                }
                main_key = Some(parse_vk(part)?);
            }
        }
    }

    if mods == 0 {
        return Err("全局快捷键至少需要一个修饰键".to_string());
    }
    let (vk, label) = main_key.ok_or_else(|| "缺少主键".to_string())?;

    let mut norm_parts = Vec::new();
    if mods & MOD_CONTROL != 0 {
        norm_parts.push("Ctrl".to_string());
    }
    if mods & MOD_ALT != 0 {
        norm_parts.push("Alt".to_string());
    }
    if mods & MOD_SHIFT != 0 {
        norm_parts.push("Shift".to_string());
    }
    if mods & MOD_WIN != 0 {
        norm_parts.push("Super".to_string());
    }
    norm_parts.push(label);

    Ok(ParsedShortcut {
        mods,
        vk,
        normalized: norm_parts.join("+"),
    })
}

fn parse_vk(token: &str) -> Result<(u32, String), String> {
    let trimmed = token.trim();
    if trimmed.chars().count() == 1 {
        let ch = trimmed.chars().next().unwrap();
        if ch.is_ascii_alphabetic() {
            let up = ch.to_ascii_uppercase();
            return Ok((up as u32, up.to_string()));
        }
        if ch.is_ascii_digit() {
            return Ok((ch as u32, ch.to_string()));
        }
        return match ch {
            '`' | '~' => Ok((0xC0, "`".to_string())),
            '-' => Ok((0xBD, "-".to_string())),
            '=' => Ok((0xBB, "=".to_string())),
            '[' => Ok((0xDB, "[".to_string())),
            ']' => Ok((0xDD, "]".to_string())),
            '\\' => Ok((0xDC, "\\".to_string())),
            ';' => Ok((0xBA, ";".to_string())),
            '\'' => Ok((0xDE, "'".to_string())),
            ',' => Ok((0xBC, ",".to_string())),
            '.' => Ok((0xBE, ".".to_string())),
            '/' => Ok((0xBF, "/".to_string())),
            _ => Err(format!("不支持的按键: {}", trimmed)),
        };
    }
    let lower = trimmed.to_ascii_lowercase();
    match lower.as_str() {
        "space" => Ok((0x20, "Space".to_string())),
        "tab" => Ok((0x09, "Tab".to_string())),
        "enter" | "return" => Ok((0x0D, "Enter".to_string())),
        "esc" | "escape" => Ok((0x1B, "Escape".to_string())),
        "backquote" | "backtick" | "grave" | "oem3" => Ok((0xC0, "`".to_string())),
        "minus" => Ok((0xBD, "-".to_string())),
        "equal" => Ok((0xBB, "=".to_string())),
        "bracketleft" => Ok((0xDB, "[".to_string())),
        "bracketright" => Ok((0xDD, "]".to_string())),
        "backslash" => Ok((0xDC, "\\".to_string())),
        "semicolon" => Ok((0xBA, ";".to_string())),
        "quote" => Ok((0xDE, "'".to_string())),
        "comma" => Ok((0xBC, ",".to_string())),
        "period" => Ok((0xBE, ".".to_string())),
        "slash" => Ok((0xBF, "/".to_string())),
        "up" | "arrowup" => Ok((0x26, "Up".to_string())),
        "down" | "arrowdown" => Ok((0x28, "Down".to_string())),
        "left" | "arrowleft" => Ok((0x25, "Left".to_string())),
        "right" | "arrowright" => Ok((0x27, "Right".to_string())),
        _ if lower.starts_with('f') => {
            let n: u32 = lower[1..]
                .parse()
                .map_err(|_| format!("不支持的按键: {}", trimmed))?;
            if (1..=12).contains(&n) {
                Ok((0x70 + (n - 1), format!("F{}", n)))
            } else {
                Err(format!("不支持的功能键: {}", trimmed))
            }
        }
        _ => Err(format!("不支持的按键: {}", trimmed)),
    }
}

pub fn bindings_from_shortcuts(sc: &Map<String, Value>) -> Vec<(HotkeyAction, String)> {
    let get = |key: &str, default: &str| {
        sc.get(key)
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(default)
            .to_string()
    };
    vec![
        (
            HotkeyAction::SelectionTranslate,
            get("selectionTranslate", "Alt+1"),
        ),
        (HotkeyAction::OcrSnip, get("ocrModal", "Alt+2")),
        (HotkeyAction::ToggleWindow, get("focusInput", "Alt+A")),
    ]
}

#[cfg(target_os = "windows")]
mod platform {
    use super::{bindings_from_shortcuts, parse_shortcut, HotkeyAction};
    use serde_json::{Map, Value};
    use std::collections::HashMap;
    use std::sync::{mpsc, Arc, Mutex};
    use std::thread::JoinHandle;
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, UnregisterHotKey, MOD_NOREPEAT,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetMessageW, PostThreadMessageW, MSG, WM_HOTKEY, WM_QUIT,
    };

    struct Worker {
        thread_id: u32,
        handle: Option<JoinHandle<()>>,
    }

    pub struct HotkeyManager {
        worker: Mutex<Option<Worker>>,
        status: Mutex<HashMap<String, bool>>,
    }

    impl Default for HotkeyManager {
        fn default() -> Self {
            Self {
                worker: Mutex::new(None),
                status: Mutex::new(HashMap::new()),
            }
        }
    }

    impl HotkeyManager {
        pub fn status(&self) -> HashMap<String, bool> {
            self.status.lock().unwrap_or_else(|e| e.into_inner()).clone()
        }

        pub fn stop(&self) {
            let existing = self.worker.lock().unwrap_or_else(|e| e.into_inner()).take();
            if let Some(mut w) = existing {
                unsafe {
                    PostThreadMessageW(w.thread_id, WM_QUIT, 0, 0);
                }
                if let Some(h) = w.handle.take() {
                    let _ = h.join();
                }
            }
        }

        pub fn rebind(
            &self,
            shortcuts: &Map<String, Value>,
            callback: Arc<dyn Fn(HotkeyAction) + Send + Sync + 'static>,
        ) -> HashMap<String, bool> {
            self.stop();
            let bindings = bindings_from_shortcuts(shortcuts);
            let (tx, rx) = mpsc::sync_channel::<(u32, HashMap<String, bool>)>(1);

            let handle = std::thread::Builder::new()
                .name("poptrans-hotkey".to_string())
                .spawn(move || {
                    let thread_id = unsafe { GetCurrentThreadId() };
                    let mut st = HashMap::new();
                    let mut registered_ids = Vec::new();

                    for (action, combo) in bindings {
                        let ok = match parse_shortcut(&combo) {
                            Ok(parsed) => {
                                let ret = unsafe {
                                    RegisterHotKey(
                                        std::ptr::null_mut(),
                                        action.id(),
                                        parsed.mods | MOD_NOREPEAT,
                                        parsed.vk,
                                    )
                                };
                                if ret != 0 {
                                    registered_ids.push(action.id());
                                    true
                                } else {
                                    false
                                }
                            }
                            Err(_) => false,
                        };
                        st.insert(action.config_key().to_string(), ok);
                    }

                    let _ = tx.send((thread_id, st));

                    let mut msg: MSG = unsafe { std::mem::zeroed() };
                    loop {
                        let ret = unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) };
                        if ret <= 0 {
                            break;
                        }
                        if msg.message == WM_HOTKEY {
                            if let Some(act) = HotkeyAction::from_id(msg.wParam as i32) {
                                callback(act);
                            }
                        }
                    }

                    for id in registered_ids {
                        unsafe {
                            UnregisterHotKey(std::ptr::null_mut(), id);
                        }
                    }
                });

            if let Ok(h) = handle {
                if let Ok((tid, st)) = rx.recv() {
                    *self.worker.lock().unwrap_or_else(|e| e.into_inner()) = Some(Worker {
                        thread_id: tid,
                        handle: Some(h),
                    });
                    *self.status.lock().unwrap_or_else(|e| e.into_inner()) = st.clone();
                    return st;
                }
            }
            HashMap::new()
        }
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::{bindings_from_shortcuts, parse_shortcut, HotkeyAction};
    use serde_json::{Map, Value};
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};
    use tauri::AppHandle;
    use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

    pub struct HotkeyManager {
        app: Mutex<Option<AppHandle>>,
        status: Mutex<HashMap<String, bool>>,
    }

    impl Default for HotkeyManager {
        fn default() -> Self {
            Self {
                app: Mutex::new(None),
                status: Mutex::new(HashMap::new()),
            }
        }
    }

    impl HotkeyManager {
        pub fn attach_app(&self, app: AppHandle) {
            *self.app.lock().unwrap_or_else(|e| e.into_inner()) = Some(app);
        }

        pub fn status(&self) -> HashMap<String, bool> {
            self.status.lock().unwrap_or_else(|e| e.into_inner()).clone()
        }

        pub fn stop(&self) {
            if let Some(app) = self.app.lock().unwrap_or_else(|e| e.into_inner()).clone() {
                let _ = app.global_shortcut().unregister_all();
            }
        }

        pub fn rebind(
            &self,
            shortcuts: &Map<String, Value>,
            callback: Arc<dyn Fn(HotkeyAction) + Send + Sync + 'static>,
        ) -> HashMap<String, bool> {
            let mut st = HashMap::new();
            let Some(app) = self.app.lock().unwrap_or_else(|e| e.into_inner()).clone() else {
                return st;
            };
            let gs = app.global_shortcut();
            let _ = gs.unregister_all();
            for (action, combo) in bindings_from_shortcuts(shortcuts) {
                let ok = match parse_shortcut(&combo) {
                    Ok(parsed) => {
                        let cb = callback.clone();
                        gs.on_shortcut(parsed.normalized.as_str(), move |_app, _sc, ev| {
                            if ev.state == ShortcutState::Pressed {
                                cb(action);
                            }
                        })
                        .is_ok()
                    }
                    Err(_) => false,
                };
                st.insert(action.config_key().to_string(), ok);
            }
            *self.status.lock().unwrap_or_else(|e| e.into_inner()) = st.clone();
            st
        }
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
mod platform {
    use super::HotkeyAction;
    use serde_json::{Map, Value};
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    pub struct HotkeyManager {
        status: Mutex<HashMap<String, bool>>,
    }

    impl HotkeyManager {
        pub fn status(&self) -> HashMap<String, bool> {
            self.status.lock().unwrap_or_else(|e| e.into_inner()).clone()
        }
        pub fn stop(&self) {}
        pub fn rebind(
            &self,
            _shortcuts: &Map<String, Value>,
            _callback: Arc<dyn Fn(HotkeyAction) + Send + Sync + 'static>,
        ) -> HashMap<String, bool> {
            HashMap::new()
        }
    }
}

pub use platform::HotkeyManager;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_shortcuts() {
        let p = parse_shortcut("Alt+1").unwrap();
        assert_eq!(p.mods, MOD_ALT);
        assert_eq!(p.vk, b'1' as u32);
        assert_eq!(p.normalized, "Alt+1");

        let p2 = parse_shortcut("Ctrl+Shift+`").unwrap();
        assert_eq!(p2.mods, MOD_CONTROL | MOD_SHIFT);
        assert_eq!(p2.vk, 0xC0);
        assert_eq!(p2.normalized, "Ctrl+Shift+`");

        let p3 = parse_shortcut("Alt+A").unwrap();
        assert_eq!(p3.mods, MOD_ALT);
        assert_eq!(p3.vk, b'A' as u32);

        assert!(parse_shortcut("Enter").is_err());
        assert!(parse_shortcut("A").is_err());
    }
}
