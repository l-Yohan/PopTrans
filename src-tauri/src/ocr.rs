use crate::rapid_ocr::RapidOcrManager;
use crate::translators::build_http_client;
use base64::Engine;
use image::imageops::FilterType;
use image::{ImageFormat, Rgb, RgbImage};
use regex::Regex;
use serde_json::{json, Value};
use std::io::Cursor;
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

fn estimate_border_color(img: &RgbImage) -> Rgb<u8> {
    let w = img.width().max(1);
    let h = img.height().max(1);
    let pts = [
        img.get_pixel(0, 0),
        img.get_pixel(w - 1, 0),
        img.get_pixel(0, h - 1),
        img.get_pixel(w - 1, h - 1),
    ];
    let mut r = 0u32;
    let mut g = 0u32;
    let mut b = 0u32;
    for p in pts {
        r += p[0] as u32;
        g += p[1] as u32;
        b += p[2] as u32;
    }
    Rgb([(r / 4) as u8, (g / 4) as u8, (b / 4) as u8])
}

fn rgb_luma(p: &Rgb<u8>) -> u8 {
    ((77u32 * p[0] as u32 + 150u32 * p[1] as u32 + 29u32 * p[2] as u32) >> 8) as u8
}

fn build_luma_histogram(src: &RgbImage) -> ([u64; 256], u64) {
    let mut hist = [0u64; 256];
    let w = src.width();
    let h = src.height();
    let step = if (w as u64) * (h as u64) > 200_000 { 2 } else { 1 };
    let mut total = 0u64;
    let mut y = 0;
    while y < h {
        let mut x = 0;
        while x < w {
            let l = rgb_luma(src.get_pixel(x, y)) as usize;
            hist[l] += 1;
            total += 1;
            x += step;
        }
        y += step;
    }
    (hist, total.max(1))
}

fn hist_percentile(hist: &[u64; 256], total: u64, pct: f64) -> u8 {
    let target = ((total as f64) * pct.clamp(0.0, 1.0)).round() as u64;
    let mut acc = 0u64;
    for (v, &c) in hist.iter().enumerate() {
        acc += c;
        if acc >= target {
            return v as u8;
        }
    }
    255
}

fn is_dark_background(src: &RgbImage) -> bool {
    let (hist, total) = build_luma_histogram(src);
    let median = hist_percentile(&hist, total, 0.50);
    if median < 120 {
        return true;
    }
    let bg = estimate_border_color(src);
    rgb_luma(&bg) < 110 && median < 138
}

fn normalize_for_ocr_light_bg(src: &RgbImage) -> RgbImage {
    let invert = is_dark_background(src);
    let w = src.width();
    let h = src.height();
    let mut lumas = Vec::with_capacity((w as usize) * (h as usize));
    let mut hist = [0u64; 256];

    for p in src.pixels() {
        let mut l = rgb_luma(p);
        if invert {
            l = 255 - l;
        }
        lumas.push(l);
        hist[l as usize] += 1;
    }

    let total = (lumas.len() as u64).max(1);
    let bg_hi = hist_percentile(&hist, total, 0.80).max(140);
    let fg_lo = hist_percentile(&hist, total, 0.01).min(bg_hi.saturating_sub(35));
    let span = (bg_hi.saturating_sub(fg_lo)).max(1) as f32;

    let mut out = RgbImage::new(w, h);
    for (px, l) in out.pixels_mut().zip(lumas.into_iter()) {
        let v = if l >= bg_hi {
            255u8
        } else if l <= fg_lo {
            0u8
        } else {
            (((l - fg_lo) as f32 / span) * 255.0).round().clamp(0.0, 255.0) as u8
        };
        *px = Rgb([v, v, v]);
    }
    out
}

fn scaled_size(w: u32, h: u32, scale: f64, max_side: u32) -> (u32, u32) {
    let ratio = scale.min(max_side as f64 / w.max(h).max(1) as f64);
    let fit = |n: u32| ((n as f64 * ratio).round() as u32).max(1);
    (fit(w), fit(h))
}

