using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.IO.Compression;
using System.Net;
using System.Security.Cryptography;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;

namespace PopTransLite
{
    static class AutoUpdater
    {
        public const string REPO_OWNER = "l-Yohan";
        public const string REPO_NAME = "PopTrans";
        public const string REPO_API_URL = "https://api.github.com/repos/" + REPO_OWNER + "/" + REPO_NAME + "/releases/latest";
        public const string REPO_LATEST_URL = "https://github.com/" + REPO_OWNER + "/" + REPO_NAME + "/releases/latest";
        public const string REPO_RELEASES_URL = "https://github.com/" + REPO_OWNER + "/" + REPO_NAME + "/releases";

        static readonly object _lock = new object();
        static bool _isUpdating = false;

        static AutoUpdater()
        {
            try
            {
                ServicePointManager.SecurityProtocol = (SecurityProtocolType)3072 | (SecurityProtocolType)12288 | SecurityProtocolType.Tls12;
            }
            catch { }
        }

        public static string NormalizeVersion(string v)
        {
            if (string.IsNullOrWhiteSpace(v)) return "0.0.0";
            string s = v.Trim();
            s = Regex.Replace(s, @"^v", "", RegexOptions.IgnoreCase);
            s = Regex.Replace(s, @"\s*\(.*?\)\s*$", "");
            var m = Regex.Match(s, @"(\d+)\.(\d+)\.(\d+)");
            if (m.Success)
            {
                return int.Parse(m.Groups[1].Value) + "." + int.Parse(m.Groups[2].Value) + "." + int.Parse(m.Groups[3].Value);
            }
            return s.Trim();
        }

        public static int CompareSemVer(string a, string b)
        {
            string[] pa = NormalizeVersion(a).Split('.');
            string[] pb = NormalizeVersion(b).Split('.');
            for (int i = 0; i < 3; i++)
            {
                int na = 0, nb = 0;
                if (i < pa.Length) int.TryParse(pa[i], out na);
                if (i < pb.Length) int.TryParse(pb[i], out nb);
                if (na > nb) return 1;
                if (na < nb) return -1;
            }
            return 0;
        }

        static HttpWebRequest CreateRequest(string url, string currentVersion, string proxyUrl, int timeoutMs, bool allowRedirect, string accept)
        {
            var req = (HttpWebRequest)WebRequest.Create(url);
            req.Method = "GET";
            req.Timeout = timeoutMs;
            req.ReadWriteTimeout = timeoutMs;
            req.AllowAutoRedirect = allowRedirect;
            req.MaximumAutomaticRedirections = 8;
            req.AutomaticDecompression = DecompressionMethods.GZip | DecompressionMethods.Deflate;
            req.UserAgent = "PopTrans/" + NormalizeVersion(currentVersion);
            if (!string.IsNullOrEmpty(accept)) req.Accept = accept;
            if (!string.IsNullOrWhiteSpace(proxyUrl))
            {
                try { req.Proxy = new WebProxy(proxyUrl.Trim()); } catch { }
            }
            return req;
        }

