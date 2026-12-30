using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;
using Windows.Foundation;
using Windows.Graphics.Imaging;
using Windows.Media.Ocr;
using Windows.Storage.Streams;

class PopTransHelper
{
    [DllImport("user32.dll")]
    static extern bool SetProcessDPIAware();

    [DllImport("user32.dll")]
    static extern int GetSystemMetrics(int nIndex);

    [DllImport("user32.dll")]
    static extern uint GetClipboardSequenceNumber();

    [DllImport("user32.dll", SetLastError = true)]
    static extern bool OpenClipboard(IntPtr hWndNewOwner);

    [DllImport("user32.dll", SetLastError = true)]
    static extern bool CloseClipboard();

    [DllImport("user32.dll", SetLastError = true)]
    static extern bool EmptyClipboard();

    [DllImport("user32.dll", SetLastError = true)]
    static extern bool IsClipboardFormatAvailable(uint format);

    [DllImport("user32.dll", SetLastError = true)]
    static extern IntPtr GetClipboardData(uint uFormat);

    [DllImport("user32.dll", SetLastError = true)]
    static extern IntPtr SetClipboardData(uint uFormat, IntPtr hMem);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern uint RegisterClipboardFormat(string lpszFormat);

    [DllImport("kernel32.dll", SetLastError = true)]
    static extern IntPtr GlobalAlloc(uint uFlags, UIntPtr dwBytes);

    [DllImport("kernel32.dll", SetLastError = true)]
    static extern IntPtr GlobalLock(IntPtr hMem);

    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool GlobalUnlock(IntPtr hMem);

    [DllImport("kernel32.dll", SetLastError = true)]
    static extern UIntPtr GlobalSize(IntPtr hMem);

    [DllImport("kernel32.dll", SetLastError = true)]
    static extern IntPtr GlobalFree(IntPtr hMem);

    [DllImport("user32.dll")]
    static extern short GetAsyncKeyState(int vKey);

    [DllImport("user32.dll")]
    static extern uint MapVirtualKey(uint uCode, uint uMapType);

    [DllImport("user32.dll", SetLastError = true)]
    static extern uint SendInput(uint nInputs, INPUT[] pInputs, int cbSize);

    [DllImport("user32.dll")]
    static extern IntPtr GetForegroundWindow();

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern int GetClassName(IntPtr hWnd, StringBuilder lpClassName, int nMaxCount);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern int GetWindowText(IntPtr hWnd, StringBuilder lpString, int nMaxCount);

    [DllImport("user32.dll")]
    static extern bool GetCursorPos(out POINT lpPoint);

    [DllImport("user32.dll")]
    static extern bool GetWindowRect(IntPtr hWnd, out RECT lpRect);

    [DllImport("user32.dll")]
    static extern bool IsWindowVisible(IntPtr hWnd);

    [DllImport("user32.dll")]
    static extern bool IsWindow(IntPtr hWnd);

    const int SM_XVIRTUALSCREEN = 76;
    const int SM_YVIRTUALSCREEN = 77;
    const int SM_CXVIRTUALSCREEN = 78;
    const int SM_CYVIRTUALSCREEN = 79;

    const uint CF_DIB = 8;
    const uint CF_UNICODETEXT = 13;
    const uint CF_DIBV5 = 17;
    const uint GMEM_MOVEABLE = 0x0002;
    const uint GMEM_ZEROINIT = 0x0040;

    const int INPUT_KEYBOARD = 1;
    const uint KEYEVENTF_KEYUP = 0x0002;
    const int VK_LBUTTON = 0x01;
    const int VK_RBUTTON = 0x02;
    const ushort VK_CONTROL = 0x11;
    const ushort VK_LCONTROL = 0xA2;
    const ushort VK_RCONTROL = 0xA3;
    const ushort VK_MENU = 0x12;
    const ushort VK_LMENU = 0xA4;
    const ushort VK_RMENU = 0xA5;
    const ushort VK_SHIFT = 0x10;
    const ushort VK_LSHIFT = 0xA0;
    const ushort VK_RSHIFT = 0xA1;
    const ushort VK_LWIN = 0x5B;
    const ushort VK_RWIN = 0x5C;
    const ushort VK_ESCAPE = 0x1B;
    const ushort VK_C = 0x43;
    const ushort VK_MENU_MASK = 0xE8;

    static readonly object _ocrLock = new object();
    static readonly object _stdoutLock = new object();
    static OcrEngine _ocrEngine = null;
    static bool _ocrInitAttempted = false;
    static Bitmap _cachedScreenBmp = null;
    static ImageCodecInfo _jpegCodec = null;
    static int _outsideWatchGen = 0;
    static readonly Regex _cjkSpaceRegex = new Regex(@"(?<=[\u4e00-\u9fa5])\s+(?=[\u4e00-\u9fa5])", RegexOptions.Compiled);
    static readonly Regex _multiSpaceRegex = new Regex(@"\s+", RegexOptions.Compiled);