// Trim only uniform margins of oversized crops. Keep context around every foreground pixel.
fn trim_large_crop(img: &RgbImage) -> Option<RgbImage> {
    let (w,h) = img.dimensions();
    if w.max(h) <= 1280 { return None; }
    let bg = *img.get_pixel(0,0);
    let mut bounds = (w,h,0,0);
    for (x,y,p) in img.enumerate_pixels() {
        if *p != bg {
            bounds.0 = bounds.0.min(x);
            bounds.1 = bounds.1.min(y);
            bounds.2 = bounds.2.max(x+1);
            bounds.3 = bounds.3.max(y+1);
        }
    }
    if bounds.0 == w { return None; }
    let x = bounds.0.saturating_sub(16);
    let y = bounds.1.saturating_sub(16);
    let cw = (bounds.2+16).min(w)-x;
    let ch = (bounds.3+16).min(h)-y;
    if cw.max(ch) as f64 > 0.9 * w.max(h) as f64 { return None; }
    Some(image::imageops::crop_imm(img,x,y,cw,ch).to_image())
}

pub fn prepare_image_for_winrt_ocr(src: &RgbImage) -> RgbImage {
    let sw = src.width();
    let sh = src.height();
    let scale = if sh < 90 && sw < 1000 {
        3.0
    } else if sh < 240 && sw < 1200 {
        2.6
    } else if sh < 450 && sw < 1400 {
        2.0
    } else {
        1.5
    };

    let (nw, nh) = scaled_size(sw, sh, scale, 2600);
    let pad = 32u32;

    let normalized = normalize_for_ocr_light_bg(src);
    let resized = if nw == sw && nh == sh {
        normalized
    } else {
        image::imageops::resize(&normalized, nw, nh, FilterType::CatmullRom)
    };

    let mut out = RgbImage::from_pixel(nw + pad * 2, nh + pad * 2, Rgb([255, 255, 255]));
    image::imageops::overlay(&mut out, &resized, pad as i64, pad as i64);
    out
}

fn prepare_image_color_fallback(src: &RgbImage) -> RgbImage {
    let sw = src.width();
    let sh = src.height();
    let scale = if sh < 120 && sw < 1000 {
        2.6
    } else if sh < 300 && sw < 1300 {
        2.0
    } else {
        1.2
    };
    let (nw, nh) = scaled_size(sw, sh, scale, 2400);
    let pad = 24u32;
    let bg = estimate_border_color(src);
    let resized = if nw == sw && nh == sh {
        src.clone()
    } else {
        image::imageops::resize(src, nw, nh, FilterType::CatmullRom)
    };
    let mut out = RgbImage::from_pixel(nw + pad * 2, nh + pad * 2, bg);
    image::imageops::overlay(&mut out, &resized, pad as i64, pad as i64);
    out
}

pub fn prepare_image_for_rapid_ocr(src: &RgbImage) -> RgbImage {
    let sw = src.width();
    let sh = src.height();
    let scale = if sh < 90 && sw < 1200 {
        2.0
    } else if sh < 220 && sw < 1300 {
        1.5
    } else {
        1.0
    };

    let (nw, nh) = scaled_size(sw, sh, scale, 1920);
    let pad = 16u32;
    let bg = estimate_border_color(src);

    let resized = if nw == sw && nh == sh {
        src.clone()
    } else {
        image::imageops::resize(src, nw, nh, FilterType::Lanczos3)
    };

    let mut out = RgbImage::from_pixel(nw + pad * 2, nh + pad * 2, bg);
    image::imageops::overlay(&mut out, &resized, pad as i64, pad as i64);
    out
}

pub fn rgb_to_png_bytes(img: &RgbImage) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    img.write_to(&mut Cursor::new(&mut buf), ImageFormat::Png)
        .map_err(|e| format!("PNG 编码失败: {}", e))?;
    Ok(buf)
}