        public static Dictionary<string, object> CheckForUpdates(string currentVersion, string proxyUrl)
        {
            string cleanCurrent = NormalizeVersion(currentVersion);
            string checkedAt = DateTime.UtcNow.ToString("o");
            const string assetSuffix = "-win-x64-lite.zip";

            try
            {
                HttpWebRequest req = CreateRequest(REPO_API_URL, cleanCurrent, proxyUrl, 15000, true, "application/vnd.github+json");
                HttpWebResponse resp = null;
                int status = 0;
                string body = "";
                try
                {
                    resp = (HttpWebResponse)req.GetResponse();
                    status = (int)resp.StatusCode;
                }
                catch (WebException ex)
                {
                    resp = ex.Response as HttpWebResponse;
                    if (resp == null) throw new Exception("网络请求失败: " + ex.Message);
                    status = (int)resp.StatusCode;
                }

                using (resp)
                using (var sr = new StreamReader(resp.GetResponseStream(), Encoding.UTF8))
                {
                    body = sr.ReadToEnd();
                }

                if (status == 200)
                {
                    var data = JsonUtil.DeserializeDict(body);
                    string tag = JsonUtil.GetStr(data, "tag_name", "").Trim();
                    string latestVersion = NormalizeVersion(tag);
                    if (string.IsNullOrEmpty(latestVersion)) throw new Exception("无法解析最新版本号");

                    string downloadUrl = "";
                    string assetName = "";
                    long size = 0;
                    string sha256 = "";

                    if (data.ContainsKey("assets") && data["assets"] is System.Collections.IEnumerable)
                    {
                        foreach (object obj in (System.Collections.IEnumerable)data["assets"])
                        {
                            var a = obj as Dictionary<string, object>;
                            if (a == null) continue;
                            string name = JsonUtil.GetStr(a, "name", "");
                            if (name.EndsWith(assetSuffix, StringComparison.OrdinalIgnoreCase))
                            {
                                assetName = name;
                                downloadUrl = JsonUtil.GetStr(a, "browser_download_url", "");
                                try { if (a.ContainsKey("size") && a["size"] != null) size = Convert.ToInt64(a["size"]); } catch { }
                                string digest = JsonUtil.GetStr(a, "digest", "");
                                if (digest.StartsWith("sha256:", StringComparison.OrdinalIgnoreCase))
                                {
                                    sha256 = digest.Substring(7).Trim().ToLowerInvariant();
                                }
                                break;
                            }
                        }
                    }

                    return new Dictionary<string, object>
                    {
                        { "ok", true },
                        { "hasUpdate", CompareSemVer(latestVersion, cleanCurrent) > 0 },
                        { "currentVersion", cleanCurrent },
                        { "latestVersion", latestVersion },
                        { "tag", string.IsNullOrEmpty(tag) ? ("v" + latestVersion) : tag },
                        { "notes", JsonUtil.GetStr(data, "body", "").Trim() },
                        { "releaseUrl", JsonUtil.GetStr(data, "html_url", REPO_RELEASES_URL + "/tag/" + tag) },
                        { "downloadUrl", downloadUrl },
                        { "assetName", assetName },
                        { "size", size },
                        { "sha256", sha256 },
                        { "canSelfUpdate", true },
                        { "checkedAt", checkedAt },
                        { "error", "" }
                    };
                }

                if (status == 403 || status == 429)
                {
                    HttpWebRequest fbReq = CreateRequest(REPO_LATEST_URL, cleanCurrent, proxyUrl, 15000, false, "");
                    HttpWebResponse fbResp = null;
                    try { fbResp = (HttpWebResponse)fbReq.GetResponse(); }
                    catch (WebException ex) { fbResp = ex.Response as HttpWebResponse; }
                    if (fbResp == null) throw new Exception("GitHub 接口限流 (HTTP " + status + ")");
                    string loc = "";
                    using (fbResp) { loc = fbResp.Headers["Location"] ?? ""; }
                    var m = Regex.Match(loc, @"/releases/tag/([^/?#]+)", RegexOptions.IgnoreCase);
                    if (!m.Success) throw new Exception("GitHub 接口限流 (HTTP " + status + ")");
                    string tag = Uri.UnescapeDataString(m.Groups[1].Value).Trim();
                    string latestVersion = NormalizeVersion(tag);
                    string assetName = "PopTrans-" + tag + "-win-x64-lite.zip";
                    return new Dictionary<string, object>
                    {
                        { "ok", true },
                        { "hasUpdate", CompareSemVer(latestVersion, cleanCurrent) > 0 },
                        { "currentVersion", cleanCurrent },
                        { "latestVersion", latestVersion },
                        { "tag", tag },
                        { "notes", "" },
                        { "releaseUrl", "https://github.com/" + REPO_OWNER + "/" + REPO_NAME + "/releases/tag/" + tag },
                        { "downloadUrl", "https://github.com/" + REPO_OWNER + "/" + REPO_NAME + "/releases/download/" + tag + "/" + assetName },
                        { "assetName", assetName },
                        { "size", 0 },
                        { "sha256", "" },
                        { "canSelfUpdate", true },
                        { "checkedAt", checkedAt },
                        { "error", "" }
                    };
                }

                throw new Exception("检查更新失败 (HTTP " + status + ")");
            }
            catch (Exception ex)
            {
                return new Dictionary<string, object>
                {
                    { "ok", false },
                    { "hasUpdate", false },
                    { "currentVersion", cleanCurrent },
                    { "latestVersion", "" },
                    { "tag", "" },
                    { "notes", "" },
                    { "releaseUrl", REPO_RELEASES_URL },
                    { "downloadUrl", "" },
                    { "assetName", "" },
                    { "size", 0 },
                    { "sha256", "" },
                    { "canSelfUpdate", true },
                    { "checkedAt", checkedAt },
                    { "error", ex.Message }
                };
            }
        }

