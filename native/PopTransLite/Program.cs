using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Imaging;
using System.IO;
using System.Text;
using System.Threading;
using System.Threading.Tasks;
using System.Windows.Forms;
using Microsoft.Web.WebView2.Core;
using Microsoft.Web.WebView2.WinForms;

namespace PopTransLite
{
    class MainForm : Form
    {
        public static readonly string APP_VERSION = LoadAppVersion();
        public const string RELEASES_URL = "https://github.com/l-Yohan/PopTrans/releases";

        static string LoadAppVersion()
        {
            try
            {
                string p = Path.Combine(ConfigStore.AppDir, "version.txt");
                if (File.Exists(p)) return File.ReadAllText(p).Trim();
            }
            catch { }
            return "2.1.0";
        }

        const int HOTKEY_SELECTION = 9001;
        const int HOTKEY_SNIP = 9002;
        const int HOTKEY_TOGGLE = 9003;

        private readonly uint _wakeMsg;
        private readonly bool _isAutoStart;
        private readonly string _updatedFrom;
        private WebView2 _webView;
        private NotifyIcon _tray;
        private bool _isPinned = false;
        private bool _isQuitting = false;
        private bool _webReady = false;
        private string _webInitError = "";
        private Action _pendingShow = null;
        private int _navStage = 0;
        private ulong _activeNavId = 0;
        private bool _gpuFallbackAttempted = false;
        private bool _isRecoveringWebView = false;
        private string _indexHtmlPath = "";
        private bool _isHotkeyBusy = false;
        private long _lastHotkeyAt = 0;
        private long _lastShownAt = 0;
        private int _activeTranslateReqId = 0;
        private Dictionary<string, object> _hotkeyStatus = new Dictionary<string, object>();
        private Dictionary<string, object> _latestUpdateInfo = null;
        private readonly System.Windows.Forms.Timer _updateTimer = new System.Windows.Forms.Timer();
        private readonly System.Windows.Forms.Timer _navFallbackTimer = new System.Windows.Forms.Timer();

        private readonly System.Windows.Forms.Timer _outsideTimer = new System.Windows.Forms.Timer();
        private bool _prevMouseDown = false;

        static readonly Dictionary<string, Size> SIZE_MAP = new Dictionary<string, Size>
        {
            { "compact", new Size(400, 560) },
            { "standard", new Size(454, 620) },
            { "wide", new Size(624, 648) }
        };

        protected override CreateParams CreateParams
        {
            get
            {
                CreateParams cp = base.CreateParams;
                // Win10 borderless window native drop shadow (Win11 uses DWM rounded shadow)
                if (Environment.OSVersion.Version.Build < 22000)
                {
                    cp.ClassStyle |= 0x00020000; // CS_DROPSHADOW
                }
                return cp;
            }
        }

        static Color ResolveThemeBackColor(string themeStyle)
        {
            switch ((themeStyle ?? "").Trim().ToLowerInvariant())
            {
                case "warm-paper": return ColorTranslator.FromHtml("#F6F3EC");
                case "macos-native": return ColorTranslator.FromHtml("#F2F2F7");
                case "linear-graphite": return ColorTranslator.FromHtml("#121316");
                case "sage-mist": return ColorTranslator.FromHtml("#EDF3EE");
                case "espresso-dark": return ColorTranslator.FromHtml("#1A1715");
                case "nord-slate": return ColorTranslator.FromHtml("#222834");
                case "swiss-editorial": return ColorTranslator.FromHtml("#F4F4F2");
                case "lavender-mist": return ColorTranslator.FromHtml("#F2F1F8");
                case "porcelain-blue": return ColorTranslator.FromHtml("#EEF3F7");
                case "oled-pitch": return ColorTranslator.FromHtml("#000000");
                case "tokyo-dusk": return ColorTranslator.FromHtml("#1A1B26");
                case "pure-white": return ColorTranslator.FromHtml("#FFFFFF");
                case "liquid-glass": return ColorTranslator.FromHtml("#F5F7FA");
                case "sakura": return ColorTranslator.FromHtml("#FFF2F4");
                case "glacier": return ColorTranslator.FromHtml("#ECFAF7");
                case "obsidian": return ColorTranslator.FromHtml("#101626");
                case "cyber": return ColorTranslator.FromHtml("#1C0E2E");
                case "aurora":
                default:
                    return ColorTranslator.FromHtml("#F0F5FF");
            }
        }

        public MainForm(uint wakeMsg, bool isAutoStart = false, string updatedFrom = "")
        {
            _wakeMsg = wakeMsg;
            _isAutoStart = isAutoStart;
            _updatedFrom = updatedFrom ?? "";
            var cfg = ConfigStore.LoadConfig();
            NativeServices.ReconcileAutoStart(cfg);
            var gen = JsonUtil.GetDict(cfg, "general");
            _isPinned = JsonUtil.GetBool(gen, "alwaysOnTop", false);
            Size dims = GetConfiguredSize(gen);

            Text = "PopTrans";
            FormBorderStyle = FormBorderStyle.None;
            StartPosition = FormStartPosition.Manual;
            Location = new Point(-32000, -32000);
            Size = dims;
            MinimumSize = new Size(376, 420);
            TopMost = true;
            ShowInTaskbar = false;
            BackColor = ResolveThemeBackColor(JsonUtil.GetStr(gen, "themeStyle", "aurora"));

            string iconPng = Path.Combine(ConfigStore.AppDir, "assets", "icon.png");
            if (File.Exists(iconPng))
            {
                try { using (var b = new Bitmap(iconPng)) Icon = Icon.FromHandle(b.GetHicon()); } catch { }
            }

            _webView = new WebView2 { Dock = DockStyle.Fill, DefaultBackgroundColor = BackColor };
            Controls.Add(_webView);

            _navFallbackTimer.Interval = 5000;
            _navFallbackTimer.Tick += (s, e) =>
            {
                _navFallbackTimer.Stop();
                if (!_webReady && !_isQuitting && _webView != null && _webView.CoreWebView2 != null)
                {
                    LogError("nav-timeout", "Navigation timeout at stage " + _navStage);
                    TryNextNavigationFallback(_webView.CoreWebView2);
                }
            };

            _outsideTimer.Interval = 45;
            _outsideTimer.Tick += OutsideTimer_Tick;

            _updateTimer.Interval = 6 * 60 * 60 * 1000;
            _updateTimer.Tick += (s, e) => RunUpdateCheckAsync(true);
            _updateTimer.Start();

            SizeChanged += (s, e) => { if (_webReady) NativeServices.ApplyRoundedWindow(this, 8); };
            Deactivate += (s, e) =>
            {
                if (!_webReady) return;
                if (DateTimeOffset.UtcNow.ToUnixTimeMilliseconds() - _lastShownAt < 180) return;
                if (!_isPinned && !_isQuitting && Visible) HidePopup();
            };
            FormClosing += (s, e) =>
            {
                if (!_isQuitting)
                {
                    e.Cancel = true;
                    HidePopup();
                }
            };

            CreateTray();
            Load += async (s, e) =>
            {
                NativeServices.WarmupOcrAsync();
                RegisterGlobalHotkeys();
                ThreadPool.QueueUserWorkItem(_ =>
                {
                    Thread.Sleep(6000);
                    if (!_isQuitting) RunUpdateCheckSync(true);
                });
                try
                {
                    await InitWebViewAsync(false);
                }
                catch (Exception ex)
                {
                    HandleWebViewInitFailure(ex);
                }
            };
        }