pub fn rgb_to_data_url(img: &RgbImage) -> Result<String, String> {
    let png = rgb_to_png_bytes(img)?;
    Ok(format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(png)
    ))
}

pub fn decode_data_url_to_rgb(data_url: &str) -> Result<(String, Vec<u8>, RgbImage), String> {
    let trimmed = data_url.trim();
    let (mime, b64) = if let Some(rest) = trimmed.strip_prefix("data:") {
        if let Some((meta, payload)) = rest.split_once(',') {
            let m = meta.split(';').next().unwrap_or("image/png").to_string();
            (m, payload.trim())
        } else {
            ("image/png".to_string(), trimmed)
        }
    } else {
        ("image/png".to_string(), trimmed)
    };
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(b64)
        .map_err(|e| format!("图片 Base64 解码失败: {}", e))?;
    let dyn_img =
        image::load_from_memory(&bytes).map_err(|e| format!("图片解析失败: {}", e))?;
    Ok((mime, bytes, dyn_img.to_rgb8()))
}

fn clean_cjk_spaces(text: &str) -> String {
    static RE_CJK: OnceLock<Regex> = OnceLock::new();
    static RE_SP: OnceLock<Regex> = OnceLock::new();
    let re_cjk = RE_CJK.get_or_init(|| {
        Regex::new(r"([\u4e00-\u9fff])\s+([\u4e00-\u9fff])").unwrap()
    });
    let re_sp = RE_SP.get_or_init(|| Regex::new(r"[ \t]+").unwrap());

    let mut out = Vec::new();
    for line in text.lines() {
        let mut s = re_sp.replace_all(line.trim(), " ").to_string();
        loop {
            let next = re_cjk.replace_all(&s, "$1$2").to_string();
            if next == s {
                break;
            }
            s = next;
        }
        if !s.is_empty() {
            out.push(s);
        }
    }
    out.join("\n").trim().to_string()
}

#[cfg(target_os = "windows")]
fn is_cjk_char(ch: char) -> bool {
    ('\u{4E00}'..='\u{9FFF}').contains(&ch)
        || ('\u{3400}'..='\u{4DBF}').contains(&ch)
        || ('\u{3040}'..='\u{30FF}').contains(&ch)
}

#[cfg(target_os = "windows")]
fn score_ocr_text(text: &str) -> i32 {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return -1000;
    }
    let mut score = 0i32;
    let mut ascii_words = 0i32;
    let mut cjk_count = 0i32;
    let mut isolated_cjk = 0i32;
    let mut kana_count = 0i32;

    for (i, &ch) in chars.iter().enumerate() {
        if ch.is_ascii_alphanumeric() {
            score += 2;
            ascii_words += 1;
        } else if ('\u{4E00}'..='\u{9FFF}').contains(&ch) {
            cjk_count += 1;
            let prev_cjk = i > 0 && is_cjk_char(chars[i - 1]);
            let next_cjk = i + 1 < chars.len() && is_cjk_char(chars[i + 1]);
            if !prev_cjk && !next_cjk {
                isolated_cjk += 1;
            } else {
                score += 3;
            }
        } else if ('\u{3040}'..='\u{30FF}').contains(&ch) {
            kana_count += 1;
        } else if ch.is_ascii_punctuation() || ch.is_whitespace() {
            score += 1;
        } else {
            score -= 2;
        }
    }

    // Penalize stray single CJK/kana artifacts mixed into predominantly Latin text
    if ascii_words > cjk_count * 2 {
        score -= isolated_cjk * 8;
        score -= kana_count * 10;
    } else {
        score += isolated_cjk;
    }
    score
}

