use chrono::Utc;
use serde_json::{json, Map, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub fn default_shortcuts() -> Value {
    json!({
        "selectionTranslate": "Alt+1",
        "ocrModal": "Alt+2",
        "focusInput": "Alt+A",
        "translate": "Enter",
        "clipOcr": "Alt+Shift+S",
        "copyFirst": "Alt+C",
        "swapLang": "Alt+X",
        "mergeLines": "Alt+M",
        "togglePlugins": "Alt+P"
    })
}

pub fn default_config() -> Value {
    json!({
        "general": {
            "proxyUrl": "",
            "themeStyle": "liquid-glass",
            "windowSize": "compact",
            "fontSize": 14,
            "fontWeight": 400,
            "lineHeight": 1.6,
            "fontFamily": "system",
            "customWindowWidth": null,
            "customWindowHeight": null,
            "alwaysOnTop": false,
            "softwareRender": false,
            "autoTranslate": true,
            "autoTranslateDelay": 300,
            "autoCheckUpdate": true,
            "ocrMode": "local",
            "defaultTargetLang": "zh",
            "pluginOrder": [],
            "resultSortMode": "custom"
        },
        "shortcuts": default_shortcuts(),
        "plugins": {
            "dict_free": { "enabled": true },
            "ai_llm": {
                "enabled": false,
                "preset": "deepseek",
                "baseUrl": "https://api.deepseek.com/v1",
                "apiKey": "",
                "model": "deepseek-chat",
                "visionModel": "gpt-4o-mini"
            },
            "bing_free": { "enabled": true },
            "google_free": { "enabled": true, "mirrorHost": "translate.googleapis.com" },
            "niutrans": { "enabled": false, "apiKey": "" },
            "caiyun": { "enabled": false, "token": "" },
            "tencent": { "enabled": false, "secretId": "", "secretKey": "", "region": "ap-beijing" },
            "volcengine": { "enabled": false, "accessKeyId": "", "secretAccessKey": "" },
            "aliyun": { "enabled": false, "accessKeyId": "", "accessKeySecret": "" },
            "deepl": { "enabled": false, "apiKey": "", "customUrl": "" },
            "baidu": { "enabled": false, "appId": "", "appKey": "" },
            "youdao": { "enabled": false, "appKey": "", "appSecret": "" }
        }
    })
}

pub fn deep_merge(target: &Value, source: &Value) -> Value {
    match (target, source) {
        (Value::Object(t_map), Value::Object(s_map)) => {
            let mut out = t_map.clone();
            for (k, v) in s_map {
                if v.is_null() && out.contains_key(k) {
                    out.insert(k.clone(), v.clone());
                } else if let Some(existing) = out.get(k) {
                    if existing.is_object() && v.is_object() {
                        out.insert(k.clone(), deep_merge(existing, v));
                        continue;
                    }
                    out.insert(k.clone(), v.clone());
                } else {
                    out.insert(k.clone(), v.clone());
                }
            }
            Value::Object(out)
        }
        (_, other) => other.clone(),
    }
}

fn dir_is_writable(dir: &Path) -> bool {
    if fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(".write_probe");
    if fs::write(&probe, b"1").is_err() {
        return false;
    }
    let _ = fs::remove_file(&probe);
    true
}

pub fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

pub fn resolve_data_dir() -> PathBuf {
    if let Ok(env_dir) = std::env::var("POPTRANS_DATA_DIR") {
        let trimmed = env_dir.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            let _ = fs::create_dir_all(&p);
            return p;
        }
    }

    let current_exe = std::env::current_exe().unwrap_or_default();
    let exe_str = current_exe.to_string_lossy().to_lowercase();

    #[cfg(target_os = "macos")]
    {
        if exe_str.contains(".app/contents/macos/") {
            if let Some(home) = std::env::var_os("HOME") {
                let p = PathBuf::from(home)
                    .join("Library")
                    .join("Application Support")
                    .join("PopTrans")
                    .join("data");
                let _ = fs::create_dir_all(&p);
                return p;
            }
        }
    }

    let is_cargo_target = exe_str.contains("target\\debug\\")
        || exe_str.contains("target\\release\\")
        || exe_str.contains("target/debug/")
        || exe_str.contains("target/release/");

    if is_cargo_target {
        if let Some(dir) = current_exe.parent() {
            for anc in dir.ancestors() {
                let cand = anc.join("data");
                if cand.is_dir() && anc.join("package.json").is_file() {
                    return cand;
                }
            }
        }
    }

    let portable = exe_dir().join("data");
    if dir_is_writable(&portable) {
        return portable;
    }

    #[cfg(target_os = "windows")]
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let fallback = PathBuf::from(appdata).join("PopTrans").join("data");
        let _ = fs::create_dir_all(&fallback);
        return fallback;
    }

    #[cfg(not(target_os = "windows"))]
    if let Some(home) = std::env::var_os("HOME") {
        let fallback = PathBuf::from(home).join(".config").join("PopTrans").join("data");
        let _ = fs::create_dir_all(&fallback);
        return fallback;
    }

    portable
}

pub fn resolve_custom_plugins_dir(data_dir: &Path) -> PathBuf {
    data_dir
        .parent()
        .map(|p| p.join("custom-plugins"))
        .unwrap_or_else(|| data_dir.join("custom-plugins"))
}

pub struct ConfigStore {
    pub data_dir: PathBuf,
    config_path: PathBuf,
    history_path: PathBuf,
    lock: Mutex<()>,
}

