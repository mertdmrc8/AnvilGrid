//! Windows uygulama / görev çubuğu / başlık çubuğu simgesi ve DWM tema senkronizasyonu.
//!
//! 1. `SetCurrentProcessExplicitAppUserModelID("mertdmrc8.AnvilGrid")` ile görev çubuğu simgesi
//!    asla genel boş beyaz Windows simgesine düşmez.
//! 2. Pencere göründükten sonra PE içine gömülü çok-çözünürlüklü `1 ICON` kaynağını (16×16 `ICON_SMALL`
//!    ve 48×48 `ICON_BIG`) doğrudan `WM_SETICON` ile HWND'ye uygular (yedek: `anvilgrid.ico`).
//! 3. Windows 10/11 DWM (`DwmSetWindowAttribute`) ile üst Windows başlık çubuğunu (simge durumuna
//!    küçült / ekranı kapla / kapat) seçili AnvilGrid temasına anlık olarak uyarlar.

#[cfg(windows)]
mod imp {
    use std::ffi::{c_void, OsStr};
    use std::os::windows::ffi::OsStrExt;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

    type Hwnd = isize;
    type Hinstance = isize;
    type Hicon = isize;
    type Lparam = isize;
    type Wparam = usize;
    type Lresult = isize;

    const IMAGE_ICON: u32 = 1;
    const LR_DEFAULTSIZE: u32 = 0x0040;
    const LR_LOADFROMFILE: u32 = 0x0010;
    const WM_SETICON: u32 = 0x0080;
    const ICON_SMALL: Wparam = 0;
    const ICON_BIG: Wparam = 1;
    const GW_OWNER: u32 = 4;

    const DWMWA_USE_IMMERSIVE_DARK_MODE_OLD: u32 = 19;
    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
    const DWMWA_BORDER_COLOR: u32 = 34;
    const DWMWA_CAPTION_COLOR: u32 = 35;
    const DWMWA_TEXT_COLOR: u32 = 36;
    const DWMWCP_ROUND: i32 = 2;

    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_NOZORDER: u32 = 0x0004;
    const SWP_NOACTIVATE: u32 = 0x0010;
    const SWP_FRAMECHANGED: u32 = 0x0020;