#[cfg(target_os = "windows")]
fn recognize_with_engine(
    engine: &windows::Media::Ocr::OcrEngine,
    bitmap: &windows::Graphics::Imaging::SoftwareBitmap,
) -> Result<String, String> {
    let result = engine
        .RecognizeAsync(bitmap)
        .map_err(|e| format!("OCR 识别启动失败: {}", e))?
        .join()
        .map_err(|e| format!("OCR 识别执行失败: {}", e))?;

    let mut lines_out = Vec::new();
    if let Ok(lines) = result.Lines() {
        let count = lines.Size().unwrap_or(0);
        for i in 0..count {
            if let Ok(line) = lines.GetAt(i) {
                if let Ok(txt) = line.Text() {
                    let t = txt.to_string();
                    if !t.trim().is_empty() {
                        lines_out.push(t);
                    }
                }
            }
        }
    }
    let raw_text = if lines_out.is_empty() {
        result.Text().map(|s| s.to_string()).unwrap_or_default()
    } else {
        lines_out.join("\n")
    };
    Ok(clean_cjk_spaces(&raw_text))
}

#[cfg(target_os = "windows")]
fn rgb_to_winrt_bitmap(
    img: &RgbImage,
) -> Result<windows::Graphics::Imaging::SoftwareBitmap, String> {
    use windows::Graphics::Imaging::{BitmapDecoder, BitmapPixelFormat, SoftwareBitmap};
    use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};

    let png_bytes = rgb_to_png_bytes(img)?;
    let stream =
        InMemoryRandomAccessStream::new().map_err(|e| format!("创建 OCR 内存流失败: {}", e))?;
    let writer =
        DataWriter::CreateDataWriter(&stream).map_err(|e| format!("创建 OCR 写入器失败: {}", e))?;
    writer
        .WriteBytes(&png_bytes)
        .map_err(|e| format!("写入 OCR 图片失败: {}", e))?;
    writer
        .StoreAsync()
        .map_err(|e| format!("StoreAsync 失败: {}", e))?
        .join()
        .map_err(|e| format!("OCR 写入流等待失败: {}", e))?;
    writer
        .FlushAsync()
        .map_err(|e| format!("FlushAsync 失败: {}", e))?
        .join()
        .map_err(|e| format!("OCR 刷新流失败: {}", e))?;
    let _ = writer.DetachStream();
    stream
        .Seek(0)
        .map_err(|e| format!("OCR 流重置失败: {}", e))?;

    let decoder = BitmapDecoder::CreateAsync(&stream)
        .map_err(|e| format!("创建 BitmapDecoder 失败: {}", e))?
        .join()
        .map_err(|e| format!("解码图片失败: {}", e))?;
    let mut bitmap = decoder
        .GetSoftwareBitmapAsync()
        .map_err(|e| format!("获取 SoftwareBitmap 失败: {}", e))?
        .join()
        .map_err(|e| format!("转换 SoftwareBitmap 失败: {}", e))?;

    if bitmap.BitmapPixelFormat().ok() != Some(BitmapPixelFormat::Bgra8) {
        bitmap = SoftwareBitmap::Convert(&bitmap, BitmapPixelFormat::Bgra8)
            .map_err(|e| format!("转换 Bgra8 失败: {}", e))?;
    }
    Ok(bitmap)
}

