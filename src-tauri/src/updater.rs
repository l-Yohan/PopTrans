use crate::translators::build_http_client;
use futures_util::StreamExt;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;

pub const REPO_OWNER: &str = "l-Yohan";
pub const REPO_NAME: &str = "PopTrans";
pub const REPO_RELEASES_URL: &str = "https://github.com/l-Yohan/PopTrans/releases";

pub fn normalize_version(v: &str) -> String {
    let s = v.trim().trim_start_matches(['v', 'V']);
    let core = s.split([' ', '(']).next().unwrap_or(s).trim();
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() >= 3 {
        let a = parts[0].parse::<u64>().unwrap_or(0);
        let b = parts[1].parse::<u64>().unwrap_or(0);
        let c = parts[2]
            .chars()
            .take_while(|ch| ch.is_ascii_digit())
            .collect::<String>()
            .parse::<u64>()
            .unwrap_or(0);
        format!("{}.{}.{}", a, b, c)
    } else {
        core.to_string()
    }
}

pub fn compare_semver(a: &str, b: &str) -> i32 {
    let parse = |s: &str| -> [u64; 3] {
        let n = normalize_version(s);
        let mut out = [0u64; 3];
        for (i, p) in n.split('.').take(3).enumerate() {
            out[i] = p.parse::<u64>().unwrap_or(0);
        }
        out
    };
    let pa = parse(a);
    let pb = parse(b);
    for i in 0..3 {
        if pa[i] > pb[i] {
            return 1;
        }
        if pa[i] < pb[i] {
            return -1;
        }
    }
    0
}

fn pick_best_asset(assets: &[Value]) -> Option<&Value> {
    #[cfg(target_os = "windows")]
    {
        let suffixes = ["-win-x64.zip"];
        for suf in suffixes {
            if let Some(a) = assets.iter().find(|item| {
                item.get("name")
                    .and_then(|v| v.as_str())
                    .map(|n| n.to_lowercase().ends_with(suf))
                    .unwrap_or(false)
            }) {
                return Some(a);
            }
        }
        None
    }
    #[cfg(target_os = "macos")]
    {
        let target_suf = if cfg!(target_arch = "aarch64") {
            "aarch64.dmg"
        } else {
            "x64.dmg"
        };
        assets
            .iter()
            .find(|item| {
                item.get("name")
                    .and_then(|v| v.as_str())
                    .map(|n| n.to_lowercase().ends_with(target_suf))
                    .unwrap_or(false)
            })
            .or_else(|| {
                assets.iter().find(|item| {
                    item.get("name")
                        .and_then(|v| v.as_str())
                        .map(|n| n.to_lowercase().ends_with(".dmg"))
                        .unwrap_or(false)
                })
            })
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        assets.first()
    }
}