        Size GetConfiguredSize(Dictionary<string, object> gen)
        {
            string sz = JsonUtil.GetStr(gen, "windowSize", "compact");
            return SIZE_MAP.ContainsKey(sz) ? SIZE_MAP[sz] : SIZE_MAP["compact"];
        }

        void OutsideTimer_Tick(object sender, EventArgs e)
        {
            if (_isPinned || _isQuitting || !Visible) { _outsideTimer.Stop(); return; }
            bool nowDown = NativeServices.IsPressed(NativeServices.VK_LBUTTON) || NativeServices.IsPressed(NativeServices.VK_RBUTTON);
            if (nowDown && !_prevMouseDown)
            {
                NativeServices.POINT pt;
                NativeServices.RECT r;
                if (NativeServices.GetCursorPos(out pt) && NativeServices.GetWindowRect(Handle, out r))
                {
                    bool inside = pt.X >= r.Left && pt.X <= r.Right && pt.Y >= r.Top && pt.Y <= r.Bottom;
                    if (!inside)
                    {
                        _outsideTimer.Stop();
                        HidePopup();
                        return;
                    }
                }
            }
            _prevMouseDown = nowDown;
        }

        void CreateTray()
        {
            _tray = new NotifyIcon
            {
                Text = "PopTrans v" + APP_VERSION + " (Lite) — 极速划词翻译器",
                Visible = true
            };
            string trayPng = Path.Combine(ConfigStore.AppDir, "assets", "tray.png");
            if (!File.Exists(trayPng)) trayPng = Path.Combine(ConfigStore.AppDir, "assets", "icon.png");
            if (File.Exists(trayPng))
            {
                try { using (var b = new Bitmap(trayPng)) _tray.Icon = Icon.FromHandle(b.GetHicon()); } catch { }
            }
            if (_tray.Icon == null) _tray.Icon = SystemIcons.Application;

            _tray.MouseClick += (s, e) =>
            {
                if (e.Button != MouseButtons.Left) return;
                if (IsPopupShown()) HidePopup();
                else ShowPopup(false, true, true, null);
            };
            RebuildTrayMenu();
        }

        void RebuildTrayMenu()
        {
            var cfg = ConfigStore.LoadConfig();
            var sc = JsonUtil.GetDict(cfg, "shortcuts");
            string scFocus = JsonUtil.GetStr(sc, "focusInput", "Alt+A");
            string scSel = JsonUtil.GetStr(sc, "selectionTranslate", "Alt+1");
            string scOcr = JsonUtil.GetStr(sc, "ocrModal", "Alt+2");

            var menu = new ContextMenuStrip();
            menu.Items.Add("唤出 / 隐藏 PopTrans (" + scFocus + ")", null, (s, e) => { if (IsPopupShown()) HidePopup(); else ShowPopup(false, true, true, null); });
            menu.Items.Add("全局划词翻译 (" + scSel + ")", null, (s, e) => TriggerSelectionTranslate());
            menu.Items.Add("全局截图 OCR (" + scOcr + ")", null, (s, e) => TriggerSnipOcr());
            menu.Items.Add(new ToolStripSeparator());

            var pinItem = new ToolStripMenuItem("固定窗口（失焦不自动关闭）") { Checked = _isPinned };
            pinItem.Click += (s, e) =>
            {
                _isPinned = !_isPinned;
                ConfigStore.SaveConfig(new Dictionary<string, object> { { "general", new Dictionary<string, object> { { "alwaysOnTop", _isPinned } } } });
                SendQuickAction(new Dictionary<string, object> { { "type", "pin-sync" }, { "pinned", _isPinned } });
                if (_isPinned) _outsideTimer.Stop();
                else if (Visible) StartOutsideTimer();
                RebuildTrayMenu();
            };
            menu.Items.Add(pinItem);

            var autoItem = new ToolStripMenuItem("开机自动启动（静默驻留托盘）") { Checked = NativeServices.GetAutoStart() };
            autoItem.Click += (s, e) =>
            {
                bool target = !autoItem.Checked;
                if (NativeServices.SetAutoStart(target))
                {
                    bool enabled = NativeServices.GetAutoStart();
                    bool blocked = NativeServices.IsAutoStartDisabledBySystem();
                    ConfigStore.SaveConfig(new Dictionary<string, object> { { "general", new Dictionary<string, object> { { "autoStart", enabled } } } });
                    SendQuickAction(new Dictionary<string, object> { { "type", "autoStart-sync" }, { "enabled", enabled }, { "disabledBySystem", blocked } });
                }
                else
                {
                    SendQuickAction(new Dictionary<string, object> { { "type", "toast" }, { "message", "设置开机自启失败" } });
                }
                RebuildTrayMenu();
            };
            menu.Items.Add(autoItem);

            menu.Items.Add(new ToolStripSeparator());
            bool hasUpd = _latestUpdateInfo != null && JsonUtil.GetBool(_latestUpdateInfo, "hasUpdate", false);
            if (hasUpd)
            {
                string lv = JsonUtil.GetStr(_latestUpdateInfo, "latestVersion", "");
                menu.Items.Add("发现新版本 v" + lv + " · 点击立即更新", null, (s, e) =>
                {
                    ShowPopup(false, false, false, null);
                    SendQuickAction(new Dictionary<string, object> { { "type", "open-update" } });
                });
            }
            else
            {
                menu.Items.Add("版本 v" + APP_VERSION + " (Lite) · 检查更新", null, (s, e) =>
                {
                    ShowPopup(false, false, false, null);
                    Task.Run(() =>
                    {
                        var res = RunUpdateCheckSync(false);
                        if (JsonUtil.GetBool(res, "ok") && JsonUtil.GetBool(res, "hasUpdate"))
                            SendQuickAction(new Dictionary<string, object> { { "type", "open-update" } });
                        else if (JsonUtil.GetBool(res, "ok"))
                            SendQuickAction(new Dictionary<string, object> { { "type", "toast" }, { "message", "当前已是最新版本 v" + APP_VERSION } });
                        else
                            SendQuickAction(new Dictionary<string, object> { { "type", "toast" }, { "message", "检查更新失败：" + JsonUtil.GetStr(res, "error", "请检查网络") } });
                    });
                });
            }
            menu.Items.Add("退出 PopTrans", null, (s, e) => QuitApp());

            if (_tray.ContextMenuStrip != null) _tray.ContextMenuStrip.Dispose();
            _tray.ContextMenuStrip = menu;
        }

        void QuitApp()
        {
            _isQuitting = true;
            _outsideTimer.Stop();
            _navFallbackTimer.Stop();
            _updateTimer.Stop();
            UnregisterAllHotkeys();
            if (_tray != null) { _tray.Visible = false; _tray.Dispose(); }
            Application.Exit();
        }