    static void WriteLineSafe(string line)
    {
        lock (_stdoutLock)
        {
            Console.WriteLine(line);
            Console.Out.Flush();
        }
    }

    static ImageCodecInfo GetJpegCodec()
    {
        if (_jpegCodec != null) return _jpegCodec;
        foreach (ImageCodecInfo codec in ImageCodecInfo.GetImageEncoders())
        {
            if (codec.MimeType == "image/jpeg") { _jpegCodec = codec; break; }
        }
        return _jpegCodec;
    }

    static void SaveJpegFast(Bitmap bmp, string outPath, long quality)
    {
        ImageCodecInfo codec = GetJpegCodec();
        if (codec == null) { bmp.Save(outPath, ImageFormat.Bmp); return; }
        using (EncoderParameters ep = new EncoderParameters(1))
        {
            ep.Param[0] = new EncoderParameter(System.Drawing.Imaging.Encoder.Quality, quality);
            bmp.Save(outPath, codec, ep);
        }
    }

    [StructLayout(LayoutKind.Sequential)]
    struct RECT { public int Left, Top, Right, Bottom; }

    [StructLayout(LayoutKind.Sequential)]
    struct POINT { public int X, Y; }

    [StructLayout(LayoutKind.Sequential)]
    struct INPUT { public int type; public InputUnion u; }

    [StructLayout(LayoutKind.Explicit)]
    struct InputUnion
    {
        [FieldOffset(0)] public MOUSEINPUT mi;
        [FieldOffset(0)] public KEYBDINPUT ki;
        [FieldOffset(0)] public HARDWAREINPUT hi;
    }

    [StructLayout(LayoutKind.Sequential)]
    struct MOUSEINPUT { public int dx, dy; public uint mouseData, dwFlags, time; public IntPtr dwExtraInfo; }

    [StructLayout(LayoutKind.Sequential)]
    struct KEYBDINPUT { public ushort wVk, wScan; public uint dwFlags, time; public IntPtr dwExtraInfo; }

    [StructLayout(LayoutKind.Sequential)]
    struct HARDWAREINPUT { public uint uMsg; public ushort wParamL, wParamH; }