impl ConfigStore {
    pub fn new(data_dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&data_dir);
        Self {
            config_path: data_dir.join("config.json"),
            history_path: data_dir.join("history.json"),
            data_dir,
            lock: Mutex::new(()),
        }
    }

    pub fn temp_dir(&self) -> PathBuf {
        let p = self.data_dir.join("tmp");
        let _ = fs::create_dir_all(&p);
        p
    }

    pub fn load_config(&self) -> Value {
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let defaults = default_config();
        if !self.config_path.exists() {
            let _ = fs::write(
                &self.config_path,
                serde_json::to_string_pretty(&defaults).unwrap_or_else(|_| "{}".to_string()),
            );
            return defaults;
        }
        match fs::read_to_string(&self.config_path)
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        {
            Some(raw) => deep_merge(&defaults, &raw),
            None => defaults,
        }
    }

    pub fn save_config(&self, patch: &Value) -> Value {
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let defaults = default_config();
        let current = fs::read_to_string(&self.config_path)
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .map(|raw| deep_merge(&defaults, &raw))
            .unwrap_or(defaults);
        let next = deep_merge(&current, patch);
        let _ = fs::create_dir_all(&self.data_dir);
        let _ = fs::write(
            &self.config_path,
            serde_json::to_string_pretty(&next).unwrap_or_else(|_| "{}".to_string()),
        );
        next
    }

    pub fn load_history(&self) -> Value {
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        self.load_history_unlocked()
    }

    fn load_history_unlocked(&self) -> Value {
        if !self.history_path.exists() {
            return Value::Array(vec![]);
        }
        match fs::read_to_string(&self.history_path)
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        {
            Some(Value::Array(arr)) => Value::Array(arr),
            _ => Value::Array(vec![]),
        }
    }

    pub fn add_history(&self, src: &str, dst: &str, from: &str, to: &str) -> Value {
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let safe_src: String = src.chars().take(400).collect();
        let safe_dst: String = dst.chars().take(400).collect();
        let mut list = match self.load_history_unlocked() {
            Value::Array(a) => a,
            _ => vec![],
        };
        list.retain(|item| item.get("src").and_then(|v| v.as_str()) != Some(safe_src.as_str()));

        let now_ms = Utc::now().timestamp_millis();
        let mut entry = Map::new();
        entry.insert("id".to_string(), Value::String(format!("{:x}", now_ms)));
        entry.insert("src".to_string(), Value::String(safe_src));
        entry.insert("dst".to_string(), Value::String(safe_dst));
        entry.insert("from".to_string(), Value::String(from.to_string()));
        entry.insert("to".to_string(), Value::String(to.to_string()));
        entry.insert("time".to_string(), Value::String(Utc::now().to_rfc3339()));
        list.insert(0, Value::Object(entry));
        list.truncate(50);

        let val = Value::Array(list);
        let _ = fs::create_dir_all(&self.data_dir);
        let _ = fs::write(
            &self.history_path,
            serde_json::to_string_pretty(&val).unwrap_or_else(|_| "[]".to_string()),
        );
        val
    }

    pub fn clear_history(&self) -> Value {
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let _ = fs::create_dir_all(&self.data_dir);
        let _ = fs::write(&self.history_path, "[]");
        Value::Array(vec![])
    }
}

pub fn get_plugin_order(cfg: &Value) -> Vec<String> {
    cfg.get("general")
        .and_then(|g| g.get("pluginOrder"))
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| item.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

pub fn get_proxy_url(cfg: &Value) -> String {
    cfg.get("general")
        .and_then(|g| g.get("proxyUrl"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string()
}

pub fn get_ocr_mode(cfg: &Value) -> String {
    cfg.get("general")
        .and_then(|g| g.get("ocrMode"))
        .and_then(|v| v.as_str())
        .unwrap_or("local")
        .to_string()
}

pub fn get_default_target_lang(cfg: &Value) -> String {
    cfg.get("general")
        .and_then(|g| g.get("defaultTargetLang"))
        .and_then(|v| v.as_str())
        .unwrap_or("zh")
        .to_string()
}

pub fn get_shortcuts(cfg: &Value) -> Map<String, Value> {
    let mut base = default_shortcuts()
        .as_object()
        .cloned()
        .unwrap_or_default();
    if let Some(sc) = cfg.get("shortcuts").and_then(|v| v.as_object()) {
        for (k, v) in sc {
            if let Some(s) = v.as_str() {
                base.insert(k.clone(), Value::String(s.to_string()));
            }
        }
    }
    base
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deep_merge_preserves_nested_unknown_keys() {
        let base = json!({
            "general": { "themeStyle": "liquid-glass", "windowSize": "compact" },
            "plugins": { "ai_llm": { "enabled": false, "apiKey": "old" } }
        });
        let patch = json!({
            "general": { "themeStyle": "warm-paper", "customFlag": true },
            "plugins": { "ai_llm": { "enabled": true } }
        });
        let merged = deep_merge(&base, &patch);
        assert_eq!(merged["general"]["themeStyle"], "warm-paper");
        assert_eq!(merged["general"]["windowSize"], "compact");
        assert_eq!(merged["general"]["customFlag"], true);
        assert_eq!(merged["plugins"]["ai_llm"]["enabled"], true);
        assert_eq!(merged["plugins"]["ai_llm"]["apiKey"], "old");
    }
}