        static void LogError(string stage, string message)
        {
            try
            {
                Directory.CreateDirectory(ConfigStore.DataDir);
                string logPath = Path.Combine(ConfigStore.DataDir, "lite-error.log");
                string line = "[" + DateTime.Now.ToString("yyyy-MM-dd HH:mm:ss.fff") + "] [" + stage + "] " + message + Environment.NewLine;
                File.AppendAllText(logPath, line, new UTF8Encoding(false));
            }
            catch { }
        }

        static void LogError(string stage, Exception ex)
        {
            LogError(stage, ex == null ? "unknown error" : ex.ToString());
        }

        void HandleWebViewInitFailure(Exception ex)
        {
            LogError("webview-init", ex);
            string logPath = Path.Combine(ConfigStore.DataDir, "lite-error.log");
            string detail = ex != null ? ex.Message : "未知错误";
            _webInitError = "PopTrans Lite 界面初始化失败。\n\n"
                + "错误详情：" + detail + "\n"
                + "日志位置：" + logPath + "\n\n"
                + "建议操作：\n"
                + "1. 确认已完整解压压缩包（保留 public 与 WebView2 DLL）；\n"
                + "2. 修复或重装 Microsoft Edge WebView2 运行时；\n"
                + "3. 或改用同版本 Full 独立全量版。";
            try
            {
                if (IsHandleCreated && !IsDisposed)
                {
                    MessageBox.Show(_webInitError, "PopTrans Lite — 界面初始化失败", MessageBoxButtons.OK, MessageBoxIcon.Warning);
                }
            }
            catch { }
        }

        void SendUpdateEvent(Dictionary<string, object> payload)
        {
            PostWebMessage(new Dictionary<string, object> { { "kind", "update-event" }, { "payload", payload } });
        }

        Dictionary<string, object> RunUpdateCheckSync(bool silent)
        {
            var cfg = ConfigStore.LoadConfig();
            var gen = JsonUtil.GetDict(cfg, "general");
            if (silent && gen.ContainsKey("autoCheckUpdate") && !JsonUtil.GetBool(gen, "autoCheckUpdate", true))
            {
                return null;
            }
            string proxyUrl = JsonUtil.GetStr(gen, "proxyUrl", "");
            var res = AutoUpdater.CheckForUpdates(APP_VERSION, proxyUrl);
            if (JsonUtil.GetBool(res, "ok"))
            {
                _latestUpdateInfo = res;
                try { if (IsHandleCreated && !IsDisposed) BeginInvoke((Action)RebuildTrayMenu); } catch { }
                if (JsonUtil.GetBool(res, "hasUpdate"))
                {
                    SendUpdateEvent(new Dictionary<string, object> { { "type", "available" }, { "info", res } });
                }
            }
            else if (!silent)
            {
                SendUpdateEvent(new Dictionary<string, object> { { "type", "error" }, { "error", JsonUtil.GetStr(res, "error", "检查更新失败") } });
            }
            return res;
        }

        void RunUpdateCheckAsync(bool silent)
        {
            Task.Run(() => RunUpdateCheckSync(silent));
        }

        void OpenExternal(string url)
        {
            if (string.IsNullOrWhiteSpace(url)) return;
            if (url.StartsWith("http://", StringComparison.OrdinalIgnoreCase) || url.StartsWith("https://", StringComparison.OrdinalIgnoreCase))
            {
                try { Process.Start(new ProcessStartInfo(url) { UseShellExecute = true }); } catch { }
            }
        }

        void UnregisterAllHotkeys()
        {
            if (!IsHandleCreated) return;
            NativeServices.UnregisterHotKey(Handle, HOTKEY_SELECTION);
            NativeServices.UnregisterHotKey(Handle, HOTKEY_SNIP);
            NativeServices.UnregisterHotKey(Handle, HOTKEY_TOGGLE);
        }

        void RegisterGlobalHotkeys()
        {
            UnregisterAllHotkeys();
            var cfg = ConfigStore.LoadConfig();
            var sc = JsonUtil.GetDict(cfg, "shortcuts");
            _hotkeyStatus = new Dictionary<string, object>();

            var items = new[] {
                Tuple.Create(HOTKEY_SELECTION, "selectionTranslate", JsonUtil.GetStr(sc, "selectionTranslate", "Alt+1")),
                Tuple.Create(HOTKEY_SNIP, "ocrModal", JsonUtil.GetStr(sc, "ocrModal", "Alt+2")),
                Tuple.Create(HOTKEY_TOGGLE, "focusInput", JsonUtil.GetStr(sc, "focusInput", "Alt+A"))
            };
            foreach (var it in items)
            {
                uint mod, vk;
                bool ok = NativeServices.ParseHotkey(it.Item3, out mod, out vk) && NativeServices.RegisterHotKey(Handle, it.Item1, mod, vk);
                _hotkeyStatus[it.Item2] = ok;
            }
        }

        protected override void WndProc(ref Message m)
        {
            if (m.Msg == NativeServices.WM_HOTKEY)
            {
                int id = m.WParam.ToInt32();
                if (id == HOTKEY_SELECTION) TriggerSelectionTranslate();
                else if (id == HOTKEY_SNIP) TriggerSnipOcr();
                else if (id == HOTKEY_TOGGLE)
                {
                    if (IsPopupShown() && ContainsFocus) HidePopup();
                    else ShowPopup(true, true, true, null);
                }
                return;
            }
            if (m.Msg == _wakeMsg)
            {
                ShowPopup(false, true, true, null);
                return;
            }
            base.WndProc(ref m);
        }

        void StartOutsideTimer()
        {
            _prevMouseDown = NativeServices.IsPressed(NativeServices.VK_LBUTTON) || NativeServices.IsPressed(NativeServices.VK_RBUTTON);
            _outsideTimer.Start();
        }

        bool IsPopupShown()
        {
            return Visible && _webReady && Location.X > -10000 && Location.Y > -10000;
        }

        void ShowPopup(bool nearCursor, bool focusInput, bool clearFirst, string translateText)
        {
            if (InvokeRequired) { BeginInvoke((Action)(() => ShowPopup(nearCursor, focusInput, clearFirst, translateText))); return; }
            if (!_webReady)
            {
                if (!string.IsNullOrEmpty(_webInitError))
                {
                    MessageBox.Show(_webInitError, "PopTrans Lite — 界面初始化失败", MessageBoxButtons.OK, MessageBoxIcon.Warning);
                    return;
                }
                _pendingShow = () => ShowPopup(nearCursor, focusInput, clearFirst, translateText);
                return;
            }
            _lastShownAt = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
            bool isOnScreen = IsPopupShown();

            if (nearCursor)
            {
                Point cur = Cursor.Position;
                Rectangle wa = Screen.FromPoint(cur).WorkingArea;
                int x = cur.X + 14;
                int y = cur.Y + 18;
                if (x + Width > wa.Right) x = Math.Max(wa.Left + 8, cur.X - Width - 14);
                if (y + Height > wa.Bottom) y = Math.Max(wa.Top + 8, wa.Bottom - Height - 10);
                Location = new Point(x, y);
            }
            else if (!isOnScreen)
            {
                Rectangle wa = Screen.FromPoint(Cursor.Position).WorkingArea;
                Location = new Point(wa.Left + (wa.Width - Width) / 2, wa.Top + (wa.Height - Height) / 2);
            }

            if (!Visible)
            {
                Show();
            }
            NativeServices.ApplyRoundedWindow(this, 8);
            if (_webView != null && !_webView.IsDisposed)
            {
                _webView.PerformLayout();
                _webView.Invalidate();
            }

            if (translateText != null)
                SendQuickAction(new Dictionary<string, object> { { "type", "translate-text" }, { "text", translateText } });
            else if (clearFirst)
                SendQuickAction(new Dictionary<string, object> { { "type", "clear-reset" } });

            if (focusInput)
                SendQuickAction(new Dictionary<string, object> { { "type", "focus-input" } });

            Activate();

            if (!_isPinned) StartOutsideTimer();
        }