    #[link(name = "shell32")]
    extern "system" {
        fn SetCurrentProcessExplicitAppUserModelID(app_id: *const u16) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(lp_module_name: *const u16) -> Hinstance;
        fn GetProcAddress(hmodule: Hinstance, lp_proc_name: *const u8) -> *const c_void;
    }

    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: Hwnd,
            dw_attribute: u32,
            pv_attribute: *const c_void,
            cb_attribute: u32,
        ) -> i32;
    }

    #[link(name = "user32")]
    extern "system" {
        fn EnumWindows(
            lp_enum_func: unsafe extern "system" fn(Hwnd, Lparam) -> i32,
            lparam: Lparam,
        ) -> i32;
        fn GetWindowThreadProcessId(hwnd: Hwnd, lpdw_process_id: *mut u32) -> u32;
        fn IsWindowVisible(hwnd: Hwnd) -> i32;
        fn GetWindow(hwnd: Hwnd, u_cmd: u32) -> Hwnd;
        fn SetWindowPos(
            hwnd: Hwnd,
            hwnd_insert_after: Hwnd,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            u_flags: u32,
        ) -> i32;
        fn LoadImageW(
            hinst: Hinstance,
            name: *const u16,
            img_type: u32,
            cx: i32,
            cy: i32,
            fu_load: u32,
        ) -> Hicon;
        fn SendMessageW(hwnd: Hwnd, msg: u32, wparam: Wparam, lparam: Lparam) -> Lresult;
    }

    static ICON_APPLIED: AtomicBool = AtomicBool::new(false);
    static LAST_TITLEBAR_SIG: AtomicU64 = AtomicU64::new(0);

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    #[inline]
    fn rgb_to_colorref(rgb: [u8; 3]) -> u32 {
        (rgb[0] as u32) | ((rgb[1] as u32) << 8) | ((rgb[2] as u32) << 16)
    }

    pub fn init_aumid() {
        unsafe {
            // Windows 10/11 Per-Monitor-V2 DPI farkındalığı (sıfır ek yük).
            let u32_w = to_wide("user32.dll");
            let u32_mod = GetModuleHandleW(u32_w.as_ptr());
            if u32_mod != 0 {
                let p = GetProcAddress(u32_mod, b"SetProcessDpiAwarenessContext\0".as_ptr());
                if !p.is_null() {
                    let f: unsafe extern "system" fn(isize) -> i32 = std::mem::transmute(p);
                    let _ = f(-4isize); // DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2
                }
            }
        }
        let wide = to_wide("mertdmrc8.AnvilGrid");
        unsafe {
            let _ = SetCurrentProcessExplicitAppUserModelID(wide.as_ptr());
        }
    }

    struct FindState {
        pid: u32,
        primary_hwnd: Hwnd,
        fallback_hwnd: Hwnd,
    }

    unsafe extern "system" fn enum_proc(hwnd: Hwnd, lparam: Lparam) -> i32 {
        let st = &mut *(lparam as *mut FindState);
        let mut wpid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut wpid);
        if wpid == st.pid && IsWindowVisible(hwnd) != 0 {
            if st.fallback_hwnd == 0 {
                st.fallback_hwnd = hwnd;
            }
            if GetWindow(hwnd, GW_OWNER) == 0 {
                st.primary_hwnd = hwnd;
                return 0;
            }
        }
        1
    }

    fn find_main_hwnd() -> Hwnd {
        let mut st = FindState {
            pid: std::process::id(),
            primary_hwnd: 0,
            fallback_hwnd: 0,
        };
        unsafe {
            EnumWindows(enum_proc, (&mut st as *mut FindState) as Lparam);
        }
        if st.primary_hwnd != 0 {
            st.primary_hwnd
        } else {
            st.fallback_hwnd
        }
    }

    pub fn ensure_applied() {
        if ICON_APPLIED.load(Ordering::Relaxed) {
            return;
        }
        let hwnd = find_main_hwnd();
        if hwnd == 0 {
            return;
        }
        ICON_APPLIED.store(true, Ordering::Relaxed);

        unsafe {
            let hinst = GetModuleHandleW(std::ptr::null());
            let mut h_small = LoadImageW(hinst, 1usize as *const u16, IMAGE_ICON, 16, 16, 0);
            let mut h_big =
                LoadImageW(hinst, 1usize as *const u16, IMAGE_ICON, 48, 48, LR_DEFAULTSIZE);

            // Yedek: uygulama klasöründeki `anvilgrid.ico` dosyasından doğrudan yükle
            if h_small == 0 || h_big == 0 {
                if let Ok(exe) = std::env::current_exe() {
                    if let Some(dir) = exe.parent() {
                        let ico = dir.join("anvilgrid.ico");
                        if ico.exists() {
                            let wpath = to_wide(&ico.to_string_lossy());
                            if h_small == 0 {
                                h_small = LoadImageW(
                                    0,
                                    wpath.as_ptr(),
                                    IMAGE_ICON,
                                    16,
                                    16,
                                    LR_LOADFROMFILE,
                                );
                            }
                            if h_big == 0 {
                                h_big = LoadImageW(
                                    0,
                                    wpath.as_ptr(),
                                    IMAGE_ICON,
                                    48,
                                    48,
                                    LR_LOADFROMFILE,
                                );
                            }
                        }
                    }
                }
            }

            if h_small != 0 {
                SendMessageW(hwnd, WM_SETICON, ICON_SMALL, h_small);
            }
            if h_big != 0 {
                SendMessageW(hwnd, WM_SETICON, ICON_BIG, h_big);
            }
        }
    }

    pub fn sync_titlebar_theme(
        caption_rgb: [u8; 3],
        text_rgb: [u8; 3],
        border_rgb: [u8; 3],
        dark_caption: bool,
    ) {
        let cap_ref = rgb_to_colorref(caption_rgb);
        let txt_ref = rgb_to_colorref(text_rgb);
        let brd_ref = rgb_to_colorref(border_rgb);
        let sig: u64 = (1u64 << 63)
            | ((dark_caption as u64) << 62)
            | ((cap_ref as u64) << 38)
            | ((txt_ref as u64) << 14)
            | ((brd_ref as u64) & 0x3FFF);
        if LAST_TITLEBAR_SIG.load(Ordering::Relaxed) == sig {
            return;
        }
        let hwnd = find_main_hwnd();
        if hwnd == 0 {
            return;
        }
        unsafe {
            let dark_val: i32 = if dark_caption { 1 } else { 0 };
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&dark_val as *const i32) as *const c_void,
                std::mem::size_of::<i32>() as u32,
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE_OLD,
                (&dark_val as *const i32) as *const c_void,
                std::mem::size_of::<i32>() as u32,
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_CAPTION_COLOR,
                (&cap_ref as *const u32) as *const c_void,
                std::mem::size_of::<u32>() as u32,
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_TEXT_COLOR,
                (&txt_ref as *const u32) as *const c_void,
                std::mem::size_of::<u32>() as u32,
            );
            let corner_round: i32 = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&corner_round as *const i32) as *const c_void,
                std::mem::size_of::<i32>() as u32,
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                (&brd_ref as *const u32) as *const c_void,
                std::mem::size_of::<u32>() as u32,
            );
            let _ = SetWindowPos(
                hwnd,
                0,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
        LAST_TITLEBAR_SIG.store(sig, Ordering::Relaxed);
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn init_aumid() {}
    pub fn ensure_applied() {}
    pub fn sync_titlebar_theme(_: [u8; 3], _: [u8; 3], _: [u8; 3], _: bool) {}
}

pub fn init_app_user_model_id() {
    if !cfg!(test) {
        imp::init_aumid();
    }
}

pub fn ensure_window_icon_applied() {
    if !cfg!(test) {
        imp::ensure_applied();
    }
}

pub fn sync_window_titlebar_theme(
    caption_rgb: [u8; 3],
    text_rgb: [u8; 3],
    border_rgb: [u8; 3],
    dark_caption: bool,
) {
    if !cfg!(test) {
        imp::sync_titlebar_theme(caption_rgb, text_rgb, border_rgb, dark_caption);
    }
}