pub async fn check_for_updates(current_version: &str, proxy_url: &str) -> Value {
    let clean_current = normalize_version(current_version);
    let checked_at = chrono::Utc::now().to_rfc3339();
    let api_url = format!(
        "https://api.github.com/repos/{}/{}/releases/latest",
        REPO_OWNER, REPO_NAME
    );

    let client = match build_http_client(proxy_url, Duration::from_secs(15)) {
        Ok(c) => c,
        Err(e) => {
            return json!({
                "ok": false,
                "hasUpdate": false,
                "currentVersion": clean_current,
                "latestVersion": "",
                "tag": "",
                "notes": "",
                "releaseUrl": REPO_RELEASES_URL,
                "downloadUrl": "",
                "assetName": "",
                "size": 0,
                "sha256": "",
                "canSelfUpdate": true,
                "checkedAt": checked_at,
                "error": e
            });
        }
    };

    let resp = client
        .get(&api_url)
        .header("User-Agent", format!("PopTrans/{}", clean_current))
        .header("Accept", "application/vnd.github+json")
        .send()
        .await;

    match resp {
        Ok(r) if r.status().is_success() => {
            let Ok(data) = r.json::<Value>().await else {
                return json!({
                    "ok": false,
                    "hasUpdate": false,
                    "currentVersion": clean_current,
                    "releaseUrl": REPO_RELEASES_URL,
                    "canSelfUpdate": true,
                    "checkedAt": checked_at,
                    "error": "解析 GitHub Release 响应失败"
                });
            };
            let tag = data
                .get("tag_name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let latest = normalize_version(tag);
            let assets = data
                .get("assets")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let asset = pick_best_asset(&assets);
            let sha256 = asset
                .and_then(|a| a.get("digest"))
                .and_then(|v| v.as_str())
                .and_then(|d| {
                    d.to_lowercase()
                        .strip_prefix("sha256:")
                        .map(|s| s.trim().to_string())
                })
                .unwrap_or_default();

            json!({
                "ok": true,
                "hasUpdate": compare_semver(&latest, &clean_current) > 0,
                "currentVersion": clean_current,
                "latestVersion": latest,
                "tag": if tag.is_empty() { format!("v{}", latest) } else { tag.to_string() },
                "notes": data.get("body").and_then(|v| v.as_str()).unwrap_or("").trim(),
                "releaseUrl": data.get("html_url").and_then(|v| v.as_str()).unwrap_or(REPO_RELEASES_URL),
                "downloadUrl": asset.and_then(|a| a.get("browser_download_url")).and_then(|v| v.as_str()).unwrap_or(""),
                "assetName": asset.and_then(|a| a.get("name")).and_then(|v| v.as_str()).unwrap_or(""),
                "size": asset.and_then(|a| a.get("size")).and_then(|v| v.as_u64()).unwrap_or(0),
                "sha256": sha256,
                "canSelfUpdate": cfg!(target_os = "windows"),
                "checkedAt": checked_at,
                "error": ""
            })
        }
        Ok(r) => json!({
            "ok": false,
            "hasUpdate": false,
            "currentVersion": clean_current,
            "releaseUrl": REPO_RELEASES_URL,
            "canSelfUpdate": cfg!(target_os = "windows"),
            "checkedAt": checked_at,
            "error": format!("检查更新失败 (HTTP {})", r.status().as_u16())
        }),
        Err(e) => json!({
            "ok": false,
            "hasUpdate": false,
            "currentVersion": clean_current,
            "releaseUrl": REPO_RELEASES_URL,
            "canSelfUpdate": cfg!(target_os = "windows"),
            "checkedAt": checked_at,
            "error": format!("网络请求失败: {}", e)
        }),
    }
}

pub async fn download_and_apply_update<F>(
    info: &Value,
    current_version: &str,
    data_dir: &Path,
    install_dir: &Path,
    proxy_url: &str,
    on_progress: F,
) -> Result<(), String>
where
    F: Fn(Value) + Send + Sync,
{
    let download_url = info
        .get("downloadUrl")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if download_url.is_empty() {
        return Err("未获取到有效的更新包下载地址，请先检查更新".to_string());
    }

    let update_dir = data_dir.join("tmp").join("update");
    let _ = fs::remove_dir_all(&update_dir);
    fs::create_dir_all(&update_dir).map_err(|e| format!("创建更新缓存目录失败: {}", e))?;

    let asset_name = info
        .get("assetName")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("PopTrans-update.zip");
    let pkg_path = update_dir.join(asset_name);
    let expected_size = info.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
    let expected_sha = info
        .get("sha256")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_lowercase();

    on_progress(json!({
        "stage": "downloading",
        "percent": 0,
        "downloadedBytes": 0,
        "totalBytes": expected_size
    }));

    let client = build_http_client(proxy_url, Duration::from_secs(120))?;
    let resp = client
        .get(download_url)
        .header("User-Agent", format!("PopTrans/{}", normalize_version(current_version)))
        .send()
        .await
        .map_err(|e| format!("下载更新包失败: {}", e))?;

    if !resp.status().is_success() {
        return Err(format!("下载更新包失败 (HTTP {})", resp.status().as_u16()));
    }
    let total_bytes = resp.content_length().unwrap_or(expected_size);
    let mut file = tokio::fs::File::create(&pkg_path)
        .await
        .map_err(|e| format!("写入更新包失败: {}", e))?;
    let mut stream = resp.bytes_stream();
    let mut hasher = Sha256::new();
    let mut downloaded = 0u64;
    let mut last_emit = Instant::now();

    while let Some(chunk) = stream.next().await {
        let bytes = chunk.map_err(|e| format!("下载中断: {}", e))?;
        file.write_all(&bytes)
            .await
            .map_err(|e| format!("写入更新包失败: {}", e))?;
        hasher.update(&bytes);
        downloaded += bytes.len() as u64;
        if last_emit.elapsed() >= Duration::from_millis(120)
            || (total_bytes > 0 && downloaded >= total_bytes)
        {
            last_emit = Instant::now();
            let percent = if total_bytes > 0 {
                ((downloaded as f64 / total_bytes as f64) * 100.0).min(99.0) as u64
            } else {
                0
            };
            on_progress(json!({
                "stage": "downloading",
                "percent": percent,
                "downloadedBytes": downloaded,
                "totalBytes": total_bytes
            }));
        }
    }
    file.flush()
        .await
        .map_err(|e| format!("保存更新包失败: {}", e))?;
    drop(file);

    if downloaded < 50_000 {
        return Err("下载的更新包体积异常，请重试".to_string());
    }
    let actual_sha = hex::encode(hasher.finalize());
    if !expected_sha.is_empty() && actual_sha != expected_sha {
        return Err("更新包 SHA-256 校验失败，已取消更新以确保安全".to_string());
    }

    #[cfg(target_os = "macos")]
    {
        let _ = (install_dir, current_version);
        on_progress(json!({
            "stage": "applying",
            "percent": 100,
            "message": "正在打开 macOS 安装包..."
        }));
        std::process::Command::new("open")
            .arg(&pkg_path)
            .spawn()
            .map_err(|e| format!("打开更新包失败: {}", e))?;
        return Ok(());
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;

        let stage_dir = update_dir.join("stage");
        on_progress(json!({
            "stage": "extracting",
            "percent": 100,
            "message": "正在校验并解压更新包..."
        }));

        let esc = |p: &Path| p.to_string_lossy().replace('\'', "''");
        let ps_extract = format!(
            "$ErrorActionPreference='Stop'; Add-Type -AssemblyName System.IO.Compression.FileSystem; if (Test-Path -LiteralPath '{stage}') {{ Remove-Item -LiteralPath '{stage}' -Recurse -Force }}; New-Item -ItemType Directory -Path '{stage}' -Force | Out-Null; [System.IO.Compression.ZipFile]::ExtractToDirectory('{zip}', '{stage}')",
            stage = esc(&stage_dir),
            zip = esc(&pkg_path)
        );
        let status = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &ps_extract])
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .map_err(|e| format!("解压更新包失败: {}", e))?;
        if !status.success() {
            return Err("解压更新包失败".to_string());
        }

        let extracted_root = if stage_dir.join("PopTrans.exe").is_file() {
            stage_dir.clone()
        } else {
            fs::read_dir(&stage_dir)
                .ok()
                .and_then(|rd| {
                    rd.flatten()
                        .map(|e| e.path())
                        .find(|p| p.is_dir() && p.join("PopTrans.exe").is_file())
                })
                .ok_or_else(|| "更新包结构异常，未找到 PopTrans.exe".to_string())?
        };

        on_progress(json!({
            "stage": "applying",
            "percent": 100,
            "message": "即将重启并完成更新..."
        }));

        let script_path = update_dir.join("_apply_update.ps1");
        let ps_apply = format!(
            r#"$ErrorActionPreference = 'Stop'
$ParentPid = {pid}
$InstallDir = '{install}'
$StageDir = '{stage}'
$UpdateDir = '{upd}'
$OldVer = '{old_ver}'

if ($ParentPid -gt 0) {{
  for ($i = 0; $i -lt 24; $i++) {{
    if (-not (Get-Process -Id $ParentPid -ErrorAction SilentlyContinue)) {{ break }}
    Start-Sleep -Milliseconds 250
  }}
}}
$exePath = Join-Path $InstallDir 'PopTrans.exe'
$source = Join-Path $StageDir 'PopTrans.exe'
$pending = Join-Path $InstallDir ('PopTrans.' + [guid]::NewGuid() + '.tmp')
$backup = $pending + '.bak'
$replaced = $false
try {{
  Copy-Item -LiteralPath $source -Destination $pending -ErrorAction Stop
  if ((Get-FileHash -LiteralPath $pending).Hash -ne '{expected}') {{ throw 'Update verification failed' }}
  for ($attempt = 1; $attempt -le 8; $attempt++) {{
    try {{
      [IO.File]::Replace($pending, $exePath, $backup)
      $replaced = $true
      break
    }} catch {{
      if ($attempt -eq 8) {{ throw }}
      Start-Sleep -Milliseconds 500
    }}
  }}
  $process = Start-Process -FilePath $exePath -ArgumentList "--updated-from=$OldVer" -WorkingDirectory $InstallDir -PassThru
  if ($process.WaitForExit(3000)) {{ throw 'Updated application exited on startup' }}
}} catch {{
  $failure = $_.Exception.Message
  if ($replaced) {{ [IO.File]::Replace($backup, $exePath, $pending) }}
  $log = Join-Path $UpdateDir 'update-error.log'
  Set-Content -LiteralPath $log -Value $failure -Encoding UTF8
  Add-Type -AssemblyName System.Windows.Forms
  [void][System.Windows.Forms.MessageBox]::Show("更新失败，已保留原版本。`n$failure`n$log", 'PopTrans')
  if (-not (Get-Process -Id $ParentPid -ErrorAction SilentlyContinue)) {{
    Start-Process -FilePath $exePath -WorkingDirectory $InstallDir
  }}
  exit 1
}} finally {{
  Remove-Item -LiteralPath $pending -Force -ErrorAction SilentlyContinue
}}
Remove-Item -LiteralPath $backup -Force -ErrorAction SilentlyContinue
Remove-Item -LiteralPath $UpdateDir -Recurse -Force -ErrorAction SilentlyContinue
"#,
            expected = hex::encode(Sha256::digest(fs::read(extracted_root.join("PopTrans.exe")).map_err(|e| e.to_string())?)),
            pid = std::process::id(),
            install = esc(install_dir),
            stage = esc(&extracted_root),
            upd = esc(&update_dir),
            old_ver = normalize_version(current_version)
        );
        fs::write(&script_path, format!("\u{feff}{}", ps_apply))
            .map_err(|e| format!("写入更新脚本失败: {}", e))?;

        std::process::Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
                &script_path.to_string_lossy(),
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("启动更新脚本失败: {}", e))?;
        Ok(())
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = (install_dir, current_version);
        Err("当前平台请手动下载最新版本替换".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_compare_works() {
        assert_eq!(compare_semver("v3.1.1", "3.1.0"), 1);
        assert_eq!(compare_semver("3.1.0", "v3.1.0"), 0);
        assert_eq!(compare_semver("3.0.9", "3.1.0"), -1);
    }
}