        void HidePopup()
        {
            if (InvokeRequired) { BeginInvoke((Action)HidePopup); return; }
            _outsideTimer.Stop();
            if (Visible)
            {
                Hide();
                SendQuickAction(new Dictionary<string, object> { { "type", "clear-reset" } });
            }
        }

        void TriggerSelectionTranslate()
        {
            long now = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
            if (_isHotkeyBusy || now - _lastHotkeyAt < 450) return;
            _isHotkeyBusy = true;
            _lastHotkeyAt = now;

            Task.Run(() =>
            {
                try
                {
                    string text = (NativeServices.GrabSelectionText() ?? "").Trim();
                    if (text.Length > 5000) text = text.Substring(0, 5000);
                    if (!string.IsNullOrEmpty(text))
                        ShowPopup(true, false, false, text);
                    else
                        ShowPopup(true, true, true, null);
                }
                catch
                {
                    ShowPopup(true, true, true, null);
                }
                finally
                {
                    _lastHotkeyAt = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
                    _isHotkeyBusy = false;
                }
            });
        }

        void TriggerSnipOcr()
        {
            if (_isHotkeyBusy) return;
            _isHotkeyBusy = true;
            try
            {
                bool wasVis = Visible;
                if (wasVis) { _outsideTimer.Stop(); Hide(); Thread.Sleep(25); }

                Rectangle bounds = SystemInformation.VirtualScreen;
                Bitmap screenBmp = new Bitmap(bounds.Width, bounds.Height, PixelFormat.Format32bppArgb);
                using (Graphics g = Graphics.FromImage(screenBmp))
                {
                    g.CopyFromScreen(bounds.Left, bounds.Top, 0, 0, bounds.Size, CopyPixelOperation.SourceCopy);
                }

                Bitmap cropped = null;
                using (screenBmp)
                using (var snip = new SnipForm(screenBmp, bounds))
                {
                    if (snip.ShowDialog() == DialogResult.OK) cropped = snip.CroppedResult;
                }

                if (cropped == null) return;

                var cfg = ConfigStore.LoadConfig();
                string mode = JsonUtil.GetStr(JsonUtil.GetDict(cfg, "general"), "ocrMode", "local");
                if (mode == "ai")
                {
                    string dataUrl;
                    using (cropped) dataUrl = NativeServices.BitmapToDataUrl(cropped);
                    ShowPopup(true, false, false, null);
                    SendQuickAction(new Dictionary<string, object> { { "type", "ocr-image" }, { "dataUrl", dataUrl } });
                    return;
                }

                Task.Run(() =>
                {
                    using (cropped)
                    {
                        var res = NativeServices.RecognizeBitmap(cropped);
                        string txt = JsonUtil.GetStr(res, "text").Trim();
                        if (JsonUtil.GetBool(res, "ok") && !string.IsNullOrEmpty(txt))
                        {
                            ShowPopup(true, false, false, txt);
                        }
                        else
                        {
                            ShowPopup(true, true, true, null);
                            SendQuickAction(new Dictionary<string, object> { { "type", "toast" }, { "message", JsonUtil.GetStr(res, "error", "未检测到文字") } });
                        }
                    }
                });
            }
            catch (Exception ex)
            {
                ShowPopup(false, true, true, null);
                SendQuickAction(new Dictionary<string, object> { { "type", "toast" }, { "message", "截图失败: " + ex.Message } });
            }
            finally
            {
                _isHotkeyBusy = false;
            }
        }

        void RecreateWebViewControl()
        {
            if (_webView != null)
            {
                try { Controls.Remove(_webView); } catch { }
                try { _webView.Dispose(); } catch { }
                _webView = null;
            }
            _webView = new WebView2 { Dock = DockStyle.Fill, DefaultBackgroundColor = BackColor };
            Controls.Add(_webView);
            if (!_webView.IsHandleCreated) { _webView.CreateControl(); var _ = _webView.Handle; }
        }

        void TryNextNavigationFallback(CoreWebView2 core)
        {
            if (_isQuitting || core == null) return;
            try
            {
                if (_navStage == 0)
                {
                    _navStage = 1;
                    _activeNavId = 0;
                    _navFallbackTimer.Interval = 5000;
                    _navFallbackTimer.Start();
                    core.Navigate(new Uri(_indexHtmlPath).AbsoluteUri);
                }
                else if (_navStage == 1)
                {
                    _navStage = 2;
                    _activeNavId = 0;
                    _navFallbackTimer.Stop();
                    string html = File.ReadAllText(_indexHtmlPath, Encoding.UTF8);
                    core.NavigateToString(html);
                }
                else
                {
                    _navFallbackTimer.Stop();
                    string logPath = Path.Combine(ConfigStore.DataDir, "lite-error.log");
                    _webInitError = "PopTrans Lite 页面加载失败，所有回退方式均未成功。\n\n日志位置：" + logPath;
                    LogError("nav-exhausted", "All navigation fallbacks failed.");
                    if (IsHandleCreated && !IsDisposed)
                    {
                        MessageBox.Show(_webInitError, "PopTrans Lite — 页面加载失败", MessageBoxButtons.OK, MessageBoxIcon.Warning);
                    }
                }
            }
            catch (Exception ex)
            {
                LogError("nav-fallback-stage-" + _navStage, ex);
                if (_navStage < 2)
                {
                    TryNextNavigationFallback(core);
                }
                else
                {
                    HandleWebViewInitFailure(ex);
                }
            }
        }