#[cfg(target_os = "windows")]
pub fn run_local_native_ocr_from_rgb(img: &RgbImage) -> Result<(String, String), String> {
    use windows::Media::Ocr::OcrEngine;
    use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }

    let primary_engine = OcrEngine::TryCreateFromUserProfileLanguages()
        .ok()
        .or_else(|| {
            OcrEngine::AvailableRecognizerLanguages()
                .ok()
                .and_then(|langs| {
                    if langs.Size().unwrap_or(0) > 0 {
                        langs
                            .GetAt(0)
                            .ok()
                            .and_then(|l| OcrEngine::TryCreateFromLanguage(&l).ok())
                    } else {
                        None
                    }
                })
        })
        .ok_or_else(|| "Windows 本地 OCR 引擎不可用，请确认已安装系统语言包".to_string())?;

    let primary_lang = primary_engine
        .RecognizerLanguage()
        .ok()
        .and_then(|l| l.LanguageTag().ok())
        .map(|s| s.to_string())
        .unwrap_or_else(|| "系统默认".to_string());

    // Optional secondary English engine when user profile language is non-English (e.g. zh-Hans-CN)
    let english_engine = if !primary_lang.to_ascii_lowercase().starts_with("en") {
        OcrEngine::AvailableRecognizerLanguages()
            .ok()
            .and_then(|langs| {
                let count = langs.Size().unwrap_or(0);
                for i in 0..count {
                    if let Ok(l) = langs.GetAt(i) {
                        if let Ok(tag) = l.LanguageTag() {
                            if tag.to_string().to_ascii_lowercase().starts_with("en") {
                                if let Ok(eng) = OcrEngine::TryCreateFromLanguage(&l) {
                                    return Some((tag.to_string(), eng));
                                }
                            }
                        }
                    }
                }
                None
            })
    } else {
        None
    };

    let prepared = prepare_image_for_winrt_ocr(img);
    let bitmap = rgb_to_winrt_bitmap(&prepared)?;
    let mut best_text = recognize_with_engine(&primary_engine, &bitmap)?;
    let mut best_lang = primary_lang.clone();
    let mut best_score = score_ocr_text(&best_text);

    if let Some((en_tag, en_eng)) = &english_engine {
        if let Ok(en_text) = recognize_with_engine(en_eng, &bitmap) {
            let en_score = score_ocr_text(&en_text);
            if en_score > best_score + 4 {
                best_text = en_text;
                best_lang = en_tag.clone();
                best_score = en_score;
            }
        }
    }

    // Fallback to color upscaled image if normalized grayscale yielded empty or very poor output
    if best_text.trim().is_empty() || best_score < 6 {
        let fallback_img = prepare_image_color_fallback(img);
        if let Ok(fb_bitmap) = rgb_to_winrt_bitmap(&fallback_img) {
            if let Ok(fb_text) = recognize_with_engine(&primary_engine, &fb_bitmap) {
                let fb_score = score_ocr_text(&fb_text);
                if fb_score > best_score {
                    best_text = fb_text;
                    best_lang = primary_lang;
                }
            }
        }
    }

    Ok((format!("Windows 本地离线 OCR ({})", best_lang), best_text))
}

#[cfg(target_os = "macos")]
pub fn run_local_native_ocr_from_rgb(img: &RgbImage) -> Result<(String, String), String> {
    let prepared = prepare_image_for_winrt_ocr(img);
    let tmp_path = std::env::temp_dir().join(format!(
        "poptrans_vision_{}.png",
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
    ));
    prepared
        .save(&tmp_path)
        .map_err(|e| format!("保存临时图片失败: {}", e))?;

    let script = r#"
ObjC.import('Vision');
ObjC.import('AppKit');
ObjC.import('Foundation');

function run(argv) {
  var path = argv[0];
  var nsUrl = $.NSURL.fileURLWithPath(path);
  var reqHandler = $.VNImageRequestHandler.alloc.initWithURLOptions(nsUrl, $());
  var request = $.VNRecognizeTextRequest.alloc.init;
  request.recognitionLevel = $.VNRequestTextRecognitionLevelAccurate;
  request.usesLanguageCorrection = true;
  request.recognitionLanguages = $(['zh-Hans', 'zh-Hant', 'en-US']);
  var ok = reqHandler.performRequestsError($([request]), null);
  if (!ok) {
    return JSON.stringify({ ok: false, error: 'Vision OCR 执行失败' });
  }
  var results = request.results;
  var lines = [];
  var count = results.count;
  for (var i = 0; i < count; i++) {
    var obs = results.objectAtIndex(i);
    var cands = obs.topCandidates(1);
    if (cands.count > 0) {
      lines.push(ObjC.unwrap(cands.objectAtIndex(0).string));
    }
  }
  return JSON.stringify({ ok: true, text: lines.join('\n') });
}
"#;

    let output = std::process::Command::new("osascript")
        .arg("-l")
        .arg("JavaScript")
        .arg("-e")
        .arg(script)
        .arg(&tmp_path)
        .output();
    let _ = std::fs::remove_file(&tmp_path);

    let output = output.map_err(|e| format!("调用 macOS Vision OCR 失败: {}", e))?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let parsed: Value = serde_json::from_str(&stdout)
        .map_err(|_| format!("macOS Vision OCR 输出异常: {}", stdout))?;
    if !parsed.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
        let err = parsed
            .get("error")
            .and_then(|v| v.as_str())
            .unwrap_or("未识别出文字");
        return Err(err.to_string());
    }
    let text = parsed
        .get("text")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    Ok((
        "macOS Vision 离线 OCR".to_string(),
        clean_cjk_spaces(&text),
    ))
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub fn run_local_native_ocr_from_rgb(_img: &RgbImage) -> Result<(String, String), String> {
    Err("当前平台暂未内置原生离线 OCR，可在 data/rapidocr 放置 PP-OCRv4 模型或改用 AI 视觉 OCR".to_string())
}