        static string FindExtractedAppRoot(string stageDir)
        {
            if (File.Exists(Path.Combine(stageDir, "PopTrans.exe"))) return stageDir;
            foreach (string dir in Directory.GetDirectories(stageDir))
            {
                if (File.Exists(Path.Combine(dir, "PopTrans.exe"))) return dir;
            }
            return "";
        }

        static string EscapePsSingleQuote(string s)
        {
            return (s ?? "").Replace("'", "''");
        }

        static string BuildApplyScript(int parentPid, string installDir, string stageRoot, string updateDir, string logPath, string oldVersion)
        {
            var sb = new StringBuilder();
            sb.AppendLine("$ErrorActionPreference = 'Stop'");
            sb.AppendLine("$ParentPid = " + parentPid);
            sb.AppendLine("$InstallDir = '" + EscapePsSingleQuote(installDir) + "'");
            sb.AppendLine("$StageDir = '" + EscapePsSingleQuote(stageRoot) + "'");
            sb.AppendLine("$UpdateDir = '" + EscapePsSingleQuote(updateDir) + "'");
            sb.AppendLine("$LogPath = '" + EscapePsSingleQuote(logPath) + "'");
            sb.AppendLine("$OldVer = '" + EscapePsSingleQuote(oldVersion) + "'");
            sb.AppendLine("function Write-Log([string]$msg) { try { Add-Content -LiteralPath $LogPath -Value (\"[\" + (Get-Date -Format 'yyyy-MM-dd HH:mm:ss') + \"] \" + $msg) -Encoding UTF8 } catch {} }");
            sb.AppendLine("try {");
            sb.AppendLine("  if ($ParentPid -gt 0) { for ($i = 0; $i -lt 24; $i++) { if (-not (Get-Process -Id $ParentPid -ErrorAction SilentlyContinue)) { break }; Start-Sleep -Milliseconds 250 } }");
            sb.AppendLine("  $normInstall = $InstallDir.TrimEnd('\\', '/') + '\\'");
            sb.AppendLine("  try { Get-CimInstance Win32_Process | Where-Object { $_.ExecutablePath -and $_.ExecutablePath.StartsWith($normInstall, [StringComparison]::OrdinalIgnoreCase) } | ForEach-Object { try { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue } catch {} } } catch {}");
            sb.AppendLine("  Start-Sleep -Milliseconds 400");
            sb.AppendLine("  $items = Get-ChildItem -LiteralPath $StageDir -Force | Where-Object { $_.Name -notin @('data', 'custom-plugins') }");
            sb.AppendLine("  $copied = $false; $lastErr = $null");
            sb.AppendLine("  for ($attempt = 1; $attempt -le 8; $attempt++) {");
            sb.AppendLine("    try {");
            sb.AppendLine("      foreach ($it in $items) {");
            sb.AppendLine("        $target = Join-Path $InstallDir $it.Name");
            sb.AppendLine("        if ($it.PSIsContainer) { if (-not (Test-Path -LiteralPath $target)) { New-Item -ItemType Directory -Path $target -Force | Out-Null }; Copy-Item -Path (Join-Path $it.FullName '*') -Destination $target -Recurse -Force }");
            sb.AppendLine("        else { Copy-Item -LiteralPath $it.FullName -Destination $target -Force }");
            sb.AppendLine("      }");
            sb.AppendLine("      $copied = $true; break");
            sb.AppendLine("    } catch { $lastErr = $_; Write-Log (\"Attempt \" + $attempt + \" failed: \" + $_.Exception.Message); Start-Sleep -Milliseconds 500 }");
            sb.AppendLine("  }");
            sb.AppendLine("  if (-not $copied -and $null -ne $lastErr) { throw $lastErr }");
            sb.AppendLine("  $exePath = Join-Path $InstallDir 'PopTrans.exe'");
            sb.AppendLine("  if (Test-Path -LiteralPath $exePath) { Start-Process -FilePath $exePath -ArgumentList (\"--updated-from=\" + $OldVer) -WorkingDirectory $InstallDir }");
            sb.AppendLine("  try { Start-Sleep -Milliseconds 300; Remove-Item -LiteralPath $UpdateDir -Recurse -Force -ErrorAction SilentlyContinue } catch {}");
            sb.AppendLine("} catch {");
            sb.AppendLine("  Write-Log (\"FATAL: \" + $_.Exception.Message)");
            sb.AppendLine("  try { $exePath = Join-Path $InstallDir 'PopTrans.exe'; if (Test-Path -LiteralPath $exePath) { Start-Process -FilePath $exePath -WorkingDirectory $InstallDir } } catch {}");
            sb.AppendLine("  exit 1");
            sb.AppendLine("}");
            return sb.ToString();
        }