        async Task InitWebViewAsync(bool disableGpu = false)
        {
            string publicDir = Path.Combine(ConfigStore.AppDir, "public");
            _indexHtmlPath = Path.Combine(publicDir, "index.html");
            if (!File.Exists(_indexHtmlPath))
            {
                string msg = "未找到界面文件：public\\index.html\n\n请先完整解压整个 PopTrans Lite 压缩包后再双击 PopTrans.exe 运行，不要在压缩包预览窗口内直接打开或单独移动 PopTrans.exe。";
                LogError("missing-public", "Missing file: " + _indexHtmlPath);
                _webInitError = msg;
                MessageBox.Show(msg, "PopTrans Lite — 缺少界面文件", MessageBoxButtons.OK, MessageBoxIcon.Error);
                QuitApp();
                return;
            }

            string browserArgs = "--proxy-bypass-list=app.poptrans.local;*.poptrans.local;<-loopback> --disable-renderer-backgrounding --disable-background-timer-throttling --disable-backgrounding-occluded-windows";
            if (disableGpu) browserArgs += " --disable-gpu";
            var envOptions = new CoreWebView2EnvironmentOptions(browserArgs, null, null, false, null);

            string udFolder = disableGpu ? "userdata-sw" : "userdata";
            string userDataDir = Path.Combine(ConfigStore.DataDir, udFolder);
            Directory.CreateDirectory(userDataDir);
            if (!_webView.IsHandleCreated) { _webView.CreateControl(); var _ = _webView.Handle; }

            Exception firstEx = null;
            try
            {
                var env = await CoreWebView2Environment.CreateAsync(null, userDataDir, envOptions);
                await _webView.EnsureCoreWebView2Async(env);
            }
            catch (Exception ex)
            {
                firstEx = ex;
            }
            if (firstEx != null)
            {
                LogError("webview-env-portable", firstEx);
                string fallbackDataDir = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "PopTrans", udFolder);
                Directory.CreateDirectory(fallbackDataDir);
                RecreateWebViewControl();
                var fallbackEnv = await CoreWebView2Environment.CreateAsync(null, fallbackDataDir, envOptions);
                await _webView.EnsureCoreWebView2Async(fallbackEnv);
            }

            var core = _webView.CoreWebView2;
            core.Settings.AreDefaultContextMenusEnabled = false;
            core.Settings.AreDevToolsEnabled = false;
            core.Settings.IsStatusBarEnabled = false;
            core.Settings.IsZoomControlEnabled = false;

            core.SetVirtualHostNameToFolderMapping("app.poptrans.local", publicDir, CoreWebView2HostResourceAccessKind.Allow);

            string bridgeScript = @"
(function(){
  const pending = new Map();
  let callSeq = 1;
  const transListeners = [];
  const actionListeners = [];
  const updateListeners = [];

  window.chrome.webview.addEventListener('message', (ev) => {
    const msg = typeof ev.data === 'string' ? JSON.parse(ev.data) : ev.data;
    if (!msg) return;
    if (msg.kind === 'rpc-res') {
      const p = pending.get(msg.id);
      if (p) {
        pending.delete(msg.id);
        if (msg.ok) p.resolve(msg.result);
        else p.reject(new Error(msg.error || 'IPC Error'));
      }
    } else if (msg.kind === 'translate-event') {
      for (const fn of transListeners) fn(msg.payload);
    } else if (msg.kind === 'quick-action') {
      for (const fn of actionListeners) fn(msg.payload);
    } else if (msg.kind === 'update-event') {
      for (const fn of updateListeners) fn(msg.payload);
    }
  });

  function invoke(method, payload) {
    return new Promise((resolve, reject) => {
      const id = callSeq++;
      pending.set(id, { resolve, reject });
      window.chrome.webview.postMessage({ kind: 'rpc', id, method, payload: payload || {} });
    });
  }

  try {
    const origClip = navigator.clipboard;
    const fallbackWrite = (t) => invoke('copyText', { text: String(t == null ? '' : t) });
    if (!origClip || !origClip.writeText) {
      Object.defineProperty(navigator, 'clipboard', {
        configurable: true,
        value: { writeText: fallbackWrite }
      });
    } else {
      const origWrite = origClip.writeText.bind(origClip);
      origClip.writeText = (t) => origWrite(t).catch(() => fallbackWrite(t));
    }
  } catch (e) {}

  window.poptrans = {
    isDesktop: true,
    isWebView2: true,
    bootstrap: () => invoke('bootstrap'),
    saveConfig: (patch) => invoke('saveConfig', patch),
    testPlugin: (payload) => invoke('testPlugin', payload),
    clearHistory: () => invoke('clearHistory'),
    runOcr: (payload) => invoke('runOcr', payload),
    startSnip: () => invoke('startSnip'),
    startTranslate: (payload) => invoke('startTranslate', payload),
    cancelTranslate: (reqId) => window.chrome.webview.postMessage({ kind: 'cancelTranslate', reqId }),
    onTranslateEvent: (cb) => { transListeners.push(cb); },
    onQuickAction: (cb) => { actionListeners.push(cb); },
    windowControl: (action, payload) => invoke('windowControl', { action, payload }),
    setAutoStart: (enabled) => invoke('setAutoStart', { enabled }),
    checkUpdate: () => invoke('checkUpdate'),
    startUpdate: () => invoke('startUpdate'),
    onUpdateEvent: (cb) => { updateListeners.push(cb); },
    openExternal: (url) => invoke('openExternal', { url }),
    copyText: (text) => invoke('copyText', { text })
  };

  document.addEventListener('mousedown', (e) => {
    if (e.button !== 0) return;
    const bar = e.target && e.target.closest && e.target.closest('.win-titlebar');
    if (!bar) return;
    if (e.target.closest('button, input, textarea, .titlebar-actions')) return;
    window.chrome.webview.postMessage({ kind: 'drag' });
  });
})();";
            await core.AddScriptToExecuteOnDocumentCreatedAsync(bridgeScript);
            core.WebMessageReceived += Core_WebMessageReceived;
            core.ProcessFailed += (s, e) =>
            {
                LogError("process-failed", "Kind=" + e.ProcessFailedKind + " Reason=" + e.Reason + " ExitCode=" + e.ExitCode);
                if (_isQuitting) return;
                if (e.ProcessFailedKind == CoreWebView2ProcessFailedKind.GpuProcessExited || e.ProcessFailedKind == CoreWebView2ProcessFailedKind.BrowserProcessExited)
                {
                    if (!_gpuFallbackAttempted && !_isRecoveringWebView)
                    {
                        _gpuFallbackAttempted = true;
                        _isRecoveringWebView = true;
                        _webReady = false;
                        _navStage = 0;
                        _activeNavId = 0;
                        _navFallbackTimer.Stop();
                        try
                        {
                            BeginInvoke((Action)(async () =>
                            {
                                try
                                {
                                    RecreateWebViewControl();
                                    await InitWebViewAsync(true);
                                }
                                catch (Exception recEx)
                                {
                                    HandleWebViewInitFailure(recEx);
                                }
                                finally
                                {
                                    _isRecoveringWebView = false;
                                }
                            }));
                        }
                        catch (Exception invEx)
                        {
                            _isRecoveringWebView = false;
                            LogError("process-recover-invoke", invEx);
                        }
                    }
                }
                else if (e.ProcessFailedKind == CoreWebView2ProcessFailedKind.RenderProcessExited || e.ProcessFailedKind == CoreWebView2ProcessFailedKind.RenderProcessUnresponsive)
                {
                    try
                    {
                        if (File.Exists(_indexHtmlPath))
                        {
                            _activeNavId = 0;
                            _navStage = 1;
                            core.Navigate(new Uri(_indexHtmlPath).AbsoluteUri);
                        }
                    }
                    catch (Exception reloadEx)
                    {
                        LogError("process-reload", reloadEx);
                    }
                }
            };
            core.NavigationStarting += (s, e) =>
            {
                _activeNavId = e.NavigationId;
            };
            core.NavigationCompleted += (s, e) =>
            {
                if (e.IsSuccess)
                {
                    if (_activeNavId != 0 && e.NavigationId != _activeNavId) return;
                    _navFallbackTimer.Stop();
                    if (!_webReady)
                    {
                        _webReady = true;
                        NativeServices.ApplyRoundedWindow(this, 8);
                        if (_pendingShow != null)
                        {
                            var pending = _pendingShow;
                            _pendingShow = null;
                            pending();
                        }
                        else if (_isAutoStart)
                        {
                            Hide();
                        }
                        else
                        {
                            ShowPopup(false, true, true, null);
                        }
                    }
                }
                else
                {
                    if (e.WebErrorStatus == CoreWebView2WebErrorStatus.OperationCanceled)
                    {
                        LogError("nav-canceled", "Ignored OperationCanceled (stage=" + _navStage + ", navId=" + e.NavigationId + ")");
                        return;
                    }
                    if (_activeNavId != 0 && e.NavigationId != _activeNavId) return;
                    LogError("nav-failed", "NavigationCompleted failed (stage=" + _navStage + "): " + e.WebErrorStatus + " http=" + e.HttpStatusCode);
                    TryNextNavigationFallback(core);
                }
            };
            _navStage = 0;
            _activeNavId = 0;
            _navFallbackTimer.Interval = 5000;
            _navFallbackTimer.Start();
            core.Navigate("https://app.poptrans.local/index.html");
        }