pub fn run_local_ocr_best(
    img: &RgbImage,
    rapid_ocr: &RapidOcrManager,
    temp_dir: &Path,
) -> Result<(String, String), String> {
    if img.width() == 0 || img.height() == 0 {
        return Err("图片尺寸为空".into());
    }
    if img.pixels().all(|p| p == img.get_pixel(0,0)) {
        return Ok(("本地 OCR".into(), String::new()));
    }
    let trimmed = trim_large_crop(img);
    let img = trimmed.as_ref().unwrap_or(img);
    if rapid_ocr.is_available() {
        let prep = prepare_image_for_rapid_ocr(img);
        if let Ok(file) = tempfile::Builder::new().prefix("ocr_").suffix(".bmp").tempfile_in(temp_dir) {
            let path = file.into_temp_path();
            if prep.save(&path).is_ok() {
                if let Ok(text) = rapid_ocr.recognize_file(&path, 5500) {
                    if !text.trim().is_empty() {
                        return Ok(("PP-OCRv4 高精度离线 OCR".to_string(), text));
                    }
                }
            }
        }
    }
    run_local_native_ocr_from_rgb(img)
}

pub async fn run_ai_vision_ocr(
    image_data_url: &str,
    ai_config: &Value,
    proxy_url: &str,
) -> Result<Value, String> {
    let t0 = Instant::now();
    let base_url = ai_config
        .get("baseUrl")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .trim_end_matches('/');
    let api_key = ai_config
        .get("apiKey")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let vision_model = ai_config
        .get("visionModel")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .or_else(|| ai_config.get("model").and_then(|v| v.as_str()))
        .unwrap_or("gpt-4o-mini")
        .trim();

    let is_local = base_url.starts_with("http://127.0.0.1")
        || base_url.starts_with("http://localhost")
        || base_url.starts_with("https://127.0.0.1")
        || base_url.starts_with("https://localhost");

    if base_url.is_empty() || (api_key.is_empty() && !is_local) {
        return Err("使用 AI 视觉 OCR 需要先在「插件设置 → AI 语境翻译」中填写支持视觉的模型 API Key（如 GPT-4o / Gemini / 通义千问 VL / 智谱 GLM-4V）".to_string());
    }
    if image_data_url.trim().is_empty() {
        return Err("请粘贴或上传一张图片".to_string());
    }
    let data_url = if image_data_url.starts_with("data:") {
        image_data_url.to_string()
    } else {
        format!("data:image/png;base64,{}", image_data_url)
    };

    let endpoint = if base_url.ends_with("/chat/completions") {
        base_url.to_string()
    } else {
        format!("{}/chat/completions", base_url)
    };

    let client = build_http_client(proxy_url, Duration::from_secs(45))?;
    let mut req = client.post(&endpoint).header("Content-Type", "application/json");
    if !api_key.is_empty() {
        req = req.header("Authorization", format!("Bearer {}", api_key));
    }

    let resp = req
        .json(&json!({
            "model": vision_model,
            "temperature": 0.1,
            "messages": [
                {
                    "role": "user",
                    "content": [
                        {
                            "type": "text",
                            "text": "请精确识别并提取这张图片中的所有文字内容。保持原有段落和代码/公式结构，不要添加任何额外说明、前缀或翻译，只输出识别到的原文。"
                        },
                        {
                            "type": "image_url",
                            "image_url": { "url": data_url }
                        }
                    ]
                }
            ]
        }))
        .send()
        .await
        .map_err(|e| format!("AI 视觉 OCR 请求失败: {}", e))?;

    let status = resp.status();
    let body_text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        let detail = serde_json::from_str::<Value>(&body_text)
            .ok()
            .and_then(|v| {
                v.get("error")
                    .and_then(|e| e.get("message"))
                    .or_else(|| v.get("message"))
                    .and_then(|m| m.as_str())
                    .map(|s| s.to_string())
            })
            .unwrap_or_else(|| body_text.chars().take(140).collect());
        return Err(format!(
            "AI 视觉 OCR 失败 (HTTP {}){}",
            status.as_u16(),
            if detail.is_empty() {
                String::new()
            } else {
                format!(": {}", detail)
            }
        ));
    }

    let data: Value =
        serde_json::from_str(&body_text).map_err(|_| "AI 视觉 OCR 响应解析失败".to_string())?;
    let text = data
        .pointer("/choices/0/message/content")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();

    Ok(json!({
        "mode": "ai",
        "engine": format!("AI 视觉 OCR ({})", vision_model),
        "text": text,
        "latencyMs": t0.elapsed().as_millis() as u64
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ocr_preprocessors_upscale_small_crops_and_pad() {
        let small = RgbImage::from_pixel(200, 50, Rgb([245, 245, 245]));
        let w_out = prepare_image_for_winrt_ocr(&small);
        assert_eq!(w_out.width(), 200 * 3 + 32 * 2);
        assert_eq!(w_out.height(), 50 * 3 + 32 * 2);

        let r_out = prepare_image_for_rapid_ocr(&small);
        assert_eq!(r_out.width(), 200 * 2 + 16 * 2);
        assert_eq!(r_out.height(), 50 * 2 + 16 * 2);
    }

    #[test]
    fn huge_crops_preserve_aspect_ratio_and_foreground() {
        assert_eq!(scaled_size(3200, 80, 2., 1920), (1920,48));
        assert_eq!(scaled_size(80, 3200, 2., 2400), (60,2400));
        let mut image = RgbImage::from_pixel(3200,80,Rgb([255;3]));
        image.put_pixel(6,5,Rgb([0;3]));
        image.put_pixel(310,32,Rgb([1;3]));
        let trimmed = trim_large_crop(&image).unwrap();
        assert_eq!(trimmed.dimensions(),(327,49));
        assert_eq!(trimmed.get_pixel(310,32), &Rgb([1;3]));
    }

    #[test]
    fn dark_background_inverts_to_light_bg_with_dark_text() {
        let mut dark = RgbImage::from_pixel(120, 40, Rgb([26, 26, 28]));
        for x in 20..100 {
            dark.put_pixel(x, 20, Rgb([225, 225, 225]));
        }
        assert!(is_dark_background(&dark));
        let norm = normalize_for_ocr_light_bg(&dark);
        assert!(norm.get_pixel(0, 0)[0] >= 245);
        assert!(norm.get_pixel(50, 20)[0] <= 20);
    }
}
