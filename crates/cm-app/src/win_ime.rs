//! Windows Win32 IME subclass for GPUI 0.2.2.
//!
//! Fixes two GPUI 0.2.2 Windows IME limitations without forking GPUI:
//! 1. `WM_KEYDOWN` with `VK_PROCESSKEY (0xE5)`: GPUI 0.2.2 calls `ImmGetVirtualKey` and
//!    drops the message without calling `TranslateMessage` when TSF Chinese IMEs return
//!    `0xE5` or `0` (notably shifted Chinese punctuation like `“`/`”`, `……`, `——`, `《》`).
//!    Forwarding `VK_PROCESSKEY` straight to `TranslateMessage` restores native Win32 IME
//!    delivery while leaving normal shortcuts and English keys completely untouched.
//! 2. `WM_IME_ENDCOMPOSITION` & `WM_UNICHAR`: cleans up any orphaned preedit composition if
//!    an IME closes without sending `WM_IME_COMPOSITION(0, 0)`, and forwards `WM_UNICHAR`
//!    code points as UTF-16 `WM_CHAR` messages.

#[cfg(target_os = "windows")]
mod windows_impl {
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

    const GWLP_WNDPROC: i32 = -4;
    const WM_NCDESTROY: u32 = 0x0082;
    const WM_ENTERSIZEMOVE: u32 = 0x0231;
    const WM_EXITSIZEMOVE: u32 = 0x0232;
    const WM_KEYDOWN: u32 = 0x0100;
    const WM_CHAR: u32 = 0x0102;
    const WM_UNICHAR: u32 = 0x0109;
    const WM_IME_ENDCOMPOSITION: u32 = 0x010E;
    const WM_IME_COMPOSITION: u32 = 0x010F;

    const VK_PROCESSKEY: usize = 0x00E5;
    const UNICODE_NOCHAR: usize = 0xFFFF;
    const GCS_COMPSTR: isize = 0x0008;
    const GCS_RESULTSTR: isize = 0x0800;

    static SUBCLASSED_HWND: AtomicIsize = AtomicIsize::new(0);
    static ORIGINAL_WNDPROC: AtomicIsize = AtomicIsize::new(0);
    static HAS_IME_COMPSTR: AtomicBool = AtomicBool::new(false);
    static WINDOW_SIZING: AtomicBool = AtomicBool::new(false);

    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    struct Msg {
        hwnd: isize,
        message: u32,
        wparam: usize,
        lparam: isize,
        time: u32,
        pt: Point,
    }