        void PostWebMessage(object obj)
        {
            if (_webView == null || IsDisposed) return;
            string json;
            try { json = JsonUtil.Serialize(obj); } catch { return; }
            Action send = () =>
            {
                try
                {
                    if (!IsDisposed && _webView != null && _webView.CoreWebView2 != null)
                        _webView.CoreWebView2.PostWebMessageAsJson(json);
                }
                catch { }
            };
            if (InvokeRequired)
            {
                try { if (IsHandleCreated && !IsDisposed) BeginInvoke(send); } catch { }
            }
            else
            {
                send();
            }
        }

        void SendQuickAction(Dictionary<string, object> payload)
        {
            PostWebMessage(new Dictionary<string, object> { { "kind", "quick-action" }, { "payload", payload } });
        }

        void EmitTranslateEvent(int reqId, string type, object data)
        {
            if (reqId != _activeTranslateReqId) return;
            PostWebMessage(new Dictionary<string, object>
            {
                { "kind", "translate-event" },
                { "payload", new Dictionary<string, object> { { "reqId", reqId }, { "type", type }, { "data", data } } }
            });
        }

        void Core_WebMessageReceived(object sender, CoreWebView2WebMessageReceivedEventArgs e)
        {
            var msg = JsonUtil.DeserializeDict(e.WebMessageAsJson);
            string kind = JsonUtil.GetStr(msg, "kind");
            if (kind == "drag")
            {
                NativeServices.ReleaseCapture();
                NativeServices.SendMessage(Handle, NativeServices.WM_NCLBUTTONDOWN, NativeServices.HTCAPTION, 0);
                return;
            }
            if (kind == "cancelTranslate")
            {
                int cid = JsonUtil.GetInt(msg, "reqId");
                if (cid == _activeTranslateReqId) Interlocked.Increment(ref _activeTranslateReqId);
                return;
            }
            if (kind != "rpc") return;

            int id = JsonUtil.GetInt(msg, "id");
            string method = JsonUtil.GetStr(msg, "method");
            var payload = JsonUtil.GetDict(msg, "payload");

            Task.Run(() =>
            {
                try
                {
                    object result = HandleRpc(method, payload);
                    PostWebMessage(new Dictionary<string, object> { { "kind", "rpc-res" }, { "id", id }, { "ok", true }, { "result", result } });
                }
                catch (Exception ex)
                {
                    PostWebMessage(new Dictionary<string, object> { { "kind", "rpc-res" }, { "id", id }, { "ok", false }, { "error", ex.Message } });
                }
            });
        }