    static Rectangle GetVirtualScreenBounds()
    {
        return new Rectangle(
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN)
        );
    }

    static INPUT MakeKey(ushort vk, bool keyUp)
    {
        INPUT inp = new INPUT();
        inp.type = INPUT_KEYBOARD;
        inp.u.ki.wVk = vk;
        inp.u.ki.wScan = (ushort)MapVirtualKey(vk, 0);
        inp.u.ki.dwFlags = keyUp ? KEYEVENTF_KEYUP : 0;
        return inp;
    }

    static string EscapeJson(string s)
    {
        if (s == null) return "";
        StringBuilder sb = new StringBuilder(s.Length + 16);
        foreach (char c in s)
        {
            switch (c)
            {
                case '\\': sb.Append("\\\\"); break;
                case '"': sb.Append("\\\""); break;
                case '\n': sb.Append("\\n"); break;
                case '\r': sb.Append("\\r"); break;
                case '\t': sb.Append("\\t"); break;
                default:
                    if (c < 32) sb.AppendFormat("\\u{0:x4}", (int)c);
                    else sb.Append(c);
                    break;
            }
        }
        return sb.ToString();
    }

    static bool IsPressed(int vk) { return (GetAsyncKeyState(vk) & 0x8000) != 0; }

    static bool WaitForModifiersRelease(int maxMs)
    {
        ushort[] mods = { VK_MENU, VK_LMENU, VK_RMENU, VK_SHIFT, VK_LSHIFT, VK_RSHIFT, VK_LWIN, VK_RWIN, VK_CONTROL, VK_LCONTROL, VK_RCONTROL };
        int waited = 0;
        while (waited < maxMs)
        {
            bool anyDown = false;
            foreach (ushort vk in mods)
            {
                if (IsPressed(vk)) { anyDown = true; break; }
            }
            if (!anyDown) return true;
            Thread.Sleep(10);
            waited += 10;
        }
        return false;
    }

    // =========================================================
    // 100% Pure Win32 Clipboard (IntPtr.Zero owner, ZERO OLE/STA/WinForms!)
    // Prevents ANY hidden unpumped windows that could hang Feishu/WeChat screenshots!
    // =========================================================
    static bool TryOpenClipboardZero()
    {
        for (int i = 0; i < 8; i++)
        {
            if (OpenClipboard(IntPtr.Zero)) return true;
            Thread.Sleep(10);
        }
        return false;
    }

    static string TryGetClipboardText()
    {
        if (!IsClipboardFormatAvailable(CF_UNICODETEXT)) return "";
        if (!TryOpenClipboardZero()) return "";
        try
        {
            IntPtr hData = GetClipboardData(CF_UNICODETEXT);
            if (hData == IntPtr.Zero) return "";
            IntPtr pData = GlobalLock(hData);
            if (pData == IntPtr.Zero) return "";
            try
            {
                return Marshal.PtrToStringUni(pData) ?? "";
            }
            finally
            {
                GlobalUnlock(hData);
            }
        }
        catch { return ""; }
        finally
        {
            CloseClipboard();
        }
    }

    static void TrySetClipboardText(string text)
    {
        if (string.IsNullOrEmpty(text)) return;
        if (!TryOpenClipboardZero()) return;
        try
        {
            if (!EmptyClipboard()) return;
            byte[] bytes = Encoding.Unicode.GetBytes(text + "\0");
            IntPtr hGlobal = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, (UIntPtr)bytes.Length);
            if (hGlobal == IntPtr.Zero) return;
            IntPtr pMem = GlobalLock(hGlobal);
            if (pMem == IntPtr.Zero)
            {
                GlobalFree(hGlobal);
                return;
            }
            try
            {
                Marshal.Copy(bytes, 0, pMem, bytes.Length);
            }
            finally
            {
                GlobalUnlock(hGlobal);
            }
            if (SetClipboardData(CF_UNICODETEXT, hGlobal) == IntPtr.Zero)
            {
                GlobalFree(hGlobal);
            }
        }
        catch { }
        finally
        {
            CloseClipboard();
        }
    }

    static Bitmap TryGetClipboardImagePureWin32()
    {
        uint cfPng = RegisterClipboardFormat("PNG");
        if (!TryOpenClipboardZero()) return null;
        try
        {
            // 1) Prefer native PNG clipboard format (Feishu, Snipping Tool, browsers)
            if (cfPng != 0 && IsClipboardFormatAvailable(cfPng))
            {
                IntPtr hPng = GetClipboardData(cfPng);
                if (hPng != IntPtr.Zero)
                {
                    int sz = (int)GlobalSize(hPng).ToUInt64();
                    IntPtr p = GlobalLock(hPng);
                    if (p != IntPtr.Zero && sz > 8)
                    {
                        try
                        {
                            byte[] pngBytes = new byte[sz];
                            Marshal.Copy(p, pngBytes, 0, sz);
                            using (MemoryStream ms = new MemoryStream(pngBytes))
                            using (Image tmp = Image.FromStream(ms))
                            {
                                return new Bitmap(tmp);
                            }
                        }
                        finally { GlobalUnlock(hPng); }
                    }
                }
            }

            // 2) Fallback to CF_DIB / CF_DIBV5 -> prepend BITMAPFILEHEADER and decode via GDI+
            uint fmt = IsClipboardFormatAvailable(CF_DIB) ? CF_DIB : (IsClipboardFormatAvailable(CF_DIBV5) ? CF_DIBV5 : 0);
            if (fmt != 0)
            {
                IntPtr hDib = GetClipboardData(fmt);
                if (hDib != IntPtr.Zero)
                {
                    int dibSize = (int)GlobalSize(hDib).ToUInt64();
                    IntPtr p = GlobalLock(hDib);
                    if (p != IntPtr.Zero && dibSize >= 40)
                    {
                        try
                        {
                            byte[] dib = new byte[dibSize];
                            Marshal.Copy(p, dib, 0, dibSize);
                            int headerSize = BitConverter.ToInt32(dib, 0);
                            short bpp = BitConverter.ToInt16(dib, 14);
                            int compression = BitConverter.ToInt32(dib, 16);
                            int clrUsed = BitConverter.ToInt32(dib, 32);
                            int paletteBytes = 0;
                            if (clrUsed > 0) paletteBytes = clrUsed * 4;
                            else if (bpp <= 8) paletteBytes = (1 << bpp) * 4;
                            else if (compression == 3 && headerSize == 40) paletteBytes = 12; // BI_BITFIELDS masks

                            int pixelOffset = 14 + headerSize + paletteBytes;
                            if (pixelOffset > 14 + dibSize) pixelOffset = 14 + headerSize;

                            byte[] bmpFile = new byte[14 + dibSize];
                            bmpFile[0] = (byte)'B';
                            bmpFile[1] = (byte)'M';
                            System.Buffer.BlockCopy(BitConverter.GetBytes(bmpFile.Length), 0, bmpFile, 2, 4);
                            System.Buffer.BlockCopy(BitConverter.GetBytes(pixelOffset), 0, bmpFile, 10, 4);
                            System.Buffer.BlockCopy(dib, 0, bmpFile, 14, dibSize);

                            using (MemoryStream ms = new MemoryStream(bmpFile))
                            using (Image tmp = Image.FromStream(ms))
                            {
                                return new Bitmap(tmp);
                            }
                        }
                        finally { GlobalUnlock(hDib); }
                    }
                }
            }
            return null;
        }
        catch { return null; }
        finally
        {
            CloseClipboard();
        }
    }

    static uint SendSafeCtrlC()
    {
        uint sentTotal = 0;
        try
        {
            INPUT[] ctrlDown = new INPUT[] { MakeKey(VK_LCONTROL, false) };
            sentTotal += SendInput(1, ctrlDown, Marshal.SizeOf(typeof(INPUT)));
            Thread.Sleep(12);

            INPUT[] cTap = new INPUT[] { MakeKey(VK_C, false), MakeKey(VK_C, true) };
            sentTotal += SendInput(2, cTap, Marshal.SizeOf(typeof(INPUT)));
            Thread.Sleep(12);
        }
        finally
        {
            INPUT[] ctrlUp = new INPUT[] { MakeKey(VK_LCONTROL, true) };
            sentTotal += SendInput(1, ctrlUp, Marshal.SizeOf(typeof(INPUT)));
        }
        return sentTotal;
    }

    static bool WaitClipboardChange(uint seqBefore, int maxLoops)
    {
        for (int i = 0; i < maxLoops; i++)
        {
            Thread.Sleep(6);
            if (GetClipboardSequenceNumber() != seqBefore) return true;
        }
        return false;
    }

    static string GrabSelectionJson()
    {
        IntPtr fg = GetForegroundWindow();
        var clsSb = new StringBuilder(128);
        var titleSb = new StringBuilder(128);
        if (fg != IntPtr.Zero)
        {
            GetClassName(fg, clsSb, clsSb.Capacity);
            GetWindowText(fg, titleSb, titleSb.Capacity);
        }
        string fgClass = clsSb.ToString();
        string fgTitle = titleSb.ToString();

        bool altWasDown = IsPressed(VK_MENU) || IsPressed(VK_LMENU) || IsPressed(VK_RMENU);
        if (altWasDown)
        {
            INPUT[] mask = new INPUT[] { MakeKey(VK_MENU_MASK, false), MakeKey(VK_MENU_MASK, true) };
            SendInput(2, mask, Marshal.SizeOf(typeof(INPUT)));
        }

        string prevText = TryGetClipboardText();
        bool hadText = !string.IsNullOrEmpty(prevText);
        uint seqBefore = GetClipboardSequenceNumber();

        bool released = WaitForModifiersRelease(1000);
        if (!released)
        {
            return "{\"ok\":true,\"changed\":false,\"reason\":\"modifiers_timeout\",\"fgClass\":\"" + EscapeJson(fgClass) + "\",\"text\":\"\"}";
        }

        Thread.Sleep(16);
        uint sent = SendSafeCtrlC();
        bool changed = WaitClipboardChange(seqBefore, 36);
        bool retriedEsc = false;

        if (!changed && fgClass.StartsWith("Chrome_WidgetWin", StringComparison.OrdinalIgnoreCase))
        {
            retriedEsc = true;
            INPUT[] escTap = new INPUT[] { MakeKey(VK_ESCAPE, false), MakeKey(VK_ESCAPE, true) };
            SendInput(2, escTap, Marshal.SizeOf(typeof(INPUT)));
            Thread.Sleep(28);
            sent = SendSafeCtrlC();
            changed = WaitClipboardChange(seqBefore, 36);
        }

        string selected = changed ? TryGetClipboardText() : "";
        if (changed && hadText && selected != prevText)
        {
            TrySetClipboardText(prevText);
        }

        return "{\"ok\":true,\"changed\":" + (changed ? "true" : "false")
            + ",\"altDown\":" + (altWasDown ? "true" : "false")
            + ",\"retriedEsc\":" + (retriedEsc ? "true" : "false")
            + ",\"sent\":" + sent
            + ",\"fgClass\":\"" + EscapeJson(fgClass) + "\""
            + ",\"fgTitle\":\"" + EscapeJson(fgTitle) + "\""
            + ",\"text\":\"" + EscapeJson(selected) + "\"}";
    }

    // =========================================================
    // Screen Capture & OCR-Optimized Cropping (High Accuracy!)
    // =========================================================
    static void DisposeCachedScreen()
    {
        if (_cachedScreenBmp != null)
        {
            try { _cachedScreenBmp.Dispose(); } catch { }
            _cachedScreenBmp = null;
        }
    }

    static string CaptureScreenJson(string outPath)
    {
        Stopwatch sw = Stopwatch.StartNew();
        SetProcessDPIAware();
        DisposeCachedScreen();

        Rectangle bounds = GetVirtualScreenBounds();
        Bitmap bmp = new Bitmap(bounds.Width, bounds.Height, PixelFormat.Format24bppRgb);
        using (Graphics g = Graphics.FromImage(bmp))
        {
            g.CopyFromScreen(bounds.Left, bounds.Top, 0, 0, bounds.Size, CopyPixelOperation.SourceCopy);
        }
        _cachedScreenBmp = bmp;

        string dir = Path.GetDirectoryName(outPath);
        if (!string.IsNullOrEmpty(dir) && !Directory.Exists(dir)) Directory.CreateDirectory(dir);

        if (outPath.EndsWith(".jpg", StringComparison.OrdinalIgnoreCase) || outPath.EndsWith(".jpeg", StringComparison.OrdinalIgnoreCase))
            SaveJpegFast(bmp, outPath, 88L);
        else if (outPath.EndsWith(".bmp", StringComparison.OrdinalIgnoreCase))
            bmp.Save(outPath, ImageFormat.Bmp);
        else
            bmp.Save(outPath, ImageFormat.Png);

        sw.Stop();
        return "{\"ok\":true,\"x\":" + bounds.Left
            + ",\"y\":" + bounds.Top
            + ",\"width\":" + bounds.Width
            + ",\"height\":" + bounds.Height
            + ",\"captureMs\":" + sw.ElapsedMilliseconds + "}";
    }

    static Bitmap CropBitmapSafe(Bitmap src, int x, int y, int w, int h)
    {
        int cx = Math.Max(0, Math.Min(x, src.Width - 1));
        int cy = Math.Max(0, Math.Min(y, src.Height - 1));
        int cw = Math.Max(1, Math.Min(w, src.Width - cx));
        int ch = Math.Max(1, Math.Min(h, src.Height - cy));
        Rectangle rect = new Rectangle(cx, cy, cw, ch);
        return src.Clone(rect, PixelFormat.Format24bppRgb);
    }

    // Sample corner pixels to estimate background color so padding never adds a false high-contrast border
    static Color EstimateBorderColor(Bitmap bmp)
    {
        int w = bmp.Width, h = bmp.Height;
        Color[] pts = new Color[] {
            bmp.GetPixel(0, 0),
            bmp.GetPixel(Math.Max(0, w - 1), 0),
            bmp.GetPixel(0, Math.Max(0, h - 1)),
            bmp.GetPixel(Math.Max(0, w - 1), Math.Max(0, h - 1))
        };
        int r = 0, g = 0, b = 0;
        foreach (Color c in pts) { r += c.R; g += c.G; b += c.B; }
        return Color.FromArgb(255, r / 4, g / 4, b / 4);
    }

    // Fast adaptive upscaling (1.5x-1.8x HighQualityBicubic for sharp small text) + 12px matched-color padding in 24bpp RGB
    static Bitmap PrepareBitmapForOcr(Bitmap src)
    {
        double scale = 1.0;
        if (src.Height < 64 && src.Width < 1200) scale = 1.8;
        else if (src.Height < 240 && src.Width < 1300) scale = 1.5;
        else if (src.Width < 480 && src.Height < 400) scale = 1.4;

        int nw = Math.Min(1920, Math.Max(1, (int)Math.Round(src.Width * scale)));
        int nh = Math.Min(1920, Math.Max(1, (int)Math.Round(src.Height * scale)));
        int pad = 12;
        Color bg = EstimateBorderColor(src);

        Bitmap outBmp = new Bitmap(nw + pad * 2, nh + pad * 2, PixelFormat.Format24bppRgb);
        using (Graphics g = Graphics.FromImage(outBmp))
        {
            g.Clear(bg);
            if (nw == src.Width && nh == src.Height)
            {
                g.DrawImageUnscaled(src, pad, pad);
            }
            else
            {
                g.InterpolationMode = InterpolationMode.HighQualityBicubic;
                g.PixelOffsetMode = PixelOffsetMode.HighQuality;
                using (ImageAttributes ia = new ImageAttributes())
                {
                    ia.SetWrapMode(WrapMode.TileFlipXY);
                    g.DrawImage(src, new Rectangle(pad, pad, nw, nh), 0, 0, src.Width, src.Height, GraphicsUnit.Pixel, ia);
                }
            }
        }
        return outBmp;
    }

    static string CropForOcrJson(string argsStr)
    {
        try
        {
            if (_cachedScreenBmp == null)
                return "{\"ok\":false,\"error\":\"屏幕截图缓存已失效，请重新框选\"}";
            string[] parts = argsStr.Split(new[] { ' ' }, 5, StringSplitOptions.RemoveEmptyEntries);
            if (parts.Length < 5)
                return "{\"ok\":false,\"error\":\"裁剪参数无效\"}";
            int x = int.Parse(parts[0]);
            int y = int.Parse(parts[1]);
            int w = int.Parse(parts[2]);
            int h = int.Parse(parts[3]);
            string outPath = parts[4].Trim();

            string dir = Path.GetDirectoryName(outPath);
            if (!string.IsNullOrEmpty(dir) && !Directory.Exists(dir)) Directory.CreateDirectory(dir);

            using (Bitmap cropped = CropBitmapSafe(_cachedScreenBmp, x, y, w, h))
            using (Bitmap prepped = PrepareBitmapForOcr(cropped))
            {
                DisposeCachedScreen();
                if (outPath.EndsWith(".bmp", StringComparison.OrdinalIgnoreCase))
                    prepped.Save(outPath, ImageFormat.Bmp);
                else
                    prepped.Save(outPath, ImageFormat.Png);
                return "{\"ok\":true,\"path\":\"" + EscapeJson(outPath) + "\",\"width\":" + prepped.Width + ",\"height\":" + prepped.Height + "}";
            }
        }
        finally
        {
            DisposeCachedScreen();
        }
    }

    static string SaveClipboardImageJson(string outPath)
    {
        using (Bitmap bmp = TryGetClipboardImagePureWin32())
        {
            if (bmp == null)
                return "{\"ok\":false,\"error\":\"剪贴板里当前没有图片，请先截图（Win+Shift+S）或复制一张图片后再试。\"}";
            string dir = Path.GetDirectoryName(outPath);
            if (!string.IsNullOrEmpty(dir) && !Directory.Exists(dir)) Directory.CreateDirectory(dir);
            using (Bitmap prepped = PrepareBitmapForOcr(bmp))
            {
                if (outPath.EndsWith(".bmp", StringComparison.OrdinalIgnoreCase))
                    prepped.Save(outPath, ImageFormat.Bmp);
                else
                    prepped.Save(outPath, ImageFormat.Png);
            }
            return "{\"ok\":true,\"path\":\"" + EscapeJson(outPath) + "\"}";
        }
    }

    // =========================================================
    // Fallback Native WinRT OCR (used only if RapidOCR is unavailable)
    // =========================================================
    static OcrEngine EnsureOcrEngine()
    {
        if (_ocrEngine != null) return _ocrEngine;
        lock (_ocrLock)
        {
            if (_ocrEngine != null) return _ocrEngine;
            if (_ocrInitAttempted) return null;
            _ocrInitAttempted = true;
            try
            {
                _ocrEngine = OcrEngine.TryCreateFromUserProfileLanguages();
                if (_ocrEngine == null)
                {
                    var langs = OcrEngine.AvailableRecognizerLanguages;
                    if (langs != null && langs.Count > 0)
                    {
                        _ocrEngine = OcrEngine.TryCreateFromLanguage(langs[0]);
                    }
                }
            }
            catch
            {
                _ocrEngine = null;
            }
            return _ocrEngine;
        }
    }

    static string RecognizeBitmapJson(Bitmap rawBmp)
    {
        Stopwatch sw = Stopwatch.StartNew();
        OcrEngine engine = EnsureOcrEngine();
        if (engine == null)
        {
            return "{\"ok\":false,\"error\":\"当前 Windows 系统未安装可用的 OCR 语言包，请在系统设置中安装语言包或切换为 AI 视觉 OCR。\"}";
        }

        using (Bitmap workBmp = PrepareBitmapForOcr(rawBmp))
        {
            int width = workBmp.Width;
            int height = workBmp.Height;
            int stride = width * 4;
            byte[] pixels = new byte[stride * height];

            BitmapData data = workBmp.LockBits(new Rectangle(0, 0, width, height), ImageLockMode.ReadOnly, PixelFormat.Format32bppArgb);
            try
            {
                if (data.Stride == stride)
                {
                    Marshal.Copy(data.Scan0, pixels, 0, pixels.Length);
                }
                else
                {
                    for (int row = 0; row < height; row++)
                    {
                        IntPtr rowPtr = new IntPtr(data.Scan0.ToInt64() + row * data.Stride);
                        Marshal.Copy(rowPtr, pixels, row * stride, stride);
                    }
                }
            }
            finally
            {
                workBmp.UnlockBits(data);
            }

            for (int i = 3; i < pixels.Length; i += 4) pixels[i] = 255;

            OcrResult result;
            IBuffer ibuf;
            using (DataWriter writer = new DataWriter())
            {
                writer.WriteBytes(pixels);
                ibuf = writer.DetachBuffer();
            }

            using (SoftwareBitmap softBmp = SoftwareBitmap.CreateCopyFromBuffer(
                ibuf,
                BitmapPixelFormat.Bgra8,
                width,
                height,
                BitmapAlphaMode.Premultiplied))
            {
                IAsyncOperation<OcrResult> op = engine.RecognizeAsync(softBmp);
                if (op.Status == AsyncStatus.Started)
                {
                    using (ManualResetEventSlim waitEv = new ManualResetEventSlim(false))
                    {
                        op.Completed = delegate { waitEv.Set(); };
                        if (op.Status == AsyncStatus.Started) waitEv.Wait(15000);
                    }
                }
                result = op.GetResults();
            }

            List<string> lines = new List<string>();
            if (result != null && result.Lines != null)
            {
                foreach (OcrLine line in result.Lines)
                {
                    string t = _multiSpaceRegex.Replace(line.Text ?? "", " ").Trim();
                    t = _cjkSpaceRegex.Replace(t, "");
                    if (t.Length > 0) lines.Add(t);
                }
            }

            string finalText = string.Join("\n", lines.ToArray()).Trim();
            string langTag = engine.RecognizerLanguage != null ? engine.RecognizerLanguage.LanguageTag : "系统默认";
            sw.Stop();

            return "{\"ok\":true,\"text\":\"" + EscapeJson(finalText)
                + "\",\"language\":\"" + EscapeJson(langTag)
                + "\",\"lineCount\":" + lines.Count
                + ",\"ocrMs\":" + sw.ElapsedMilliseconds + "}";
        }
    }

    static string OcrCropJson(string argsStr)
    {
        try
        {
            if (_cachedScreenBmp == null)
                return "{\"ok\":false,\"error\":\"屏幕截图缓存已失效，请重新框选\"}";
            string[] parts = argsStr.Split(new[] { ' ' }, StringSplitOptions.RemoveEmptyEntries);
            if (parts.Length < 4)
                return "{\"ok\":false,\"error\":\"裁剪参数无效\"}";
            int x = int.Parse(parts[0]);
            int y = int.Parse(parts[1]);
            int w = int.Parse(parts[2]);
            int h = int.Parse(parts[3]);
            using (Bitmap cropped = CropBitmapSafe(_cachedScreenBmp, x, y, w, h))
            {
                DisposeCachedScreen();
                return RecognizeBitmapJson(cropped);
            }
        }
        finally
        {
            DisposeCachedScreen();
        }
    }

    static string CropDataUrlJson(string argsStr)
    {
        try
        {
            if (_cachedScreenBmp == null)
                return "{\"ok\":false,\"error\":\"屏幕截图缓存已失效，请重新框选\"}";
            string[] parts = argsStr.Split(new[] { ' ' }, StringSplitOptions.RemoveEmptyEntries);
            if (parts.Length < 4)
                return "{\"ok\":false,\"error\":\"裁剪参数无效\"}";
            int x = int.Parse(parts[0]);
            int y = int.Parse(parts[1]);
            int w = int.Parse(parts[2]);
            int h = int.Parse(parts[3]);
            using (Bitmap cropped = CropBitmapSafe(_cachedScreenBmp, x, y, w, h))
            using (MemoryStream ms = new MemoryStream())
            {
                DisposeCachedScreen();
                cropped.Save(ms, ImageFormat.Png);
                string b64 = Convert.ToBase64String(ms.ToArray());
                return "{\"ok\":true,\"dataUrl\":\"data:image/png;base64," + b64 + "\"}";
            }
        }
        finally
        {
            DisposeCachedScreen();
        }
    }

    static string OcrFileJson(string filePath)
    {
        if (string.IsNullOrEmpty(filePath) || !File.Exists(filePath))
            return "{\"ok\":false,\"error\":\"未找到待识别的图片文件。\"}";
        using (Bitmap bmp = new Bitmap(filePath))
        {
            return RecognizeBitmapJson(bmp);
        }
    }

    static string OcrClipboardJson()
    {
        using (Bitmap bmp = TryGetClipboardImagePureWin32())
        {
            if (bmp == null)
                return "{\"ok\":false,\"error\":\"剪贴板里当前没有图片，请先截图（Win+Shift+S）或复制一张图片后再试。\"}";
            return RecognizeBitmapJson(bmp);
        }
    }

    static string ClipboardImageDataUrlJson()
    {
        using (Bitmap bmp = TryGetClipboardImagePureWin32())
        {
            if (bmp == null)
                return "{\"ok\":false,\"error\":\"剪贴板里没有图片，请先截图（Win+Shift+S）\"}";
            using (MemoryStream ms = new MemoryStream())
            {
                bmp.Save(ms, ImageFormat.Png);
                return "{\"ok\":true,\"dataUrl\":\"data:image/png;base64," + Convert.ToBase64String(ms.ToArray()) + "\"}";
            }
        }
    }

    // Zero-spawn in-daemon outside-click watcher (replaces spawning a new .NET process on every window show!)
    static void StartOutsideWatcher(long hwndLong)
    {
        int gen = Interlocked.Increment(ref _outsideWatchGen);
        IntPtr target = new IntPtr(hwndLong);
        Thread t = new Thread(() =>
        {
            try
            {
                SetProcessDPIAware();
                bool prevDown = IsPressed(VK_LBUTTON) || IsPressed(VK_RBUTTON);
                while (Interlocked.CompareExchange(ref _outsideWatchGen, 0, 0) == gen && IsWindow(target) && IsWindowVisible(target))
                {
                    Thread.Sleep(35);
                    if (Interlocked.CompareExchange(ref _outsideWatchGen, 0, 0) != gen) return;
                    bool nowDown = IsPressed(VK_LBUTTON) || IsPressed(VK_RBUTTON);
                    if (nowDown && !prevDown)
                    {
                        POINT pt;
                        RECT r;
                        if (GetCursorPos(out pt) && GetWindowRect(target, out r))
                        {
                            bool inside = (pt.X >= r.Left && pt.X <= r.Right && pt.Y >= r.Top && pt.Y <= r.Bottom);
                            if (!inside)
                            {
                                if (Interlocked.CompareExchange(ref _outsideWatchGen, gen + 1, gen) == gen)
                                {
                                    WriteLineSafe("{\"ok\":true,\"event\":\"outside-click\"}");
                                }
                                return;
                            }
                        }
                    }
                    prevDown = nowDown;
                }
            }
            catch { }
        });
        t.IsBackground = true;
        t.Start();
    }

    static void StopOutsideWatcher()
    {
        Interlocked.Increment(ref _outsideWatchGen);
    }

    // 0%-CPU pure MTA headless daemon: ZERO WinForms, ZERO OLE/STA, ZERO hidden windows!
    static void RunDaemon()
    {
        SetProcessDPIAware();
        GetJpegCodec();
        WriteLineSafe("{\"ready\":true}");

        string line;
        while ((line = Console.ReadLine()) != null)
        {
            line = line.Trim();
            if (line.Length == 0) continue;
            try
            {
                if (line == "ping")
                {
                    WriteLineSafe("{\"ok\":true,\"pong\":true}");
                }
                else if (line.StartsWith("watch-outside "))
                {
                    long hwndVal;
                    if (long.TryParse(line.Substring(14).Trim(), out hwndVal))
                        StartOutsideWatcher(hwndVal);
                    WriteLineSafe("{\"ok\":true}");
                }
                else if (line == "stop-outside")
                {
                    StopOutsideWatcher();
                    WriteLineSafe("{\"ok\":true}");
                }
                else if (line == "grab-selection")
                {
                    WriteLineSafe(GrabSelectionJson());
                }
                else if (line.StartsWith("capture-screen "))
                {
                    WriteLineSafe(CaptureScreenJson(line.Substring(15).Trim()));
                }
                else if (line.StartsWith("crop-for-ocr "))
                {
                    WriteLineSafe(CropForOcrJson(line.Substring(13).Trim()));
                }
                else if (line.StartsWith("save-clipboard-image "))
                {
                    WriteLineSafe(SaveClipboardImageJson(line.Substring(21).Trim()));
                }
                else if (line.StartsWith("ocr-crop "))
                {
                    WriteLineSafe(OcrCropJson(line.Substring(9).Trim()));
                }
                else if (line.StartsWith("crop-dataurl "))
                {
                    WriteLineSafe(CropDataUrlJson(line.Substring(13).Trim()));
                }
                else if (line == "clear-screen")
                {
                    DisposeCachedScreen();
                    WriteLineSafe("{\"ok\":true}");
                }
                else if (line.StartsWith("ocr-file "))
                {
                    WriteLineSafe(OcrFileJson(line.Substring(9).Trim()));
                }
                else if (line == "ocr-clipboard")
                {
                    WriteLineSafe(OcrClipboardJson());
                }
                else if (line == "clipboard-image-dataurl")
                {
                    WriteLineSafe(ClipboardImageDataUrlJson());
                }
                else if (line == "quit")
                {
                    StopOutsideWatcher();
                    DisposeCachedScreen();
                    break;
                }
                else
                {
                    WriteLineSafe("{\"ok\":false,\"error\":\"unknown command\"}");
                }
            }
            catch (Exception ex)
            {
                WriteLineSafe("{\"ok\":false,\"error\":\"" + EscapeJson(ex.Message) + "\"}");
            }
        }
    }

    // Hook-free outside-click detector (never installs OS hooks, never creates windows!)
    static void PollOutside(long hwndLong)
    {
        SetProcessDPIAware();
        IntPtr target = new IntPtr(hwndLong);
        bool prevDown = IsPressed(VK_LBUTTON) || IsPressed(VK_RBUTTON);

        while (IsWindow(target) && IsWindowVisible(target))
        {
            Thread.Sleep(45);
            bool nowDown = IsPressed(VK_LBUTTON) || IsPressed(VK_RBUTTON);
            if (nowDown && !prevDown)
            {
                POINT pt;
                RECT r;
                if (GetCursorPos(out pt) && GetWindowRect(target, out r))
                {
                    bool inside = (pt.X >= r.Left && pt.X <= r.Right && pt.Y >= r.Top && pt.Y <= r.Bottom);
                    if (!inside)
                    {
                        Console.WriteLine("{\"ok\":true,\"event\":\"outside-click\"}");
                        Console.Out.Flush();
                        return;
                    }
                }
            }
            prevDown = nowDown;
        }
    }

    [MTAThread]
    static void Main(string[] args)
    {
        Console.InputEncoding = Encoding.UTF8;
        Console.OutputEncoding = Encoding.UTF8;
        if (args.Length == 0) { Console.WriteLine("{\"ok\":false,\"error\":\"missing command\"}"); return; }
        try
        {
            string cmd = args[0].ToLowerInvariant();
            if (cmd == "daemon") RunDaemon();
            else if (cmd == "grab-selection") Console.WriteLine(GrabSelectionJson());
            else if (cmd == "poll-outside" && args.Length >= 2) PollOutside(long.Parse(args[1]));
            else if (cmd == "capture-screen" && args.Length >= 2) Console.WriteLine(CaptureScreenJson(args[1]));
            else if (cmd == "ocr-file" && args.Length >= 2) Console.WriteLine(OcrFileJson(args[1]));
            else if (cmd == "ocr-clipboard") Console.WriteLine(OcrClipboardJson());
            else Console.WriteLine("{\"ok\":false,\"error\":\"unknown command\"}");
        }
        catch (Exception ex)
        {
            Console.WriteLine("{\"ok\":false,\"error\":\"" + EscapeJson(ex.Message) + "\"}");
        }
    }
}
