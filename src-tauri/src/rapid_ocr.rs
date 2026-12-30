use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

struct DaemonInner {
    child: Child,
    stdin: ChildStdin,
    rx: mpsc::Receiver<String>,
    dir: PathBuf,
}

pub struct RapidOcrManager {
    data_dir: PathBuf,
    exe_dir: PathBuf,
    inner: Arc<Mutex<Option<DaemonInner>>>,
}

impl RapidOcrManager {
    pub fn new(data_dir: PathBuf, exe_dir: PathBuf) -> Self {
        Self {
            data_dir,
            exe_dir,
            inner: Arc::new(Mutex::new(None)),
        }
    }

    pub fn resolve_dir(&self) -> Option<(PathBuf, PathBuf)> {
        let exe_name = if cfg!(target_os = "windows") {
            "RapidOCR-json.exe"
        } else {
            "RapidOCR-json"
        };
        let candidates = [
            self.data_dir.join("rapidocr"),
            self.exe_dir.join("rapidocr"),
            self.exe_dir.join("bin").join("rapidocr"),
            self.exe_dir
                .join("resources")
                .join("app")
                .join("bin")
                .join("rapidocr"),
        ];
        for dir in candidates {
            let exe = dir.join(exe_name);
            let models = dir.join("models");
            if exe.is_file()
                && models.join("ch_PP-OCRv4_det_infer.onnx").is_file()
                && models.join("rec_ch_PP-OCRv4_infer.onnx").is_file()
                && models.join("dict_chinese.txt").is_file()
            {
                return Some((dir, exe));
            }
        }
        None
    }

    pub fn is_available(&self) -> bool {
        self.resolve_dir().is_some()
    }

    pub fn warmup(&self) {
        if self.is_available() {
            let _ = self.ensure_started();
        }
    }

    fn ensure_started(&self) -> Result<(), String> {
        let (dir, exe) = self
            .resolve_dir()
            .ok_or_else(|| "RapidOCR 未安装".to_string())?;

        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(d) = guard.as_mut() {
            if d.dir == dir && matches!(d.child.try_wait(), Ok(None)) {
                return Ok(());
            }
            let _ = d.child.kill();
            *guard = None;
        }

        let models = dir.join("models");
        let logical_cores = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);
        let optimal_threads = if logical_cores >= 8 {
            3
        } else {
            logical_cores.clamp(2, 4)
        };

        let mut cmd = Command::new(&exe);
        cmd.current_dir(&dir)
            .arg(format!("--models={}", models.display()))
            .arg("--det=ch_PP-OCRv4_det_infer.onnx")
            .arg("--cls=ch_ppocr_mobile_v2.0_cls_infer.onnx")
            .arg("--rec=rec_ch_PP-OCRv4_infer.onnx")
            .arg("--keys=dict_chinese.txt")
            .arg("--padding=12")
            .arg("--maxSideLen=1280")
            .arg("--boxScoreThresh=0.45")
            .arg("--boxThresh=0.3")
            .arg("--unClipRatio=1.65")
            .arg("--doAngle=0")
            .arg("--mostAngle=0")
            .arg(format!("--numThread={}", optimal_threads))
            .arg("--ensureAscii=0")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());

        #[cfg(target_os = "windows")]
        cmd.creation_flags(CREATE_NO_WINDOW);

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("启动 RapidOCR 失败: {}", e))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "无法打开 RapidOCR stdin".to_string())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "无法打开 RapidOCR stdout".to_string())?;

        let (tx, rx) = mpsc::channel::<String>();
        std::thread::Builder::new()
            .name("poptrans-rapidocr-reader".to_string())
            .spawn(move || {
                let reader = BufReader::new(stdout);
                for line in reader.lines().map_while(Result::ok) {
                    let trimmed = line.trim().to_string();
                    if !trimmed.is_empty() && tx.send(trimmed).is_err() {
                        break;
                    }
                }
            })
            .ok();

        let deadline = Instant::now() + Duration::from_secs(10);
        let mut ready = false;
        while Instant::now() < deadline {
            let rem = deadline.saturating_duration_since(Instant::now());
            match rx.recv_timeout(rem.min(Duration::from_millis(500))) {
                Ok(line) => {
                    if line.contains("OCR init completed") {
                        ready = true;
                        break;
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if matches!(child.try_wait(), Ok(Some(_)) | Err(_)) {
                        break;
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }

        if !ready {
            let _ = child.kill();
            return Err("RapidOCR 引擎初始化超时".to_string());
        }

        *guard = Some(DaemonInner {
            child,
            stdin,
            rx,
            dir,
        });
        Ok(())
    }

    pub fn recognize_file(&self, image_path: &Path, timeout_ms: u64) -> Result<String, String> {
        self.ensure_started()?;
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let daemon = guard
            .as_mut()
            .ok_or_else(|| "RapidOCR 引擎未就绪".to_string())?;

        let payload = json!({
            "image_path": image_path.to_string_lossy()
        });
        let line = format!("{}\n", payload);
        if let Err(e) = daemon
            .stdin
            .write_all(line.as_bytes())
            .and_then(|_| daemon.stdin.flush())
        {
            let _ = daemon.child.kill();
            *guard = None;
            return Err(format!("写入 RapidOCR 失败: {}", e));
        }

        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        while Instant::now() < deadline {
            let rem = deadline.saturating_duration_since(Instant::now());
            match daemon.rx.recv_timeout(rem) {
                Ok(out_line) => {
                    if !out_line.starts_with('{') {
                        continue;
                    }
                    let parsed: Value = serde_json::from_str(&out_line)
                        .map_err(|_| "RapidOCR 输出解析失败".to_string())?;
                    let code = parsed.get("code").and_then(|v| v.as_i64()).unwrap_or(-1);
                    if code == 101 {
                        return Ok(String::new());
                    }
                    if code != 100 {
                        let detail = parsed
                            .get("data")
                            .map(|d| d.to_string())
                            .unwrap_or_default();
                        return Err(format!("RapidOCR 识别失败 (code {}): {}", code, detail));
                    }
                    let items = parsed
                        .get("data")
                        .and_then(|d| d.as_array())
                        .cloned()
                        .unwrap_or_default();
                    return Ok(format_ocr_boxes(&items));
                }
                Err(mpsc::RecvTimeoutError::Timeout) => break,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    let _ = daemon.child.kill();
                    *guard = None;
                    return Err("RapidOCR 进程已退出".to_string());
                }
            }
        }

        let _ = daemon.child.kill();
        *guard = None;
        Err("RapidOCR 识别超时".to_string())
    }

    pub fn stop(&self) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(mut d) = guard.take() {
            let _ = d.child.kill();
        }
    }
}