        object HandleRpc(string method, Dictionary<string, object> payload)
        {
            switch (method)
            {
                case "bootstrap":
                {
                    var cfg = ConfigStore.LoadConfig();
                    var order = JsonUtil.GetStrList(JsonUtil.GetDict(cfg, "general"), "pluginOrder");
                    return new Dictionary<string, object>
                    {
                        { "isDesktop", true },
                        { "version", APP_VERSION + " (Lite)" },
                        { "releasesUrl", RELEASES_URL },
                        { "plugins", Translators.GetPluginsMetadata(order) },
                        { "config", cfg },
                        { "history", ConfigStore.LoadHistory() },
                        { "defaultShortcuts", ConfigStore.DefaultShortcuts() },
                        { "customPluginDir", "Lite 精简版已内置全部 12 个主流引擎（如需 JS 外部插件请下载 Full 全量版）" },
                        { "pinned", _isPinned },
                        { "autoStart", NativeServices.GetAutoStart() },
                        { "autoStartBlocked", NativeServices.IsAutoStartDisabledBySystem() },
                        { "updateInfo", _latestUpdateInfo },
                        { "canSelfUpdate", true },
                        { "updatedFrom", _updatedFrom },
                        { "hotkeyStatus", _hotkeyStatus }
                    };
                }
                case "saveConfig":
                {
                    var saved = ConfigStore.SaveConfig(payload);
                    if (payload.ContainsKey("shortcuts"))
                    {
                        Invoke((Action)(() => { RegisterGlobalHotkeys(); RebuildTrayMenu(); }));
                    }
                    var gen = JsonUtil.GetDict(payload, "general");
                    if (gen.ContainsKey("themeStyle"))
                    {
                        Color bg = ResolveThemeBackColor(JsonUtil.GetStr(gen, "themeStyle", "aurora"));
                        Invoke((Action)(() =>
                        {
                            if (!IsDisposed)
                            {
                                BackColor = bg;
                                if (_webView != null && !_webView.IsDisposed) _webView.DefaultBackgroundColor = bg;
                            }
                        }));
                    }
                    if (gen.ContainsKey("windowSize"))
                    {
                        Size sz = GetConfiguredSize(gen);
                        Invoke((Action)(() => { Size = sz; NativeServices.ApplyRoundedWindow(this, 8); }));
                    }
                    if (gen.ContainsKey("alwaysOnTop"))
                    {
                        _isPinned = JsonUtil.GetBool(gen, "alwaysOnTop");
                        Invoke((Action)(() =>
                        {
                            if (_isPinned) _outsideTimer.Stop();
                            else if (Visible) StartOutsideTimer();
                            RebuildTrayMenu();
                        }));
                    }
                    return new Dictionary<string, object> { { "ok", true }, { "config", saved }, { "hotkeyStatus", _hotkeyStatus } };
                }
                case "clearHistory":
                    return new Dictionary<string, object> { { "ok", true }, { "history", ConfigStore.ClearHistory() } };

                case "startSnip":
                    BeginInvoke((Action)TriggerSnipOcr);
                    return new Dictionary<string, object> { { "ok", true } };

                case "openExternal":
                    OpenExternal(JsonUtil.GetStr(payload, "url"));
                    return new Dictionary<string, object> { { "ok", true } };

                case "copyText":
                    NativeServices.StaSetClipboardText(JsonUtil.GetStr(payload, "text"));
                    return new Dictionary<string, object> { { "ok", true } };

                case "checkUpdate":
                    return RunUpdateCheckSync(false);

                case "startUpdate":
                {
                    var cfg = ConfigStore.LoadConfig();
                    string proxyUrl = JsonUtil.GetStr(JsonUtil.GetDict(cfg, "general"), "proxyUrl", "");
                    return AutoUpdater.DownloadAndApplyUpdate(
                        _latestUpdateInfo,
                        APP_VERSION,
                        proxyUrl,
                        (ev) =>
                        {
                            ev["type"] = "progress";
                            SendUpdateEvent(ev);
                        },
                        () => BeginInvoke((Action)QuitApp));
                }

                case "setAutoStart":
                {
                    bool enable = JsonUtil.GetBool(payload, "enabled", false);
                    bool ok = NativeServices.SetAutoStart(enable);
                    bool current = NativeServices.GetAutoStart();
                    bool blocked = NativeServices.IsAutoStartDisabledBySystem();
                    if (ok)
                    {
                        ConfigStore.SaveConfig(new Dictionary<string, object> { { "general", new Dictionary<string, object> { { "autoStart", current } } } });
                        Invoke((Action)RebuildTrayMenu);
                    }
                    return new Dictionary<string, object>
                    {
                        { "ok", ok },
                        { "enabled", current },
                        { "disabledBySystem", blocked },
                        { "error", ok ? "" : "注册表写入或校验失败" }
                    };
                }

                case "windowControl":
                {
                    string action = JsonUtil.GetStr(payload, "action");
                    if (action == "hide") HidePopup();
                    else if (action == "pin")
                    {
                        _isPinned = !_isPinned;
                        ConfigStore.SaveConfig(new Dictionary<string, object> { { "general", new Dictionary<string, object> { { "alwaysOnTop", _isPinned } } } });
                        Invoke((Action)(() =>
                        {
                            if (_isPinned) _outsideTimer.Stop();
                            else if (Visible) StartOutsideTimer();
                            RebuildTrayMenu();
                        }));
                        return new Dictionary<string, object> { { "ok", true }, { "pinned", _isPinned } };
                    }
                    else if (action == "quit") Invoke((Action)QuitApp);
                    return new Dictionary<string, object> { { "ok", true } };
                }

                case "testPlugin":
                {
                    string pid = JsonUtil.GetStr(payload, "pluginId");
                    var cfg = ConfigStore.LoadConfig();
                    var pCfg = payload.ContainsKey("pluginConfig") ? JsonUtil.GetDict(payload, "pluginConfig") : JsonUtil.GetDict(JsonUtil.GetDict(cfg, "plugins"), pid);
                    string proxyUrl = payload.ContainsKey("proxyUrl") ? JsonUtil.GetStr(payload, "proxyUrl") : JsonUtil.GetStr(JsonUtil.GetDict(cfg, "general"), "proxyUrl");
                    try
                    {
                        string sample = pid == "dict_free" ? "serendipity" : "Hello, world!";
                        var r = Translators.Translate(pid, sample, "en", "zh", "standard", pCfg, proxyUrl);
                        return new Dictionary<string, object> { { "ok", true }, { "preview", JsonUtil.GetStr(r, "text", "连接成功") }, { "latencyMs", JsonUtil.GetInt(r, "latencyMs") } };
                    }
                    catch (Exception ex)
                    {
                        return new Dictionary<string, object> { { "ok", false }, { "error", ex.Message } };
                    }
                }

                case "runOcr":
                {
                    var cfg = ConfigStore.LoadConfig();
                    var gen = JsonUtil.GetDict(cfg, "general");
                    string mode = JsonUtil.GetStr(payload, "mode", JsonUtil.GetStr(gen, "ocrMode", "local"));
                    string imgB64 = JsonUtil.GetStr(payload, "imageBase64");
                    bool fromClip = JsonUtil.GetBool(payload, "fromClipboard");
                    string proxyUrl = JsonUtil.GetStr(gen, "proxyUrl");

                    if (mode == "ai")
                    {
                        if (string.IsNullOrEmpty(imgB64) && fromClip)
                        {
                            using (var bmp = NativeServices.StaGetClipboardImage())
                            {
                                if (bmp == null) return new Dictionary<string, object> { { "ok", false }, { "error", "剪贴板里没有图片" } };
                                imgB64 = NativeServices.BitmapToDataUrl(bmp);
                            }
                        }
                        if (string.IsNullOrEmpty(imgB64)) return new Dictionary<string, object> { { "ok", false }, { "error", "请粘贴或上传一张图片" } };
                        var aiCfg = JsonUtil.GetDict(JsonUtil.GetDict(cfg, "plugins"), "ai_llm");
                        return Translators.RunAiVisionOcr(imgB64, aiCfg, proxyUrl);
                    }
                    else
                    {
                        Bitmap bmp = fromClip ? NativeServices.StaGetClipboardImage() : NativeServices.DataUrlToBitmap(imgB64);
                        if (bmp == null) return new Dictionary<string, object> { { "ok", false }, { "error", fromClip ? "剪贴板里当前没有图片，请先截图" : "未获取到有效图片" } };
                        using (bmp) return NativeServices.RecognizeBitmap(bmp);
                    }
                }

                case "startTranslate":
                {
                    int reqId = JsonUtil.GetInt(payload, "reqId");
                    if (reqId <= 0) reqId = Interlocked.Increment(ref _activeTranslateReqId);
                    else _activeTranslateReqId = reqId;

                    string text = JsonUtil.GetStr(payload, "text").Trim();
                    string from = JsonUtil.GetStr(payload, "from", "auto");
                    string to = JsonUtil.GetStr(payload, "to", "zh");
                    string tone = JsonUtil.GetStr(payload, "tone", "standard");

                    if (string.IsNullOrEmpty(text)) { EmitTranslateEvent(reqId, "done", new Dictionary<string, object> { { "count", 0 } }); return new Dictionary<string, object> { { "reqId", reqId } }; }

                    var cfg = ConfigStore.LoadConfig();
                    var gen = JsonUtil.GetDict(cfg, "general");
                    string proxyUrl = JsonUtil.GetStr(gen, "proxyUrl");
                    var order = JsonUtil.GetStrList(gen, "pluginOrder");
                    string sortMode = JsonUtil.GetStr(gen, "resultSortMode", "custom");
                    var pluginsCfg = JsonUtil.GetDict(cfg, "plugins");

                    var active = new List<Dictionary<string, object>>();
                    foreach (var meta in Translators.GetPluginsMetadata(order))
                    {
                        string pid = JsonUtil.GetStr(meta, "id");
                        if (!JsonUtil.GetBool(JsonUtil.GetDict(pluginsCfg, pid), "enabled")) continue;
                        if (pid == "dict_free" && !Translators.IsSingleEnglishWord(text)) continue;
                        active.Add(meta);
                    }

                    var startList = new List<object>();
                    foreach (var p in active)
                    {
                        startList.Add(new Dictionary<string, object> {
                            { "id", p["id"] }, { "name", p["name"] }, { "badge", p["badge"] }, { "iconText", p["iconText"] }, { "iconClass", p["iconClass"] }
                        });
                    }
                    EmitTranslateEvent(reqId, "start", new Dictionary<string, object> { { "plugins", startList } });
                    if (active.Count == 0) { EmitTranslateEvent(reqId, "done", new Dictionary<string, object> { { "count", 0 } }); return new Dictionary<string, object> { { "reqId", reqId } }; }

                    var resultsById = new ConcurrentDictionary<string, string>();
                    string fastestGood = "";
                    object fastLock = new object();

                    var tasks = new List<Task>();
                    foreach (var p in active)
                    {
                        string pid = JsonUtil.GetStr(p, "id");
                        var pCfg = JsonUtil.GetDict(pluginsCfg, pid);
                        tasks.Add(Task.Run(() =>
                        {
                            try
                            {
                                var r = Translators.Translate(pid, text, from, to, tone, pCfg, proxyUrl,
                                    (delta, acc) => EmitTranslateEvent(reqId, "chunk", new Dictionary<string, object> { { "pluginId", pid }, { "delta", delta }, { "accumulated", acc } }),
                                    () => reqId != _activeTranslateReqId);
                                if (JsonUtil.GetBool(r, "skipped"))
                                {
                                    EmitTranslateEvent(reqId, "skip", new Dictionary<string, object> { { "pluginId", pid } });
                                    return;
                                }
                                string outTxt = JsonUtil.GetStr(r, "text");
                                if (!string.IsNullOrEmpty(outTxt))
                                {
                                    resultsById[pid] = outTxt;
                                    lock (fastLock) { if (string.IsNullOrEmpty(fastestGood)) fastestGood = outTxt; }
                                }
                                r["pluginId"] = pid;
                                EmitTranslateEvent(reqId, "result", r);
                            }
                            catch (Exception ex)
                            {
                                EmitTranslateEvent(reqId, "plugin_error", new Dictionary<string, object> { { "pluginId", pid }, { "error", ex.Message } });
                            }
                        }));
                    }

                    Task.WhenAll(tasks).ContinueWith(_ =>
                    {
                        if (reqId != _activeTranslateReqId) return;
                        string best = fastestGood;
                        if (sortMode != "speed")
                        {
                            foreach (var p in active)
                            {
                                string pid = JsonUtil.GetStr(p, "id");
                                if (resultsById.ContainsKey(pid)) { best = resultsById[pid]; break; }
                            }
                        }
                        var hist = !string.IsNullOrEmpty(best) ? ConfigStore.AddHistory(text, best, from, to) : null;
                        EmitTranslateEvent(reqId, "done", new Dictionary<string, object> { { "count", active.Count }, { "history", hist } });
                    });

                    return new Dictionary<string, object> { { "reqId", reqId } };
                }

                default:
                    throw new Exception("未知方法: " + method);
            }
        }
    }

    static class Program
    {
        [STAThread]
        static void Main(string[] args)
        {
            NativeServices.SetProcessDPIAware();

            // Built-in CLI self-test mode (no GUI needed)
            if (args.Length > 0 && args[0] == "--self-test")
            {
                RunSelfTest();
                return;
            }

            // Friendly check for Edge WebView2 Runtime
            try
            {
                string ver = CoreWebView2Environment.GetAvailableBrowserVersionString();
                if (string.IsNullOrEmpty(ver)) throw new Exception("missing");
            }
            catch
            {
                var res = MessageBox.Show(
                    "检测到当前系统未安装 Microsoft Edge WebView2 运行时。\n\n"
                    + "你可以点击「确定」前往微软官网安装（仅需几秒），\n"
                    + "或者回到 GitHub Releases 下载独立全量版（PopTrans-full.zip）。",
                    "PopTrans Lite — 需要 WebView2 运行时",
                    MessageBoxButtons.OKCancel,
                    MessageBoxIcon.Information);
                if (res == DialogResult.OK)
                {
                    try { Process.Start(new ProcessStartInfo("https://developer.microsoft.com/zh-cn/microsoft-edge/webview2/") { UseShellExecute = true }); } catch { }
                }
                return;
            }

            uint wakeMsg = NativeServices.RegisterWindowMessage("PopTrans_Lite_Wake_Message");
            bool createdNew;
            using (var mutex = new Mutex(true, "Local\\PopTrans_Lite_SingleInstance", out createdNew))
            {
                if (!createdNew)
                {
                    NativeServices.PostMessage((IntPtr)0xFFFF, wakeMsg, IntPtr.Zero, IntPtr.Zero);
                    return;
                }
                Application.EnableVisualStyles();
                Application.SetCompatibleTextRenderingDefault(false);
                bool isAutoStart = false;
                string updatedFrom = "";
                foreach (string a in args)
                {
                    if (string.Equals(a, "--autostart", StringComparison.OrdinalIgnoreCase) || string.Equals(a, "--hidden", StringComparison.OrdinalIgnoreCase))
                    {
                        isAutoStart = true;
                    }
                    else if (a.StartsWith("--updated-from=", StringComparison.OrdinalIgnoreCase))
                    {
                        updatedFrom = a.Substring("--updated-from=".Length).Trim();
                    }
                }
                Application.Run(new MainForm(wakeMsg, isAutoStart, updatedFrom));
            }
        }

        static void RunSelfTest()
        {
            try { Console.OutputEncoding = System.Text.Encoding.UTF8; } catch { }
            Console.WriteLine("WebView2 Runtime: " + CoreWebView2Environment.GetAvailableBrowserVersionString());
            var d = Translators.Translate("dict_free", "serendipity", "en", "zh", "standard", new Dictionary<string, object>(), "");
            Console.WriteLine("dict_free (" + d["latencyMs"] + "ms): " + d["text"]);
            var b = Translators.Translate("bing_free", "Hello world", "en", "zh", "standard", new Dictionary<string, object>(), "");
            Console.WriteLine("bing_free (" + b["latencyMs"] + "ms): " + b["text"]);
            var g = Translators.Translate("google_free", "Hello world", "en", "zh", "standard", new Dictionary<string, object>(), "");
            Console.WriteLine("google_free (" + g["latencyMs"] + "ms): " + g["text"]);

            using (var bmp = new Bitmap(520, 110))
            using (var gr = Graphics.FromImage(bmp))
            using (var font = new Font("Microsoft YaHei UI", 20))
            {
                gr.Clear(Color.White);
                gr.DrawString("PopTrans Lite 极速测试", font, Brushes.Black, 15, 30);
                var ocr1 = NativeServices.RecognizeBitmap(bmp);
                var ocr2 = NativeServices.RecognizeBitmap(bmp);
                Console.WriteLine("OCR warm (" + ocr2["latencyMs"] + "ms): " + ocr2["text"]);
            }
        }
    }
}
