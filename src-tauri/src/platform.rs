#[derive(Debug, Clone)]
pub struct CapturedScreen {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub image: image::RgbaImage,
}

#[derive(Debug, Clone)]
pub struct AutoStartStatus {
    pub enabled: bool,
    pub disabled_by_system: bool,
}

pub fn is_system_flyout_process_or_class(proc_name: &str, class_name: &str) -> bool {
    let p = proc_name.trim().to_ascii_lowercase();
    let c = class_name.trim().to_ascii_lowercase();

    let match_proc = matches!(
        p.as_str(),
        "textinputhost.exe"
            | "windowsinternal.composableshell.experiences.textinput.inputapp.exe"
            | "ctfmon.exe"
            | "sogoucloud.exe"
            | "sogouime.exe"
            | "baidupinyin.exe"
            | "qqpy.exe"
            | "weixininput.exe"
            | "weaselserver.exe"
            | "rime.exe"
    );
    if match_proc {
        return true;
    }

    matches!(
        c.as_str(),
        "windows.ui.core.corewindow" | "msctfime ui" | "cicmarshalwndclass" | "ime"
    ) || c.contains("candidate")
        || c.contains("textinput")
}

#[cfg(target_os = "windows")]
mod imp {
    use super::{AutoStartStatus, CapturedScreen};
    use image::RgbImage;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::thread;
    use std::time::Duration;
    use windows_sys::Win32::Foundation::{CloseHandle, GlobalFree, HWND, POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC,
        GetDIBits, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
        SRCCOPY,
    };
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber,
        IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{
        GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
        GMEM_ZEROINIT,
    };
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
        RegSetValueExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE,
        REG_BINARY, REG_SZ,
    };
    use windows_sys::Win32::System::Threading::{
        AttachThreadInput, GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
        KEYEVENTF_KEYUP, VK_C, VK_CONTROL, VK_ESCAPE, VK_LBUTTON, VK_LCONTROL, VK_LMENU, VK_LSHIFT,
        VK_LWIN, VK_MENU, VK_RBUTTON, VK_RCONTROL, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, GetClassNameW, GetCursorPos, GetForegroundWindow,
        GetSystemMetrics, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IsIconic,
        MessageBoxW, SetForegroundWindow, SetWindowLongW, SetWindowPos, ShowWindow,
        WindowFromPoint, GWL_EXSTYLE, GWL_STYLE, HWND_TOPMOST, IDYES, MB_ICONERROR,
        MB_ICONWARNING, MB_OK, MB_YESNO, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
        SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SWP_FRAMECHANGED, SWP_NOMOVE, SWP_NOSIZE,
        SWP_NOZORDER, SWP_SHOWWINDOW, SW_RESTORE, SW_SHOW, WS_BORDER, WS_CAPTION,
        WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_DLGFRAME, WS_EX_CLIENTEDGE, WS_EX_DLGMODALFRAME,
        WS_EX_WINDOWEDGE, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
    };

    const CF_DIB: u32 = 8;
    const CF_UNICODETEXT: u32 = 13;
    const CF_DIBV5: u32 = 17;
    const VK_MENU_MASK: u16 = 0xE8;

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    pub fn strip_windows_frame_border(win: &tauri::WebviewWindow) {
        if let Ok(hwnd) = win.hwnd() {
            unsafe {
                let raw_hwnd = hwnd.0 as HWND;
                let style = GetWindowLongW(raw_hwnd, GWL_STYLE) as u32;
                let next = (style & !(WS_CAPTION | WS_THICKFRAME | WS_BORDER | WS_DLGFRAME))
                    | WS_POPUP
                    | WS_SYSMENU
                    | WS_MINIMIZEBOX
                    | WS_MAXIMIZEBOX
                    | WS_CLIPCHILDREN
                    | WS_CLIPSIBLINGS;
                SetWindowLongW(raw_hwnd, GWL_STYLE, next as i32);

                let ex_style = GetWindowLongW(raw_hwnd, GWL_EXSTYLE) as u32;
                let next_ex =
                    ex_style & !(WS_EX_WINDOWEDGE | WS_EX_CLIENTEDGE | WS_EX_DLGMODALFRAME);
                SetWindowLongW(raw_hwnd, GWL_EXSTYLE, next_ex as i32);

                SetWindowPos(
                    raw_hwnd,
                    std::ptr::null_mut(),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED,
                );
            }
        }
    }

    pub fn force_focus_window(win: &tauri::WebviewWindow) {
        if let Ok(hwnd) = win.hwnd() {
            unsafe {
                let raw_hwnd = hwnd.0 as HWND;
                if IsIconic(raw_hwnd) != 0 {
                    ShowWindow(raw_hwnd, SW_RESTORE);
                } else {
                    ShowWindow(raw_hwnd, SW_SHOW);
                }
                SetWindowPos(
                    raw_hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
                );
                let fg = GetForegroundWindow();
                let fg_tid = if !fg.is_null() {
                    GetWindowThreadProcessId(fg, std::ptr::null_mut())
                } else {
                    0
                };
                let cur_tid = GetCurrentThreadId();
                let attached =
                    fg_tid != 0 && fg_tid != cur_tid && AttachThreadInput(fg_tid, cur_tid, 1) != 0;
                BringWindowToTop(raw_hwnd);
                SetForegroundWindow(raw_hwnd);
                if attached {
                    AttachThreadInput(fg_tid, cur_tid, 0);
                }
            }
        }
    }

    fn is_pressed(vk: i32) -> bool {
        unsafe { (GetAsyncKeyState(vk) as u16 & 0x8000) != 0 }
    }

    fn make_key(vk: u16, key_up: bool) -> INPUT {
        let scan = unsafe { MapVirtualKeyW(vk as u32, 0) as u16 };
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: scan,
                    dwFlags: if key_up { KEYEVENTF_KEYUP } else { 0 },
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    fn send_inputs(inputs: &[INPUT]) {
        unsafe {
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                std::mem::size_of::<INPUT>() as i32,
            );
        }
    }

    fn open_clipboard_zero() -> bool {
        for _ in 0..8 {
            if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 {
                return true;
            }
            thread::sleep(Duration::from_millis(10));
        }
        false
    }

    fn try_get_clipboard_text() -> String {
        unsafe {
            if IsClipboardFormatAvailable(CF_UNICODETEXT) == 0 {
                return String::new();
            }
            if !open_clipboard_zero() {
                return String::new();
            }
            let out = (|| {
                let h = GetClipboardData(CF_UNICODETEXT);
                if h.is_null() {
                    return String::new();
                }
                let ptr = GlobalLock(h) as *const u16;
                if ptr.is_null() {
                    return String::new();
                }
                let mut len = 0usize;
                let max_units = GlobalSize(h) / 2;
                while len < max_units && *ptr.add(len) != 0 {
                    len += 1;
                }
                let slice = std::slice::from_raw_parts(ptr, len);
                let s = String::from_utf16_lossy(slice);
                GlobalUnlock(h);
                s
            })();
            CloseClipboard();
            out
        }
    }

    fn try_set_clipboard_text(text: &str) {
        if text.is_empty() {
            return;
        }
        unsafe {
            if !open_clipboard_zero() {
                return;
            }
            if EmptyClipboard() != 0 {
                let wide = to_wide(text);
                let bytes_len = wide.len() * 2;
                let h_global = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, bytes_len);
                if !h_global.is_null() {
                    let p_mem = GlobalLock(h_global) as *mut u16;
                    if !p_mem.is_null() {
                        std::ptr::copy_nonoverlapping(wide.as_ptr(), p_mem, wide.len());
                        GlobalUnlock(h_global);
                        if SetClipboardData(CF_UNICODETEXT, h_global).is_null() {
                            GlobalFree(h_global);
                        }
                    } else {
                        GlobalFree(h_global);
                    }
                }
            }
            CloseClipboard();
        }
    }

    pub fn read_clipboard_image_rgb() -> Result<RgbImage, String> {
        unsafe {
            let png_name = to_wide("PNG");
            let cf_png = RegisterClipboardFormatW(png_name.as_ptr());
            if open_clipboard_zero() {
                let res = (|| -> Option<RgbImage> {
                    if cf_png != 0 && IsClipboardFormatAvailable(cf_png) != 0 {
                        let h = GetClipboardData(cf_png);
                        if !h.is_null() {
                            let sz = GlobalSize(h);
                            let p = GlobalLock(h) as *const u8;
                            if !p.is_null() && sz > 8 {
                                let slice = std::slice::from_raw_parts(p, sz);
                                let img = image::load_from_memory(slice).ok().map(|i| i.to_rgb8());
                                GlobalUnlock(h);
                                if img.is_some() {
                                    return img;
                                }
                            }
                        }
                    }
                    let fmt = if IsClipboardFormatAvailable(CF_DIB) != 0 {
                        CF_DIB
                    } else if IsClipboardFormatAvailable(CF_DIBV5) != 0 {
                        CF_DIBV5
                    } else {
                        0
                    };
                    if fmt != 0 {
                        let h = GetClipboardData(fmt);
                        if !h.is_null() {
                            let dib_sz = GlobalSize(h);
                            let p = GlobalLock(h) as *const u8;
                            if !p.is_null() && dib_sz >= 40 {
                                let dib = std::slice::from_raw_parts(p, dib_sz);
                                let header_sz =
                                    i32::from_le_bytes([dib[0], dib[1], dib[2], dib[3]]) as usize;
                                let bpp = i16::from_le_bytes([dib[14], dib[15]]);
                                let comp = i32::from_le_bytes([dib[16], dib[17], dib[18], dib[19]]);
                                let clr_used =
                                    i32::from_le_bytes([dib[32], dib[33], dib[34], dib[35]]);
                                let palette_bytes = if clr_used > 0 {
                                    (clr_used as usize) * 4
                                } else if bpp <= 8 && bpp > 0 {
                                    (1usize << bpp) * 4
                                } else if comp == 3 && header_sz == 40 {
                                    12
                                } else {
                                    0
                                };
                                let mut pixel_off = 14 + header_sz + palette_bytes;
                                if pixel_off > 14 + dib_sz {
                                    pixel_off = 14 + header_sz;
                                }
                                let mut bmp = Vec::with_capacity(14 + dib_sz);
                                bmp.extend_from_slice(b"BM");
                                bmp.extend_from_slice(&((14 + dib_sz) as u32).to_le_bytes());
                                bmp.extend_from_slice(&0u32.to_le_bytes());
                                bmp.extend_from_slice(&(pixel_off as u32).to_le_bytes());
                                bmp.extend_from_slice(dib);
                                let img = image::load_from_memory(&bmp).ok().map(|i| i.to_rgb8());
                                GlobalUnlock(h);
                                if img.is_some() {
                                    return img;
                                }
                            }
                        }
                    }
                    None
                })();
                CloseClipboard();
                if let Some(img) = res {
                    return Ok(img);
                }
            }
        }
        Err("剪贴板里当前没有图片，请先截图（Win+Shift+S）或复制一张图片后再试。".to_string())
    }

    fn wait_modifiers_release(max_ms: u64) -> bool {
        let mods = [
            VK_MENU as i32,
            VK_LMENU as i32,
            VK_RMENU as i32,
            VK_SHIFT as i32,
            VK_LSHIFT as i32,
            VK_RSHIFT as i32,
            VK_LWIN as i32,
            VK_RWIN as i32,
            VK_CONTROL as i32,
            VK_LCONTROL as i32,
            VK_RCONTROL as i32,
        ];
        let mut waited = 0u64;
        while waited < max_ms {
            if !mods.iter().any(|&vk| is_pressed(vk)) {
                return true;
            }
            thread::sleep(Duration::from_millis(10));
            waited += 10;
        }
        false
    }

    fn send_safe_ctrl_c() {
        send_inputs(&[make_key(VK_LCONTROL, false)]);
        thread::sleep(Duration::from_millis(12));
        send_inputs(&[make_key(VK_C, false), make_key(VK_C, true)]);
        thread::sleep(Duration::from_millis(12));
        send_inputs(&[make_key(VK_LCONTROL, true)]);
    }

    fn wait_clipboard_change(seq_before: u32, max_ms: u64) -> bool {
        let start = std::time::Instant::now();
        while start.elapsed() < Duration::from_millis(max_ms) {
            if unsafe { GetClipboardSequenceNumber() } != seq_before {
                return true;
            }
            thread::sleep(Duration::from_millis(if start.elapsed().as_millis() < 50 { 3 } else { 10 }));
        }
        false
    }

    pub fn grab_selection_text() -> String {
        let fg_class = unsafe {
            let fg = GetForegroundWindow();
            if fg.is_null() {
                String::new()
            } else {
                let mut buf = [0u16; 128];
                let len = GetClassNameW(fg, buf.as_mut_ptr(), buf.len() as i32);
                if len > 0 {
                    String::from_utf16_lossy(&buf[..len as usize])
                } else {
                    String::new()
                }
            }
        };

        // Prevent Chrome/Edge from stealing focus to the menu bar when releasing Alt
        if is_pressed(VK_MENU as i32)
            || is_pressed(VK_LMENU as i32)
            || is_pressed(VK_RMENU as i32)
        {
            send_inputs(&[make_key(VK_MENU_MASK, false), make_key(VK_MENU_MASK, true)]);
        }


        if !wait_modifiers_release(1000) {
            return String::new();
        }

        let prev_text = try_get_clipboard_text();
        let had_text = !prev_text.is_empty();
        let seq_before = unsafe { GetClipboardSequenceNumber() };
        send_safe_ctrl_c();
        let mut changed = wait_clipboard_change(seq_before, 500);

        if !changed && fg_class.to_ascii_lowercase().starts_with("chrome_widgetwin") {
            send_inputs(&[make_key(VK_ESCAPE, false), make_key(VK_ESCAPE, true)]);
            thread::sleep(Duration::from_millis(28));
            send_safe_ctrl_c();
            changed = wait_clipboard_change(seq_before, 500);
        }

        let copied_seq = unsafe { GetClipboardSequenceNumber() };
        let selected = if changed {
            try_get_clipboard_text()
        } else {
            String::new()
        };

        if changed && had_text && selected != prev_text && unsafe { GetClipboardSequenceNumber() } == copied_seq {
            try_set_clipboard_text(&prev_text);
        }

        selected
    }

    // GetDIBits returns top-down BGRX. Canvas ImageData consumes straight RGBA.
    // Keep this one lossless frame both for the overlay and the subsequent OCR crop.
    fn screen_pixels(mut bgrx: Vec<u8>, w: u32, h: u32) -> Result<image::RgbaImage, String> {
        for pixel in bgrx.chunks_exact_mut(4) {
            pixel.swap(0, 2);
            pixel[3] = 255;
        }
        image::RgbaImage::from_raw(w, h, bgrx).ok_or_else(|| "构造截图图像失败".into())
    }

    #[test]
    fn preserves_small_color_details_and_ignores_reserved_byte() {
        let data = vec![10, 20, 30, 0, 255, 0, 1, 15, 0, 0, 0, 0, 255, 255, 255, 0];
        let pixels = screen_pixels(data, 2, 2).unwrap();
        assert_eq!(pixels.as_raw(), &[30,20,10,255, 1,0,255,255, 0,0,0,255, 255,255,255,255]);
    }

    pub fn capture_virtual_screen() -> Result<CapturedScreen, String> {
        unsafe {
            let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let w = GetSystemMetrics(SM_CXVIRTUALSCREEN);
            let h = GetSystemMetrics(SM_CYVIRTUALSCREEN);
            if w <= 0 || h <= 0 {
                return Err("获取屏幕尺寸失败".to_string());
            }

            let hdc_screen = GetDC(std::ptr::null_mut());
            if hdc_screen.is_null() {
                return Err("GetDC 失败".to_string());
            }
            let hdc_mem = CreateCompatibleDC(hdc_screen);
            let hbm = CreateCompatibleBitmap(hdc_screen, w, h);
            if hdc_mem.is_null() || hbm.is_null() {
                if !hbm.is_null() {
                    DeleteObject(hbm);
                }
                if !hdc_mem.is_null() {
                    DeleteDC(hdc_mem);
                }
                ReleaseDC(std::ptr::null_mut(), hdc_screen);
                return Err("创建屏幕截图缓冲区失败".to_string());
            }

            let old = SelectObject(hdc_mem, hbm);
            let copied = BitBlt(hdc_mem, 0, 0, w, h, hdc_screen, x, y, SRCCOPY);
            SelectObject(hdc_mem, old);

            let mut bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h, // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    biSizeImage: 0,
                    biXPelsPerMeter: 0,
                    biYPelsPerMeter: 0,
                    biClrUsed: 0,
                    biClrImportant: 0,
                },
                bmiColors: [std::mem::zeroed(); 1],
            };

            let mut bgra = vec![0u8; (w as usize) * (h as usize) * 4];
            let got = GetDIBits(
                hdc_mem,
                hbm,
                0,
                h as u32,
                bgra.as_mut_ptr() as *mut _,
                &mut bmi,
                DIB_RGB_COLORS,
            );

            DeleteObject(hbm);
            DeleteDC(hdc_mem);
            ReleaseDC(std::ptr::null_mut(), hdc_screen);

            if copied == 0 || got != h {
                return Err("读取屏幕像素失败".to_string());
            }
            let img = screen_pixels(bgra, w as u32, h as u32)?;
            Ok(CapturedScreen {
                x,
                y,
                width: w,
                height: h,
                image: img,
            })
        }
    }


    fn hwnd_is_system_flyout(hwnd: HWND) -> bool {
        if hwnd.is_null() {
            return false;
        }
        unsafe {
            let mut cls_buf = [0u16; 128];
            let cls_len = GetClassNameW(hwnd, cls_buf.as_mut_ptr(), cls_buf.len() as i32);
            let cls = if cls_len > 0 {
                String::from_utf16_lossy(&cls_buf[..cls_len as usize])
            } else {
                String::new()
            };

            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            let mut proc_name = String::new();
            if pid != 0 {
                let hproc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
                if !hproc.is_null() {
                    let mut path_buf = [0u16; 512];
                    let mut size = path_buf.len() as u32;
                    if QueryFullProcessImageNameW(hproc, 0, path_buf.as_mut_ptr(), &mut size) != 0
                        && size > 0
                    {
                        let full = String::from_utf16_lossy(&path_buf[..size as usize]);
                        if let Some(base) = full.rsplit(['\\', '/']).next() {
                            proc_name = base.to_string();
                        }
                    }
                    CloseHandle(hproc);
                }
            }

            super::is_system_flyout_process_or_class(&proc_name, &cls)
        }
    }

    pub fn is_foreground_system_flyout() -> bool {
        hwnd_is_system_flyout(unsafe { GetForegroundWindow() })
    }

    pub fn is_point_over_system_flyout(x: i32, y: i32) -> bool {
        hwnd_is_system_flyout(unsafe { WindowFromPoint(POINT { x, y }) })
    }

    pub fn spawn_outside_click_watcher<F>(
        raw_hwnd: isize,
        stop_flag: Arc<AtomicBool>,
        on_outside_click: F,
    ) where
        F: FnOnce() + Send + 'static,
    {
        thread::spawn(move || {
            let hwnd = raw_hwnd as HWND;
            let mut prev_down = is_pressed(VK_LBUTTON as i32) || is_pressed(VK_RBUTTON as i32);
            while !stop_flag.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(45));
                if stop_flag.load(Ordering::Relaxed) {
                    return;
                }
                let now_down = is_pressed(VK_LBUTTON as i32) || is_pressed(VK_RBUTTON as i32);
                if now_down && !prev_down {
                    let mut pt = POINT { x: 0, y: 0 };
                    let mut rc = RECT {
                        left: 0,
                        top: 0,
                        right: 0,
                        bottom: 0,
                    };
                    let ok = unsafe { GetCursorPos(&mut pt) != 0 && GetWindowRect(hwnd, &mut rc) != 0 };
                    if ok {
                        let inside = pt.x >= rc.left - 4
                            && pt.x <= rc.right + 4
                            && pt.y >= rc.top - 4
                            && pt.y <= rc.bottom + 4;
                        if !inside {
                            if is_point_over_system_flyout(pt.x, pt.y)
                                || is_foreground_system_flyout()
                            {
                                prev_down = now_down;
                                continue;
                            }
                            on_outside_click();
                            return;
                        }
                    }
                }
                prev_down = now_down;
            }
        });
    }

    const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const APPROVED_SUBKEY: &str =
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

    fn reg_get_string(subkey: &str, name: &str) -> Option<String> {
        unsafe {
            let mut hkey: HKEY = std::ptr::null_mut();
            let sub_w = to_wide(subkey);
            if RegOpenKeyExW(HKEY_CURRENT_USER, sub_w.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
                return None;
            }
            let name_w = to_wide(name);
            let mut data_type: u32 = 0;
            let mut size: u32 = 0;
            let res = RegQueryValueExW(
                hkey,
                name_w.as_ptr(),
                std::ptr::null_mut(),
                &mut data_type,
                std::ptr::null_mut(),
                &mut size,
            );
            let out = if res == 0 && data_type == REG_SZ && size > 0 {
                let mut buf = vec![0u16; (size as usize + 1) / 2];
                if RegQueryValueExW(
                    hkey,
                    name_w.as_ptr(),
                    std::ptr::null_mut(),
                    &mut data_type,
                    buf.as_mut_ptr() as *mut u8,
                    &mut size,
                ) == 0
                {
                    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                    Some(String::from_utf16_lossy(&buf[..len]))
                } else {
                    None
                }
            } else {
                None
            };
            RegCloseKey(hkey);
            out
        }
    }

    fn reg_set_string(subkey: &str, name: &str, value: &str) -> Result<(), String> {
        unsafe {
            let mut hkey: HKEY = std::ptr::null_mut();
            let sub_w = to_wide(subkey);
            let code = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                sub_w.as_ptr(),
                0,
                std::ptr::null_mut(),
                0,
                KEY_WRITE,
                std::ptr::null_mut(),
                &mut hkey,
                std::ptr::null_mut(),
            );
            if code != 0 {
                return Err(format!("打开注册表失败 (code {})", code));
            }
            let name_w = to_wide(name);
            let val_w = to_wide(value);
            let set_code = RegSetValueExW(
                hkey,
                name_w.as_ptr(),
                0,
                REG_SZ,
                val_w.as_ptr() as *const u8,
                (val_w.len() * 2) as u32,
            );
            RegCloseKey(hkey);
            if set_code != 0 {
                return Err(format!("写入注册表失败 (code {})", set_code));
            }
            Ok(())
        }
    }

    fn reg_delete_value(subkey: &str, name: &str) {
        unsafe {
            let mut hkey: HKEY = std::ptr::null_mut();
            let sub_w = to_wide(subkey);
            if RegOpenKeyExW(HKEY_CURRENT_USER, sub_w.as_ptr(), 0, KEY_WRITE, &mut hkey) == 0 {
                let name_w = to_wide(name);
                RegDeleteValueW(hkey, name_w.as_ptr());
                RegCloseKey(hkey);
            }
        }
    }

    fn is_disabled_by_task_manager(name: &str) -> bool {
        unsafe {
            let mut hkey: HKEY = std::ptr::null_mut();
            let sub_w = to_wide(APPROVED_SUBKEY);
            if RegOpenKeyExW(HKEY_CURRENT_USER, sub_w.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
                return false;
            }
            let name_w = to_wide(name);
            let mut data_type: u32 = 0;
            let mut buf = [0u8; 16];
            let mut size = buf.len() as u32;
            let ok = RegQueryValueExW(
                hkey,
                name_w.as_ptr(),
                std::ptr::null_mut(),
                &mut data_type,
                buf.as_mut_ptr(),
                &mut size,
            ) == 0;
            RegCloseKey(hkey);
            ok && data_type == REG_BINARY && size >= 1 && (buf[0] & 0x01) == 0x01
        }
    }

    fn current_autostart_cmd() -> String {
        let exe = std::env::current_exe().unwrap_or_default();
        format!("\"{}\" --autostart", exe.display())
    }

    pub fn get_autostart_status() -> AutoStartStatus {
        let val = reg_get_string(RUN_SUBKEY, "PopTrans");
        AutoStartStatus {
            enabled: val.is_some(),
            disabled_by_system: is_disabled_by_task_manager("PopTrans"),
        }
    }

    pub fn set_autostart(enable: bool) -> Result<AutoStartStatus, String> {
        reg_delete_value(RUN_SUBKEY, "WinBob");
        if enable {
            reg_set_string(RUN_SUBKEY, "PopTrans", &current_autostart_cmd())?;
            Ok(AutoStartStatus {
                enabled: true,
                disabled_by_system: is_disabled_by_task_manager("PopTrans"),
            })
        } else {
            reg_delete_value(RUN_SUBKEY, "PopTrans");
            Ok(AutoStartStatus {
                enabled: false,
                disabled_by_system: false,
            })
        }
    }

    pub fn reconcile_autostart(config_flag: Option<bool>) -> AutoStartStatus {
        let existing_winbob = reg_get_string(RUN_SUBKEY, "WinBob");
        let existing_pop = reg_get_string(RUN_SUBKEY, "PopTrans");
        let desired = current_autostart_cmd();

        if existing_winbob.is_some() {
            reg_delete_value(RUN_SUBKEY, "WinBob");
            if existing_pop.is_none() {
                let _ = reg_set_string(RUN_SUBKEY, "PopTrans", &desired);
            }
        } else if let Some(ref cur) = existing_pop {
            if cur != &desired && config_flag != Some(false) {
                let _ = reg_set_string(RUN_SUBKEY, "PopTrans", &desired);
            }
        } else if config_flag == Some(true) {
            let _ = reg_set_string(RUN_SUBKEY, "PopTrans", &desired);
        }

        get_autostart_status()
    }

    fn reg_get_string_root(root: HKEY, subkey: &str, name: &str) -> Option<String> {
        unsafe {
            let mut hkey: HKEY = std::ptr::null_mut();
            let sub_w = to_wide(subkey);
            if RegOpenKeyExW(root, sub_w.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
                return None;
            }
            let name_w = to_wide(name);
            let mut data_type: u32 = 0;
            let mut size: u32 = 0;
            if RegQueryValueExW(
                hkey,
                name_w.as_ptr(),
                std::ptr::null_mut(),
                &mut data_type,
                std::ptr::null_mut(),
                &mut size,
            ) != 0
                || data_type != REG_SZ
                || size < 2
            {
                RegCloseKey(hkey);
                return None;
            }
            let mut buf = vec![0u16; (size as usize) / 2];
            let res = RegQueryValueExW(
                hkey,
                name_w.as_ptr(),
                std::ptr::null_mut(),
                &mut data_type,
                buf.as_mut_ptr() as *mut u8,
                &mut size,
            );
            RegCloseKey(hkey);
            if res != 0 {
                return None;
            }
            while buf.last() == Some(&0) {
                buf.pop();
            }
            Some(String::from_utf16_lossy(&buf))
        }
    }

    pub fn is_webview2_installed() -> bool {
        if let Some(val) = std::env::var_os("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER") {
            if !val.is_empty() {
                return true;
            }
        }
        let keys = [
            (
                HKEY_LOCAL_MACHINE,
                r"SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
            ),
            (
                HKEY_LOCAL_MACHINE,
                r"SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
            ),
            (
                HKEY_CURRENT_USER,
                r"Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
            ),
        ];
        for (root, subkey) in keys {
            if let Some(ver) = reg_get_string_root(root, subkey, "pv") {
                let v = ver.trim();
                if !v.is_empty() && v != "0.0.0.0" {
                    return true;
                }
            }
        }
        false
    }

    pub fn show_fatal_error_dialog(title: &str, message: &str, offer_webview2_download: bool) {
        let title_w = to_wide(title);
        let msg_w = to_wide(message);
        unsafe {
            if offer_webview2_download {
                let res = MessageBoxW(
                    std::ptr::null_mut(),
                    msg_w.as_ptr(),
                    title_w.as_ptr(),
                    MB_YESNO | MB_ICONWARNING,
                );
                if res == IDYES {
                    use std::os::windows::process::CommandExt;
                    let _ = std::process::Command::new("cmd")
                        .args([
                            "/c",
                            "start",
                            "",
                            "https://go.microsoft.com/fwlink/p/?LinkId=2124703",
                        ])
                        .creation_flags(0x08000000)
                        .spawn();
                }
            } else {
                MessageBoxW(
                    std::ptr::null_mut(),
                    msg_w.as_ptr(),
                    title_w.as_ptr(),
                    MB_OK | MB_ICONERROR,
                );
            }
        }
    }

    pub fn is_running_in_temp_archive_dir() -> bool {
        let exe = std::env::current_exe()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase();
        if exe.is_empty() {
            return false;
        }
        [
            "\\temp\\temp",
            "\\rar$",
            "\\7zo",
            "\\wz",
            ".zip\\",
            ".rar\\",
        ]
        .iter()
        .any(|pat| exe.contains(pat))
    }

    pub fn find_bundled_webview2_bootstrapper() -> Option<std::path::PathBuf> {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))?;
        for name in ["MicrosoftEdgeWebview2Setup.exe", "WebView2Setup.exe"] {
            let p = exe_dir.join(name);
            if p.is_file() {
                return Some(p);
            }
        }
        None
    }

    pub fn install_or_repair_webview2_and_relaunch(proxy_url: &str) -> Result<bool, String> {
        const WEBVIEW2_BOOTSTRAPPER_URL: &str =
            "https://go.microsoft.com/fwlink/p/?LinkId=2124703";

        let setup_exe = if let Some(bundled) = find_bundled_webview2_bootstrapper() {
            bundled
        } else {
            let dest = std::env::temp_dir().join("PopTrans-WebView2Setup.exe");
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| format!("初始化下载运行时失败: {}", e))?;
            let bytes = rt.block_on(async {
                let client =
                    crate::translators::build_http_client(proxy_url, Duration::from_secs(60))?;
                let resp = client
                    .get(WEBVIEW2_BOOTSTRAPPER_URL)
                    .header("User-Agent", "PopTrans-Installer/1.0")
                    .send()
                    .await
                    .map_err(|e| format!("下载 WebView2 引导器失败: {}", e))?;
                if !resp.status().is_success() {
                    return Err(format!(
                        "下载 WebView2 引导器失败 (HTTP {})",
                        resp.status().as_u16()
                    ));
                }
                resp.bytes()
                    .await
                    .map_err(|e| format!("读取 WebView2 引导器数据失败: {}", e))
            })?;
            if bytes.len() < 200_000 || !bytes.starts_with(b"MZ") {
                return Err("下载的 WebView2 引导器文件无效或被网络拦截".to_string());
            }
            std::fs::write(&dest, &bytes)
                .map_err(|e| format!("保存 WebView2 引导器失败: {}", e))?;
            dest
        };

        let status = std::process::Command::new(&setup_exe)
            .args(["/silent", "/install"])
            .status()
            .map_err(|e| format!("启动 WebView2 安装器失败: {}", e))?;

        if is_webview2_installed() {
            let cur_exe = std::env::current_exe()
                .map_err(|e| format!("定位当前程序失败: {}", e))?;
            let cur_dir = cur_exe
                .parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| std::path::PathBuf::from("."));
            let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
            let _ = std::process::Command::new(&cur_exe)
                .args(args)
                .current_dir(cur_dir)
                .spawn();
            return Ok(true);
        }

        Err(format!(
            "安装器已退出（code {:?}），但尚未检测到 WebView2 运行时",
            status.code()
        ))
    }

    pub fn prompt_and_repair_webview2(title: &str, message: &str, proxy_url: &str) -> bool {
        let title_w = to_wide(title);
        let msg_w = to_wide(message);
        let res = unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                msg_w.as_ptr(),
                title_w.as_ptr(),
                MB_YESNO | MB_ICONWARNING,
            )
        };
        if res != IDYES {
            return false;
        }
        match install_or_repair_webview2_and_relaunch(proxy_url) {
            Ok(true) => true,
            Ok(false) => false,
            Err(err_msg) => {
                let err_title = to_wide("WebView2 自动安装/修复未完成");
                let err_body = to_wide(&format!(
                    "{}\n\n是否立即在浏览器中打开微软官方 WebView2 下载页面手动安装？",
                    err_msg
                ));
                let open_res = unsafe {
                    MessageBoxW(
                        std::ptr::null_mut(),
                        err_body.as_ptr(),
                        err_title.as_ptr(),
                        MB_YESNO | MB_ICONERROR,
                    )
                };
                if open_res == IDYES {
                    use std::os::windows::process::CommandExt;
                    let _ = std::process::Command::new("cmd")
                        .args([
                            "/c",
                            "start",
                            "",
                            "https://go.microsoft.com/fwlink/p/?LinkId=2124703",
                        ])
                        .creation_flags(0x08000000)
                        .spawn();
                }
                false
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::{AutoStartStatus, CapturedScreen};
    use arboard::{Clipboard, ImageData};
    use image::RgbImage;
    use std::path::Path;
    use std::process::Command;
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" { fn CGPreflightScreenCaptureAccess() -> bool; }

    pub fn strip_windows_frame_border(_win: &tauri::WebviewWindow) {}
    pub fn force_focus_window(_win: &tauri::WebviewWindow) {}

    pub fn read_clipboard_image_rgb() -> Result<RgbImage, String> {
        let mut cb = Clipboard::new().map_err(|e| format!("访问剪贴板失败: {}", e))?;
        let data: ImageData = cb
            .get_image()
            .map_err(|_| "剪贴板里当前没有图片，请先截图或复制一张图片后再试。".to_string())?;
        let w = data.width as u32;
        let h = data.height as u32;
        let mut rgb = Vec::with_capacity((w as usize) * (h as usize) * 3);
        for chunk in data.bytes.chunks_exact(4) {
            rgb.push(chunk[0]);
            rgb.push(chunk[1]);
            rgb.push(chunk[2]);
        }
        RgbImage::from_raw(w, h, rgb).ok_or_else(|| "转换剪贴板图片失败".to_string())
    }

    pub fn grab_selection_text() -> Result<String, String> {
        // Snapshot every pasteboard item and representation before sending Cmd+C.
        // No sentinel: a denied keystroke or absent selection leaves the clipboard alone.
        let script = r#"
ObjC.import('AppKit');
function run() {
    const pb = $.NSPasteboard.generalPasteboard;
    const before = pb.changeCount;
    const items = pb.pasteboardItems;
    const saved = $.NSMutableArray.alloc.init;
    for (let i = 0; i < items.count; i++) {
        const item = items.objectAtIndex(i);
        const copy = $.NSPasteboardItem.alloc.init;
        const types = item.types;
        for (let j = 0; j < types.count; j++) {
            const type = types.objectAtIndex(j);
            const data = item.dataForType(type);
            if (!data || !copy.setDataForType(data, type)) throw Error("无法备份剪贴板");
        }
        saved.addObject(copy);
    }
    if (pb.changeCount !== before) return "";
    delay(0.06);
    if (pb.changeCount !== before) return "";
    Application("System Events").keystroke("c", {using: "command down"});
    for (let i = 0; i < 50 && pb.changeCount === before; i++) delay(0.01);
    const copied = pb.changeCount;
    if (copied === before) return "";
    const text = ObjC.unwrap(pb.stringForType($.NSPasteboardTypeString)) || "";
    if (pb.changeCount === copied) {
        pb.clearContents;
        if (saved.count && !pb.writeObjects(saved)) throw Error("无法恢复剪贴板");
    }
    return text;
}
"#;
        let out = Command::new("osascript").args(["-l", "JavaScript", "-e", script])
            .output().map_err(|e| format!("无法运行划词工具：{e}"))?;
        if !out.status.success() {
            return Err(format!("划词失败，请检查辅助功能与自动化权限。{}", String::from_utf8_lossy(&out.stderr).trim()));
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    }

    pub fn capture_virtual_screen() -> Result<CapturedScreen, String> {
        Err("macOS 使用系统原生 screencapture 交互式截图".to_string())
    }

    pub fn capture_interactive_snip_macos(tmp_png: &Path) -> Result<Option<RgbImage>, String> {
        let _ = std::fs::remove_file(tmp_png);
        let status = Command::new("screencapture")
            .arg("-i")
            .arg("-x")
            .arg(tmp_png)
            .status()
            .map_err(|e| format!("启动 screencapture 失败: {}", e))?;
        if !status.success() || !tmp_png.exists() {
            if !unsafe { CGPreflightScreenCaptureAccess() } {
                return Err("请在系统设置 → 隐私与安全性 → 屏幕录制中允许 PopTrans 后重试".into());
            }
            return Ok(None);
        }
        let dyn_img =
            image::open(tmp_png).map_err(|e| format!("读取截图失败: {}", e))?;
        let _ = std::fs::remove_file(tmp_png);
        Ok(Some(dyn_img.to_rgb8()))
    }


    pub fn spawn_outside_click_watcher<F>(
        _raw_hwnd: isize,
        _stop_flag: Arc<AtomicBool>,
        _on_outside_click: F,
    ) where
        F: FnOnce() + Send + 'static,
    {
    }

    pub fn get_autostart_status() -> AutoStartStatus {
        AutoStartStatus {
            enabled: false,
            disabled_by_system: false,
        }
    }

    pub fn set_autostart(_enable: bool) -> Result<AutoStartStatus, String> {
        Ok(AutoStartStatus {
            enabled: false,
            disabled_by_system: false,
        })
    }

    pub fn reconcile_autostart(_config_flag: Option<bool>) -> AutoStartStatus {
        get_autostart_status()
    }

    pub fn is_foreground_system_flyout() -> bool {
        false
    }

    pub fn is_webview2_installed() -> bool {
        true
    }

    pub fn show_fatal_error_dialog(_title: &str, message: &str, _offer_webview2_download: bool) {
        eprintln!("[PopTrans] {}", message);
    }

    pub fn is_running_in_temp_archive_dir() -> bool {
        false
    }

    pub fn prompt_and_repair_webview2(_title: &str, _message: &str, _proxy_url: &str) -> bool {
        false
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
mod imp {
    use super::{AutoStartStatus, CapturedScreen};
    use image::RgbImage;
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;

    pub fn strip_windows_frame_border(_win: &tauri::WebviewWindow) {}
    pub fn force_focus_window(_win: &tauri::WebviewWindow) {}
    pub fn read_clipboard_image_rgb() -> Result<RgbImage, String> {
        Err("当前平台不支持直接读取剪贴板图片".to_string())
    }
    pub fn grab_selection_text() -> String {
        String::new()
    }
    pub fn capture_virtual_screen() -> Result<CapturedScreen, String> {
        Err("当前平台不支持截图".to_string())
    }
    pub fn spawn_outside_click_watcher<F>(
        _raw_hwnd: isize,
        _stop_flag: Arc<AtomicBool>,
        _on_outside_click: F,
    ) where
        F: FnOnce() + Send + 'static,
    {
    }
    pub fn get_autostart_status() -> AutoStartStatus {
        AutoStartStatus {
            enabled: false,
            disabled_by_system: false,
        }
    }
    pub fn set_autostart(_enable: bool) -> Result<AutoStartStatus, String> {
        Ok(get_autostart_status())
    }
    pub fn reconcile_autostart(_config_flag: Option<bool>) -> AutoStartStatus {
        get_autostart_status()
    }

    pub fn is_foreground_system_flyout() -> bool {
        false
    }

    pub fn is_webview2_installed() -> bool {
        true
    }

    pub fn show_fatal_error_dialog(_title: &str, message: &str, _offer_webview2_download: bool) {
        eprintln!("[PopTrans] {}", message);
    }

    pub fn is_running_in_temp_archive_dir() -> bool {
        false
    }

    pub fn prompt_and_repair_webview2(_title: &str, _message: &str, _proxy_url: &str) -> bool {
        false
    }
}

pub use imp::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_windows_clipboard_and_ime_flyouts() {
        assert!(is_system_flyout_process_or_class("TextInputHost.exe", "ApplicationFrameWindow"));
        assert!(is_system_flyout_process_or_class("ctfmon.exe", "Whatever"));
        assert!(is_system_flyout_process_or_class("unknown.exe", "Windows.UI.Core.CoreWindow"));
        assert!(is_system_flyout_process_or_class("sogou.exe", "SogouCandidateWnd"));
        assert!(!is_system_flyout_process_or_class("chrome.exe", "Chrome_WidgetWin_1"));
    }
}