    type EnumWindowsProc = unsafe extern "system" fn(isize, isize) -> i32;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn EnumThreadWindows(thread_id: u32, callback: EnumWindowsProc, lparam: isize) -> i32;
        fn GetClassNameW(hwnd: isize, buf: *mut u16, max_count: i32) -> i32;
        fn GetParent(hwnd: isize) -> isize;
        fn GetMessageTime() -> u32;
        fn GetMessagePos() -> u32;
        fn TranslateMessage(msg: *const Msg) -> i32;
        fn SetWindowLongPtrW(hwnd: isize, index: i32, new_long: isize) -> isize;
        fn CallWindowProcW(
            prev: isize,
            hwnd: isize,
            msg: u32,
            wparam: usize,
            lparam: isize,
        ) -> isize;
        fn DefWindowProcW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
        fn InvalidateRect(hwnd: isize, rect: *const u8, erase: i32) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThreadId() -> u32;
    }

    unsafe extern "system" fn find_gpui_window_proc(hwnd: isize, lparam: isize) -> i32 {
        unsafe {
            if GetParent(hwnd) != 0 {
                return 1;
            }
            let mut class_buf = [0u16; 64];
            let len = GetClassNameW(hwnd, class_buf.as_mut_ptr(), class_buf.len() as i32);
            if len > 0 {
                let class_name = String::from_utf16_lossy(&class_buf[..len as usize]);
                if class_name == "Zed::Window" {
                    *(lparam as *mut isize) = hwnd;
                    return 0;
                }
            }
            1
        }
    }

    unsafe extern "system" fn ime_wndproc(
        hwnd: isize,
        msg: u32,
        wparam: usize,
        lparam: isize,
    ) -> isize {
        let orig = ORIGINAL_WNDPROC.load(Ordering::Acquire);
        let call_orig = |m: u32, wp: usize, lp: isize| -> isize {
            unsafe {
                if orig != 0 {
                    CallWindowProcW(orig, hwnd, m, wp, lp)
                } else {
                    DefWindowProcW(hwnd, m, wp, lp)
                }
            }
        };

        if is_ime_process_keydown(msg, wparam) {
            unsafe {
                let pos = GetMessagePos();
                let native_msg = Msg {
                    hwnd,
                    message: WM_KEYDOWN,
                    wparam,
                    lparam,
                    time: GetMessageTime(),
                    pt: Point {
                        x: (pos & 0xFFFF) as i16 as i32,
                        y: ((pos >> 16) & 0xFFFF) as i16 as i32,
                    },
                };
                TranslateMessage(&native_msg);
            }
            return 0;
        }

        if let Some(is_sizing) = window_sizing_after_message(msg) {
            WINDOW_SIZING.store(is_sizing, Ordering::Release);
        }

        match msg {
            WM_ENTERSIZEMOVE => {
                call_orig(msg, wparam, lparam)
            }
            WM_EXITSIZEMOVE => {
                let res = call_orig(msg, wparam, lparam);
                unsafe {
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
                res
            }
            WM_IME_COMPOSITION => {
                if lparam == 0 || (lparam & GCS_RESULTSTR) != 0 {
                    HAS_IME_COMPSTR.store(false, Ordering::Relaxed);
                } else if (lparam & GCS_COMPSTR) != 0 {
                    HAS_IME_COMPSTR.store(true, Ordering::Relaxed);
                }
                call_orig(msg, wparam, lparam)
            }
            WM_IME_ENDCOMPOSITION => {
                let res = call_orig(msg, wparam, lparam);
                if HAS_IME_COMPSTR.swap(false, Ordering::Relaxed) {
                    let _ = call_orig(WM_IME_COMPOSITION, 0, 0);
                }
                res
            }
            WM_UNICHAR => {
                if wparam == UNICODE_NOCHAR {
                    return 1;
                }
                if let Some(units) = unichar_to_utf16_units(wparam) {
                    for unit in units {
                        let _ = call_orig(WM_CHAR, unit as usize, lparam);
                    }
                    return 0;
                }
                call_orig(msg, wparam, lparam)
            }
            WM_NCDESTROY => {
                let res = call_orig(msg, wparam, lparam);
                if SUBCLASSED_HWND.load(Ordering::Acquire) == hwnd {
                    SUBCLASSED_HWND.store(0, Ordering::Release);
                    ORIGINAL_WNDPROC.store(0, Ordering::Release);
                    HAS_IME_COMPSTR.store(false, Ordering::Relaxed);
                }
                res
            }
            _ => call_orig(msg, wparam, lparam),
        }
    }

    pub(super) fn is_ime_process_keydown(msg: u32, wparam: usize) -> bool {
        msg == WM_KEYDOWN && (wparam & 0xFFFF) == VK_PROCESSKEY
    }

    pub(super) fn window_sizing_after_message(msg: u32) -> Option<bool> {
        match msg {
            WM_ENTERSIZEMOVE => Some(true),
            WM_EXITSIZEMOVE | WM_NCDESTROY => Some(false),
            _ => None,
        }
    }

    pub(crate) fn is_window_sizing() -> bool {
        WINDOW_SIZING.load(Ordering::Acquire)
    }

    pub(super) fn unichar_to_utf16_units(wparam: usize) -> Option<Vec<u16>> {
        let cp = u32::try_from(wparam).ok()?;
        let ch = char::from_u32(cp)?;
        let mut buf = [0u16; 2];
        Some(ch.encode_utf16(&mut buf).to_vec())
    }

    pub(crate) fn install_on_current_window() {
        unsafe {
            let mut found: isize = 0;
            let tid = GetCurrentThreadId();
            EnumThreadWindows(
                tid,
                find_gpui_window_proc,
                &mut found as *mut isize as isize,
            );
            if found == 0 {
                return;
            }
            if SUBCLASSED_HWND.load(Ordering::Acquire) == found {
                return;
            }
            let proc_addr = ime_wndproc as *const () as isize;
            let prev = SetWindowLongPtrW(found, GWLP_WNDPROC, proc_addr);
            if prev != 0 && prev != proc_addr {
                ORIGINAL_WNDPROC.store(prev, Ordering::Release);
                SUBCLASSED_HWND.store(found, Ordering::Release);
            }
        }
    }
}

#[cfg(target_os = "windows")]
pub(crate) fn install_on_current_window() {
    windows_impl::install_on_current_window();
}

#[cfg(target_os = "windows")]
pub(crate) fn is_window_sizing() -> bool {
    windows_impl::is_window_sizing()
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn install_on_current_window() {}

#[cfg(not(target_os = "windows"))]
pub(crate) fn is_window_sizing() -> bool {
    false
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::windows_impl::{
        is_ime_process_keydown, unichar_to_utf16_units, window_sizing_after_message,
    };

    #[test]
    fn vk_processkey_keydown_is_intercepted_for_ime_translation() {
        assert!(is_ime_process_keydown(0x0100, 0x00E5));
        assert!(!is_ime_process_keydown(0x0100, 0x00DE)); // regular VK_OEM_7
        assert!(!is_ime_process_keydown(0x0101, 0x00E5)); // WM_KEYUP
    }

    #[test]
    fn unichar_converts_chinese_quotes_and_surrogates_to_utf16() {
        assert_eq!(unichar_to_utf16_units('“' as usize), Some(vec![0x201C]));
        assert_eq!(unichar_to_utf16_units('”' as usize), Some(vec![0x201D]));
        assert_eq!(
            unichar_to_utf16_units('🚀' as usize),
            Some(vec![0xD83D, 0xDE80])
        );
    }

    #[test]
    fn window_size_move_messages_toggle_sizing_state() {
        assert_eq!(window_sizing_after_message(0x0231), Some(true));
        assert_eq!(window_sizing_after_message(0x0232), Some(false));
        assert_eq!(window_sizing_after_message(0x0082), Some(false));
        assert_eq!(window_sizing_after_message(0x0100), None);
    }
}