        public static Dictionary<string, object> DownloadAndApplyUpdate(
            Dictionary<string, object> info,
            string currentVersion,
            string proxyUrl,
            Action<Dictionary<string, object>> emitProgress,
            Action quitApp)
        {
            lock (_lock)
            {
                if (_isUpdating) return new Dictionary<string, object> { { "ok", false }, { "error", "更新正在进行中，请稍候" } };
                _isUpdating = true;
            }

            try
            {
                if (info == null) throw new Exception("未获取到更新信息，请先检查更新");
                string downloadUrl = JsonUtil.GetStr(info, "downloadUrl", "");
                string assetName = JsonUtil.GetStr(info, "assetName", "PopTrans-update.zip");
                string expectedSha = JsonUtil.GetStr(info, "sha256", "").Trim().ToLowerInvariant();
                long expectedSize = 0;
                try { if (info.ContainsKey("size") && info["size"] != null) expectedSize = Convert.ToInt64(info["size"]); } catch { }
                if (string.IsNullOrEmpty(downloadUrl)) throw new Exception("未获取到有效的更新包下载地址");

                string installDir = ConfigStore.AppDir.TrimEnd('\\', '/');
                try
                {
                    string probe = Path.Combine(installDir, ".update_write_probe");
                    File.WriteAllText(probe, "1");
                    File.Delete(probe);
                }
                catch
                {
                    throw new Exception("当前程序目录无写入权限，请移动到非系统目录或点击「前往下载」手动更新");
                }

                string updateDir = Path.Combine(ConfigStore.DataDir, "tmp", "update");
                if (Directory.Exists(updateDir)) Directory.Delete(updateDir, true);
                Directory.CreateDirectory(updateDir);

                string zipPath = Path.Combine(updateDir, assetName);
                string stageDir = Path.Combine(updateDir, "stage");
                string scriptPath = Path.Combine(updateDir, "_apply_update.ps1");
                string logPath = Path.Combine(ConfigStore.DataDir, "tmp", "update.log");

                string cleanCurrent = NormalizeVersion(currentVersion);
                emitProgress(new Dictionary<string, object>
                {
                    { "stage", "downloading" },
                    { "percent", 0 },
                    { "downloadedBytes", 0 },
                    { "totalBytes", expectedSize }
                });

                long downloadedBytes = 0;
                string actualSha = "";

                HttpWebRequest req = CreateRequest(downloadUrl, cleanCurrent, proxyUrl, 120000, true, "application/octet-stream, */*");
                using (var resp = (HttpWebResponse)req.GetResponse())
                {
                    if ((int)resp.StatusCode != 200) throw new Exception("下载更新包失败 (HTTP " + (int)resp.StatusCode + ")");
                    long totalBytes = resp.ContentLength > 0 ? resp.ContentLength : expectedSize;
                    long lastEmitMs = 0;
                    byte[] buf = new byte[32768];

                    using (var netStream = resp.GetResponseStream())
                    using (var outStream = File.Create(zipPath))
                    using (var sha = SHA256.Create())
                    {
                        int read;
                        while ((read = netStream.Read(buf, 0, buf.Length)) > 0)
                        {
                            outStream.Write(buf, 0, read);
                            sha.TransformBlock(buf, 0, read, null, 0);
                            downloadedBytes += read;
                            long nowMs = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
                            if (nowMs - lastEmitMs >= 120 || (totalBytes > 0 && downloadedBytes >= totalBytes))
                            {
                                lastEmitMs = nowMs;
                                int pct = totalBytes > 0 ? Math.Min(99, (int)((downloadedBytes * 100L) / totalBytes)) : 0;
                                emitProgress(new Dictionary<string, object>
                                {
                                    { "stage", "downloading" },
                                    { "percent", pct },
                                    { "downloadedBytes", downloadedBytes },
                                    { "totalBytes", totalBytes }
                                });
                            }
                        }
                        sha.TransformFinalBlock(new byte[0], 0, 0);
                        actualSha = BitConverter.ToString(sha.Hash).Replace("-", "").ToLowerInvariant();
                    }
                }

                if (downloadedBytes < 50000) throw new Exception("下载的更新包体积异常，请重试");
                if (!string.IsNullOrEmpty(expectedSha) && actualSha != expectedSha)
                {
                    throw new Exception("更新包 SHA-256 校验失败，已取消更新以确保安全");
                }

                emitProgress(new Dictionary<string, object>
                {
                    { "stage", "extracting" },
                    { "percent", 100 },
                    { "message", "正在校验并解压更新包..." }
                });

                Directory.CreateDirectory(stageDir);
                ZipFile.ExtractToDirectory(zipPath, stageDir);

                string extractedRoot = FindExtractedAppRoot(stageDir);
                if (string.IsNullOrEmpty(extractedRoot)) throw new Exception("更新包结构异常，未找到 PopTrans.exe");

                emitProgress(new Dictionary<string, object>
                {
                    { "stage", "applying" },
                    { "percent", 100 },
                    { "message", "即将重启并完成更新..." }
                });

                int pid = Process.GetCurrentProcess().Id;
                string ps = BuildApplyScript(pid, installDir, extractedRoot, updateDir, logPath, cleanCurrent);
                File.WriteAllText(scriptPath, ps, new UTF8Encoding(true));

                var psi = new ProcessStartInfo
                {
                    FileName = "powershell.exe",
                    Arguments = "-NoProfile -NonInteractive -ExecutionPolicy Bypass -File \"" + scriptPath + "\"",
                    UseShellExecute = false,
                    CreateNoWindow = true,
                    WindowStyle = ProcessWindowStyle.Hidden
                };
                Process.Start(psi);

                Thread.Sleep(250);
                quitApp();
                return new Dictionary<string, object> { { "ok", true } };
            }
            catch (Exception ex)
            {
                lock (_lock) { _isUpdating = false; }
                emitProgress(new Dictionary<string, object>
                {
                    { "stage", "error" },
                    { "percent", 0 },
                    { "message", ex.Message }
                });
                return new Dictionary<string, object> { { "ok", false }, { "error", ex.Message } };
            }
        }
    }
}
