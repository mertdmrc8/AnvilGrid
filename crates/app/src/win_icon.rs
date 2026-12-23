//! Windows uygulama / görev çubuğu / başlık çubuğu simgesini kalıcı ve kesintisiz bağlayan yardımcı.
//!
//! 1. `SetCurrentProcessExplicitAppUserModelID("mertdmrc8.AnvilGrid")` ile görev çubuğu simgesi
//!    asla genel boş beyaz Windows simgesine düşmez.
//! 2. Pencere göründükten sonra PE içine gömülü çok-çözünürlüklü `1 ICON` kaynağını (16×16 `ICON_SMALL`
//!    ve 48×48 `ICON_BIG`) doğrudan `WM_SETICON` ile HWND'ye uygular (yedek: `anvilgrid.ico`).

#[cfg(windows)]
mod imp {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::sync::atomic::{AtomicBool, Ordering};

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

    #[link(name = "shell32")]
    extern "system" {
        fn SetCurrentProcessExplicitAppUserModelID(app_id: *const u16) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(lp_module_name: *const u16) -> Hinstance;
    }

    #[link(name = "user32")]
    extern "system" {
        fn EnumWindows(
            lp_enum_func: unsafe extern "system" fn(Hwnd, Lparam) -> i32,
            lparam: Lparam,
        ) -> i32;
        fn GetWindowThreadProcessId(hwnd: Hwnd, lpdw_process_id: *mut u32) -> u32;
        fn IsWindowVisible(hwnd: Hwnd) -> i32;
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

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    pub fn init_aumid() {
        let wide = to_wide("mertdmrc8.AnvilGrid");
        unsafe {
            let _ = SetCurrentProcessExplicitAppUserModelID(wide.as_ptr());
        }
    }

    struct FindState {
        pid: u32,
        hwnd: Hwnd,
    }

    unsafe extern "system" fn enum_proc(hwnd: Hwnd, lparam: Lparam) -> i32 {
        let st = &mut *(lparam as *mut FindState);
        let mut wpid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut wpid);
        if wpid == st.pid && IsWindowVisible(hwnd) != 0 {
            st.hwnd = hwnd;
            return 0;
        }
        1
    }

    pub fn ensure_applied() {
        if ICON_APPLIED.load(Ordering::Relaxed) {
            return;
        }
        let mut st = FindState {
            pid: std::process::id(),
            hwnd: 0,
        };
        unsafe {
            EnumWindows(enum_proc, (&mut st as *mut FindState) as Lparam);
        }
        if st.hwnd == 0 {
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
                SendMessageW(st.hwnd, WM_SETICON, ICON_SMALL, h_small);
            }
            if h_big != 0 {
                SendMessageW(st.hwnd, WM_SETICON, ICON_BIG, h_big);
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn init_aumid() {}
    pub fn ensure_applied() {}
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