impl Drop for RapidOcrManager {
    fn drop(&mut self) {
        self.stop();
    }
}

#[derive(Debug, Clone)]
struct OcrBox {
    text: String,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    cy: f64,
    h: f64,
}

fn is_cjk_char(ch: char) -> bool {
    matches!(
        ch,
        '\u{3040}'..='\u{30ff}'
            | '\u{3400}'..='\u{4dbf}'
            | '\u{4e00}'..='\u{9fff}'
            | '\u{f900}'..='\u{faff}'
            | '\u{ff00}'..='\u{ffef}'
    )
}

pub fn format_ocr_boxes(items: &[Value]) -> String {
    let mut boxes = Vec::new();
    for it in items {
        let Some(text) = it.get("text").and_then(|v| v.as_str()) else {
            continue;
        };
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        if let Some(pts) = it.get("box").and_then(|v| v.as_array()) {
            if pts.len() == 4 {
                for p in pts {
                    let x = p.get(0).and_then(|v| v.as_f64()).unwrap_or(0.0);
                    let y = p.get(1).and_then(|v| v.as_f64()).unwrap_or(0.0);
                    min_x = min_x.min(x);
                    max_x = max_x.max(x);
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                }
            }
        }
        if !min_x.is_finite() {
            min_x = 0.0;
            max_x = 1.0;
            min_y = 0.0;
            max_y = 1.0;
        }
        boxes.push(OcrBox {
            text: trimmed.to_string(),
            min_x,
            max_x,
            min_y,
            cy: (min_y + max_y) / 2.0,
            h: (max_y - min_y).max(1.0),
        });
    }

    if boxes.is_empty() {
        return String::new();
    }

    boxes.sort_by(|a, b| {
        a.min_y
            .partial_cmp(&b.min_y)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                a.min_x
                    .partial_cmp(&b.min_x)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    });

    let mut lines: Vec<(Vec<OcrBox>, f64, f64)> = Vec::new();
    for b in boxes {
        let mut matched_idx = None;
        for (idx, line) in lines.iter().enumerate() {
            let n = line.0.len() as f64;
            let avg_cy = line.1 / n;
            let avg_h = line.2 / n;
            let tol = (avg_h.min(b.h) * 0.55).max(8.0);
            if (b.cy - avg_cy).abs() <= tol {
                matched_idx = Some(idx);
                break;
            }
        }
        if let Some(idx) = matched_idx {
            let line = &mut lines[idx];
            line.1 += b.cy;
            line.2 += b.h;
            line.0.push(b);
        } else {
            let cy = b.cy;
            let h = b.h;
            lines.push((vec![b], cy, h));
        }
    }

    lines.sort_by(|a, b| {
        let ay = a.1 / a.0.len() as f64;
        let by = b.1 / b.0.len() as f64;
        ay.partial_cmp(&by).unwrap_or(std::cmp::Ordering::Equal)
    });

    let mut out_lines = Vec::new();
    for (mut items, _, _) in lines {
        items.sort_by(|a, b| {
            a.min_x
                .partial_cmp(&b.min_x)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut text = String::new();
        for i in 0..items.len() {
            let cur = &items[i].text;
            if text.is_empty() {
                text.push_str(cur);
                continue;
            }
            let prev_char = text.chars().last().unwrap_or(' ');
            let next_char = cur.chars().next().unwrap_or(' ');
            let gap = items[i].min_x - items[i - 1].max_x;
            let needs_space =
                (!is_cjk_char(prev_char) && !is_cjk_char(next_char)) || gap > items[i].h * 0.65;
            if needs_space {
                text.push(' ');
            }
            text.push_str(cur);
        }
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            out_lines.push(trimmed.to_string());
        }
    }

    out_lines.join("\n").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_ocr_boxes_orders_lines_and_handles_cjk_spacing() {
        let items = vec![
            json!({ "text": "World", "box": [[60, 10], [110, 10], [110, 30], [60, 30]] }),
            json!({ "text": "Hello", "box": [[10, 11], [52, 11], [52, 31], [10, 31]] }),
            json!({ "text": "世界", "box": [[54, 50], [90, 50], [90, 72], [54, 72]] }),
            json!({ "text": "你好", "box": [[10, 50], [50, 50], [50, 72], [10, 72]] }),
        ];
        assert_eq!(format_ocr_boxes(&items), "Hello World\n你好世界");
    }
}
