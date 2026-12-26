//! Windows Win32 IME, sizing, and touch-scroll subclass for GPUI 0.2.2.
//!
//! Fixes three GPUI 0.2.2 Windows platform limitations without forking GPUI:
//! 1. Preserves native TSF/IME processing for `VK_PROCESSKEY` and `VK_PACKET` key pairs,
//!    including paired Chinese smart quotes that GPUI 0.2.2 otherwise translates twice.
//! 2. Tracks `WM_ENTERSIZEMOVE` / `WM_EXITSIZEMOVE` and explicitly wakes GPUI on exit so
//!    terminal PTY resizes flush immediately even when no mouse move follows.
//! 3. Translates native Windows touch pan gestures (`WM_POINTER*` for `PT_TOUCH` only,
//!    plus `WM_GESTURE` `GID_PAN` fallback) into `WM_MOUSEWHEEL` / `WM_MOUSEHWHEEL` so
//!    touchscreens and remote tablet clients scroll terminals & panels naturally while
//!    leaving mouse/pen interactions and zero-touch idle performance completely untouched.

#[cfg(target_os = "windows")]
mod windows_impl {
    use std::{
        ffi::c_void,
        sync::{Mutex, OnceLock},
    };
    use std::sync::atomic::{AtomicBool, Ordering};

    const WM_NCDESTROY: u32 = 0x0082;
    const WM_QUERYENDSESSION: u32 = 0x0011;
    const WM_ENDSESSION: u32 = 0x0016;
    const WM_KILLFOCUS: u32 = 0x0008;
    const WM_KEYDOWN: u32 = 0x0100;
    const WM_KEYUP: u32 = 0x0101;
    const WM_CHAR: u32 = 0x0102;
    const WM_SYSKEYDOWN: u32 = 0x0104;
    const WM_UNICHAR: u32 = 0x0109;
    const WM_IME_ENDCOMPOSITION: u32 = 0x010E;
    const WM_IME_COMPOSITION: u32 = 0x010F;
    const WM_GESTURE: u32 = 0x0119;
    const WM_MOUSEMOVE: u32 = 0x0200;
    const WM_LBUTTONDOWN: u32 = 0x0201;
    const WM_LBUTTONUP: u32 = 0x0202;
    const WM_MOUSEWHEEL: u32 = 0x020A;
    const WM_MOUSEHWHEEL: u32 = 0x020E;
    const WM_ENTERSIZEMOVE: u32 = 0x0231;
    const WM_EXITSIZEMOVE: u32 = 0x0232;
    const WM_POINTERUPDATE: u32 = 0x0245;
    const WM_POINTERDOWN: u32 = 0x0246;
    const WM_POINTERUP: u32 = 0x0247;
    const WM_POINTERCAPTURECHANGED: u32 = 0x024C;
    const WM_IME_CHAR: u32 = 0x0286;

    const MK_LBUTTON: usize = 0x0001;
    const PT_TOUCH: u32 = 2;
    const GID_PAN: u32 = 4;
    const GF_BEGIN: u32 = 0x0000_0001;
    const GF_END: u32 = 0x0000_0004;
    const WHEEL_DELTA: i32 = 120;
    const TOUCH_PAN_THRESHOLD_PX: i32 = 8;
    const TOUCH_PIXELS_PER_WHEEL_NOTCH: i32 = 40;
    const TOUCH_MIN_WHEEL_STEP: i32 = 15;

    const VK_PROCESSKEY: usize = 0x00E5;
    const VK_PACKET: usize = 0x00E7;
    const UNICODE_NOCHAR: usize = 0xFFFF;
    const GCS_COMPSTR: isize = 0x0008;
    const GCS_RESULTSTR: isize = 0x0800;

    const SUBCLASS_ID: usize = 0x434c_4944;
    static SHUTDOWN_REQUESTED: AtomicBool = AtomicBool::new(false);
    static WINDOW_SIZING: AtomicBool = AtomicBool::new(false);
    static IME_LOG_ENABLED: OnceLock<bool> = OnceLock::new();
    static SIZING_EXIT_TX: OnceLock<Mutex<Option<async_channel::Sender<()>>>> = OnceLock::new();
    struct WindowState {
        has_ime_compstr: AtomicBool,
        touch: Mutex<TouchPanState>,
    }

    impl Default for WindowState {
        fn default() -> Self {
            Self {
                has_ime_compstr: AtomicBool::new(false),
                touch: Mutex::new(TouchPanState::new()),
            }
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(super) struct WheelDeltas {
        pub vertical: i16,
        pub horizontal: i16,
    }

    #[derive(Clone, Copy, Debug, Default)]
    pub(super) struct TouchPanState {
        active_pointer_id: Option<u32>,
        start_x: i32,
        start_y: i32,
        last_x: i32,
        last_y: i32,
        panning: bool,
        accum_x: i32,
        accum_y: i32,
        gesture_last: Option<(i32, i32)>,
    }

    impl TouchPanState {
        pub(super) const fn new() -> Self {
            Self {
                active_pointer_id: None,
                start_x: 0,
                start_y: 0,
                last_x: 0,
                last_y: 0,
                panning: false,
                accum_x: 0,
                accum_y: 0,
                gesture_last: None,
            }
        }

        pub(super) fn reset(&mut self) {
            *self = Self::new();
        }

        pub(super) fn pointer_down(&mut self, pointer_id: u32, x: i32, y: i32) {
            if self.active_pointer_id.is_some() {
                self.reset();
            }
            if self.active_pointer_id.is_none() {
                self.active_pointer_id = Some(pointer_id);
                self.start_x = x;
                self.start_y = y;
                self.last_x = x;
                self.last_y = y;
                self.panning = false;
                self.accum_x = 0;
                self.accum_y = 0;
                self.gesture_last = None;
            }
        }

        pub(super) fn pointer_update(&mut self, pointer_id: u32, x: i32, y: i32) -> WheelDeltas {
            if self.active_pointer_id != Some(pointer_id) {
                return WheelDeltas {
                    vertical: 0,
                    horizontal: 0,
                };
            }
            let (dx, dy) = if !self.panning {
                let total_x = x.saturating_sub(self.start_x);
                let total_y = y.saturating_sub(self.start_y);
                if total_x.abs().max(total_y.abs()) < TOUCH_PAN_THRESHOLD_PX {
                    self.last_x = x;
                    self.last_y = y;
                    return WheelDeltas {
                        vertical: 0,
                        horizontal: 0,
                    };
                }
                self.panning = true;
                self.last_x = x;
                self.last_y = y;
                (total_x, total_y)
            } else {
                let dx = x.saturating_sub(self.last_x);
                let dy = y.saturating_sub(self.last_y);
                self.last_x = x;
                self.last_y = y;
                (dx, dy)
            };
            self.consume_pan_pixels(dx, dy)
        }

        /// Finishes the touch contact. Returns `true` if the gesture was a short tap
        /// (no scrolling happened) so the caller should synthesize a single left click.
        pub(super) fn pointer_up(&mut self, pointer_id: u32) -> bool {
            if self.active_pointer_id != Some(pointer_id) {
                return false;
            }
            let was_tap = !self.panning;
            self.active_pointer_id = None;
            self.panning = false;
            self.accum_x = 0;
            self.accum_y = 0;
            was_tap
        }

        pub(super) fn has_active_pointer(&self) -> bool {
            self.active_pointer_id.is_some()
        }

        pub(super) fn gesture_pan(&mut self, flags: u32, x: i32, y: i32) -> WheelDeltas {
            if (flags & GF_BEGIN) != 0 {
                self.gesture_last = Some((x, y));
                self.accum_x = 0;
                self.accum_y = 0;
                return WheelDeltas {
                    vertical: 0,
                    horizontal: 0,
                };
            }
            let deltas = if let Some((lx, ly)) = self.gesture_last {
                self.gesture_last = Some((x, y));
                self.consume_pan_pixels(x.saturating_sub(lx), y.saturating_sub(ly))
            } else {
                self.gesture_last = Some((x, y));
                WheelDeltas {
                    vertical: 0,
                    horizontal: 0,
                }
            };
            if (flags & GF_END) != 0 {
                self.gesture_last = None;
                self.accum_x = 0;
                self.accum_y = 0;
            }
            deltas
        }

        fn consume_pan_pixels(&mut self, dx: i32, dy: i32) -> WheelDeltas {
            // Natural touch scrolling:
            // - Dragging finger DOWN (dy > 0) pulls content down -> positive WM_MOUSEWHEEL (scroll up into history).
            // - Dragging finger LEFT (dx < 0) pulls content left -> positive WM_MOUSEHWHEEL (scroll right).
            self.accum_y = self.accum_y.saturating_add(dy.saturating_mul(WHEEL_DELTA));
            self.accum_x = self.accum_x.saturating_sub(dx.saturating_mul(WHEEL_DELTA));

            let mut vertical = 0i16;
            let mut horizontal = 0i16;
            let raw_v = self.accum_y / TOUCH_PIXELS_PER_WHEEL_NOTCH;
            if raw_v.abs() >= TOUCH_MIN_WHEEL_STEP {
                let clamped = raw_v.clamp(i16::MIN as i32, i16::MAX as i32);
                self.accum_y -= clamped * TOUCH_PIXELS_PER_WHEEL_NOTCH;
                vertical = clamped as i16;
                self.accum_x = 0;
            }
            let raw_h = self.accum_x / TOUCH_PIXELS_PER_WHEEL_NOTCH;
            if raw_h.abs() >= TOUCH_MIN_WHEEL_STEP && vertical == 0 {
                let clamped = raw_h.clamp(i16::MIN as i32, i16::MAX as i32);
                self.accum_x -= clamped * TOUCH_PIXELS_PER_WHEEL_NOTCH;
                horizontal = clamped as i16;
            }
            WheelDeltas {
                vertical,
                horizontal,
            }
        }
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub(super) struct Points {
        pub x: i16,
        pub y: i16,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub(super) struct GestureInfo {
        pub cb_size: u32,
        pub dw_flags: u32,
        pub dw_id: u32,
        pub hwnd_target: isize,
        pub pts_location: Points,
        pub dw_instance_id: u32,
        pub dw_sequence_id: u32,
        pub ull_arguments: u64,
        pub cb_extra_args: u32,
    }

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
        fn InvalidateRect(hwnd: isize, rect: *const u8, erase: i32) -> i32;
        fn ScreenToClient(hwnd: isize, pt: *mut Point) -> i32;
        fn GetPointerType(pointer_id: u32, pointer_type: *mut u32) -> i32;
        fn GetGestureInfo(h_gesture_info: isize, p_gesture_info: *mut GestureInfo) -> i32;
        fn CloseGestureInfoHandle(h_gesture_info: isize) -> i32;
    }

    #[link(name = "comctl32")]
    unsafe extern "system" {
        fn DefSubclassProc(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
        fn SetWindowSubclass(hwnd: isize, callback: Option<unsafe extern "system" fn(isize, u32, usize, isize, usize, usize) -> isize>, id: usize, data: usize) -> i32;
        fn GetWindowSubclass(hwnd: isize, callback: Option<unsafe extern "system" fn(isize, u32, usize, isize, usize, usize) -> isize>, id: usize, data: *mut usize) -> i32;
        fn RemoveWindowSubclass(hwnd: isize, callback: Option<unsafe extern "system" fn(isize, u32, usize, isize, usize, usize) -> isize>, id: usize) -> i32;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn DefWindowProcW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
        fn GetDpiForWindow(hwnd: isize) -> u32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThreadId() -> u32;
    }

    #[link(name = "imm32")]
    unsafe extern "system" {
        fn ImmGetContext(hwnd: isize) -> isize;
        fn ImmGetCompositionStringW(
            himc: isize,
            index: u32,
            buffer: *mut c_void,
            buffer_len: u32,
        ) -> i32;
        fn ImmReleaseContext(hwnd: isize, himc: isize) -> i32;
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

    unsafe extern "system" fn ime_subclass_proc(
        hwnd: isize,
        msg: u32,
        wparam: usize,
        lparam: isize,
        _subclass_id: usize,
        ref_data: usize,
    ) -> isize {
        let state = unsafe { &*(ref_data as *const WindowState) };
        let call_orig = |m: u32, wp: usize, lp: isize| -> isize {
            unsafe { DefSubclassProc(hwnd, m, wp, lp) }
        };

        log_ime_message(msg, wparam, lparam);

        if is_ime_process_key_msg(msg, wparam) {
            unsafe {
                let pos = GetMessagePos();
                let native_msg = Msg {
                    hwnd,
                    message: msg,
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
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }

        if let Some(is_keydown) = classify_packet_key_msg(msg, wparam) {
            if is_keydown {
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
                if let Some(lock) = SIZING_EXIT_TX.get()
                    && let Ok(guard) = lock.lock()
                    && let Some(tx) = guard.as_ref()
                {
                    let _ = tx.try_send(());
                }
                unsafe {
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
                res
            }
            WM_IME_COMPOSITION => {
                if lparam == 0 || ((lparam & GCS_RESULTSTR) != 0 && (lparam & GCS_COMPSTR) == 0) {
                    state.has_ime_compstr.store(false, Ordering::Relaxed);
                } else if (lparam & GCS_COMPSTR) != 0 {
                    state.has_ime_compstr.store(true, Ordering::Relaxed);
                }
                if (lparam & GCS_RESULTSTR) != 0 && (lparam & GCS_COMPSTR) == 0 {
                    let result_byte_len = unsafe {
                        let himc = ImmGetContext(hwnd);
                        if himc == 0 {
                            0
                        } else {
                            let result_len = ImmGetCompositionStringW(
                                himc,
                                GCS_RESULTSTR as u32,
                                std::ptr::null_mut(),
                                0,
                            );
                            ImmReleaseContext(hwnd, himc);
                            result_len
                        }
                    };
                    if should_fallback_empty_result_composition(lparam, result_byte_len) {
                        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
                    }
                }
                call_orig(msg, wparam, lparam)
            }
            WM_IME_ENDCOMPOSITION => {
                let res = call_orig(msg, wparam, lparam);
                if state.has_ime_compstr.swap(false, Ordering::Relaxed) {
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
            WM_IME_CHAR => {
                let _ = call_orig(WM_CHAR, wparam, lparam);
                0
            }
            WM_POINTERDOWN => {
                let pointer_id = (wparam & 0xFFFF) as u32;
                let mut pointer_type = 0u32;
                if unsafe { GetPointerType(pointer_id, &mut pointer_type) } != 0
                    && pointer_type == PT_TOUCH
                {
                    let (sx, sy) = unpack_lparam_xy(lparam);
                    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as i32;
                    let scale = |value: i32| value.saturating_mul(96) / dpi;
                    if let Ok(mut touch) = state.touch.lock() {
                        touch.pointer_down(pointer_id, scale(sx), scale(sy));
                    }
                    return 0;
                }
                call_orig(msg, wparam, lparam)
            }
            WM_POINTERUPDATE => {
                let pointer_id = (wparam & 0xFFFF) as u32;
                let mut pointer_type = 0u32;
                if unsafe { GetPointerType(pointer_id, &mut pointer_type) } != 0
                    && pointer_type == PT_TOUCH
                {
                    let (sx, sy) = unpack_lparam_xy(lparam);
                    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as i32;
                    let scale = |value: i32| value.saturating_mul(96) / dpi;
                    let deltas = state
                        .touch
                        .lock()
                        .map(|mut touch| touch.pointer_update(pointer_id, scale(sx), scale(sy)))
                        .unwrap_or(WheelDeltas {
                            vertical: 0,
                            horizontal: 0,
                        });
                    if deltas.vertical != 0 {
                        let wp = ((deltas.vertical as u16) as usize) << 16;
                        let _ = call_orig(WM_MOUSEWHEEL, wp, lparam);
                    }
                    if deltas.horizontal != 0 {
                        let wp = ((deltas.horizontal as u16) as usize) << 16;
                        let _ = call_orig(WM_MOUSEHWHEEL, wp, lparam);
                    }
                    return 0;
                }
                call_orig(msg, wparam, lparam)
            }
            WM_POINTERUP => {
                let pointer_id = (wparam & 0xFFFF) as u32;
                let mut pointer_type = 0u32;
                if unsafe { GetPointerType(pointer_id, &mut pointer_type) } != 0
                    && pointer_type == PT_TOUCH
                {
                    let was_tap = state
                        .touch
                        .lock()
                        .map(|mut touch| touch.pointer_up(pointer_id))
                        .unwrap_or(false);
                    if was_tap {
                        let (sx, sy) = unpack_lparam_xy(lparam);
                        let mut pt = Point { x: sx, y: sy };
                        if unsafe { ScreenToClient(hwnd, &mut pt) } != 0 {
                            let client_lp = pack_lparam_xy(pt.x, pt.y);
                            let _ = call_orig(WM_MOUSEMOVE, 0, client_lp);
                            let _ = call_orig(WM_LBUTTONDOWN, MK_LBUTTON, client_lp);
                            let _ = call_orig(WM_LBUTTONUP, 0, client_lp);
                        }
                    }
                    return 0;
                }
                call_orig(msg, wparam, lparam)
            }
            WM_POINTERCAPTURECHANGED => {
                let pointer_id = (wparam & 0xFFFF) as u32;
                if let Ok(mut touch) = state.touch.lock() {
                    let _ = touch.pointer_up(pointer_id);
                }
                call_orig(msg, wparam, lparam)
            }
            WM_GESTURE => {
                let pointer_active = state
                    .touch
                    .lock()
                    .map(|touch| touch.has_active_pointer())
                    .unwrap_or(false);
                if !pointer_active {
                    let mut info = GestureInfo {
                        cb_size: std::mem::size_of::<GestureInfo>() as u32,
                        ..GestureInfo::default()
                    };
                    if unsafe { GetGestureInfo(lparam, &mut info) } != 0 && info.dw_id == GID_PAN {
                        let sx = info.pts_location.x as i32;
                        let sy = info.pts_location.y as i32;
                        let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as i32;
                        let scale = |value: i32| value.saturating_mul(96) / dpi;
                        let deltas = state
                            .touch
                            .lock()
                            .map(|mut touch| touch.gesture_pan(info.dw_flags, scale(sx), scale(sy)))
                            .unwrap_or(WheelDeltas {
                                vertical: 0,
                                horizontal: 0,
                            });
                        let screen_lp = pack_lparam_xy(sx, sy);
                        if deltas.vertical != 0 {
                            let wp = ((deltas.vertical as u16) as usize) << 16;
                            let _ = call_orig(WM_MOUSEWHEEL, wp, screen_lp);
                        }
                        if deltas.horizontal != 0 {
                            let wp = ((deltas.horizontal as u16) as usize) << 16;
                            let _ = call_orig(WM_MOUSEHWHEEL, wp, screen_lp);
                        }
                        unsafe {
                            let _ = CloseGestureInfoHandle(lparam);
                        }
                        return 0;
                    }
                }
                call_orig(msg, wparam, lparam)
            }
            WM_NCDESTROY => {
                let res = call_orig(msg, wparam, lparam);
                unsafe {
                    RemoveWindowSubclass(hwnd, Some(ime_subclass_proc), SUBCLASS_ID);
                    drop(Box::from_raw(ref_data as *mut WindowState));
                }
                res
            }
            WM_KILLFOCUS | WM_LBUTTONDOWN => {
                if let Ok(mut touch) = state.touch.lock() {
                    touch.reset();
                }
                call_orig(msg, wparam, lparam)
            }
            WM_QUERYENDSESSION => {
                SHUTDOWN_REQUESTED.store(true, Ordering::Release);
                call_orig(msg, wparam, lparam)
            }
            WM_ENDSESSION => {
                if wparam != 0 { SHUTDOWN_REQUESTED.store(true, Ordering::Release); }
                call_orig(msg, wparam, lparam)
            }
            _ => call_orig(msg, wparam, lparam),
        }
    }

    pub(super) fn unpack_lparam_xy(lparam: isize) -> (i32, i32) {
        let low = (lparam as u32 & 0xFFFF) as i16 as i32;
        let high = ((lparam as u32 >> 16) & 0xFFFF) as i16 as i32;
        (low, high)
    }

    pub(super) fn pack_lparam_xy(x: i32, y: i32) -> isize {
        let low = (x as i16 as u16) as u32;
        let high = ((y as i16 as u16) as u32) << 16;
        (high | low) as u32 as isize
    }

    pub(super) fn is_ime_process_keydown(msg: u32, wparam: usize) -> bool {
        msg == WM_KEYDOWN && (wparam & 0xFFFF) == VK_PROCESSKEY
    }

    pub(super) fn is_ime_process_key_msg(msg: u32, wparam: usize) -> bool {
        is_ime_process_keydown(msg, wparam)
            || (matches!(msg, WM_KEYUP | WM_SYSKEYDOWN) && (wparam & 0xFFFF) == VK_PROCESSKEY)
    }

    pub(super) fn classify_packet_key_msg(msg: u32, wparam: usize) -> Option<bool> {
        if (wparam & 0xFFFF) != VK_PACKET {
            return None;
        }
        match msg {
            WM_KEYDOWN => Some(true),
            WM_KEYUP => Some(false),
            _ => None,
        }
    }

    pub(super) fn should_fallback_empty_result_composition(
        lparam: isize,
        result_byte_len: i32,
    ) -> bool {
        (lparam & GCS_RESULTSTR) != 0
            && (lparam & GCS_COMPSTR) == 0
            && result_byte_len <= 0
    }

    fn log_ime_message(msg: u32, wparam: usize, lparam: isize) {
        let enabled = *IME_LOG_ENABLED.get_or_init(|| std::env::var_os("CLIDECK_IME_LOG").is_some());
        if !enabled
            || !matches!(
                msg,
                WM_KEYDOWN
                    | WM_KEYUP
                    | WM_SYSKEYDOWN
                    | WM_CHAR
                    | WM_UNICHAR
                    | 0x010D..=0x010F
                    | 0x0281..=0x0291
            )
        {
            return;
        }
        let path = std::env::temp_dir().join("clideck-ime.log");
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            use std::io::Write;
            let _ = writeln!(file, "msg=0x{msg:04X} wparam=0x{wparam:X} lparam=0x{lparam:X}");
        }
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

    pub(crate) fn subscribe_window_sizing_exit() -> async_channel::Receiver<()> {
        let (tx, rx) = async_channel::bounded(1);
        let lock = SIZING_EXIT_TX.get_or_init(|| Mutex::new(None));
        if let Ok(mut guard) = lock.lock() {
            *guard = Some(tx);
        }
        rx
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
            let mut existing = 0usize;
            if GetWindowSubclass(found, Some(ime_subclass_proc), SUBCLASS_ID, &mut existing) != 0 {
                return;
            }
            let state = Box::into_raw(Box::new(WindowState::default()));
            if SetWindowSubclass(found, Some(ime_subclass_proc), SUBCLASS_ID, state as usize) == 0 {
                drop(Box::from_raw(state));
            }
        }
    }

    pub(crate) fn is_system_shutdown_requested() -> bool {
        SHUTDOWN_REQUESTED.load(Ordering::Acquire)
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

#[cfg(target_os = "windows")]
pub(crate) fn subscribe_window_sizing_exit() -> async_channel::Receiver<()> {
    windows_impl::subscribe_window_sizing_exit()
}

#[cfg(target_os = "windows")]
pub(crate) fn is_system_shutdown_requested() -> bool {
    windows_impl::is_system_shutdown_requested()
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn install_on_current_window() {}

#[cfg(not(target_os = "windows"))]
pub(crate) fn is_window_sizing() -> bool {
    false
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn subscribe_window_sizing_exit() -> async_channel::Receiver<()> {
    let (_tx, rx) = async_channel::bounded(1);
    rx
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn is_system_shutdown_requested() -> bool {
    false
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::windows_impl::{
        GestureInfo, TouchPanState, WheelDeltas, classify_packet_key_msg, is_ime_process_key_msg,
        is_ime_process_keydown, pack_lparam_xy, should_fallback_empty_result_composition,
        unichar_to_utf16_units, unpack_lparam_xy, window_sizing_after_message,
    };

    #[test]
    fn vk_processkey_keydown_is_intercepted_for_ime_translation() {
        assert!(is_ime_process_keydown(0x0100, 0x00E5));
        assert!(!is_ime_process_keydown(0x0100, 0x00DE)); // regular VK_OEM_7
        assert!(!is_ime_process_keydown(0x0101, 0x00E5)); // WM_KEYUP
    }

    #[test]
    fn vk_processkey_keydown_and_keyup_are_handled_and_vk_packet_avoids_keyup_retranslate() {
        assert!(is_ime_process_key_msg(0x0100, 0x00E5));
        assert!(is_ime_process_key_msg(0x0101, 0x00E5));
        assert!(is_ime_process_key_msg(0x0104, 0x100E5));
        assert!(!is_ime_process_key_msg(0x0105, 0x00E5));
        assert_eq!(classify_packet_key_msg(0x0100, 0x00E7), Some(true));
        assert_eq!(classify_packet_key_msg(0x0101, 0x00E7), Some(false));
        assert_eq!(classify_packet_key_msg(0x0104, 0x00E7), None);
        assert_eq!(classify_packet_key_msg(0x0100, 0x0041), None);
    }

    #[test]
    fn empty_result_composition_falls_back_to_def_window_proc() {
        assert!(should_fallback_empty_result_composition(0x0800, 0));
        assert!(should_fallback_empty_result_composition(0x0800, -1));
        assert!(!should_fallback_empty_result_composition(0x0800, 2));
        assert!(!should_fallback_empty_result_composition(0x0008, 0));
        assert!(!should_fallback_empty_result_composition(0x0808, 0));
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

    #[test]
    fn touch_pan_state_distinguishes_tap_from_natural_scroll_and_gesture_fallback() {
        // Short tap below threshold (< 8px) emits zero wheel delta and reports tap on up.
        let mut touch = TouchPanState::new();
        touch.pointer_down(7, 300, 400);
        assert_eq!(
            touch.pointer_update(7, 302, 403),
            WheelDeltas {
                vertical: 0,
                horizontal: 0
            }
        );
        assert!(touch.pointer_up(7));

        // Vertical swipe UP (dy = -40px) scrolls down (negative WM_MOUSEWHEEL = -120).
        touch.pointer_down(9, 300, 400);
        let d = touch.pointer_update(9, 300, 360);
        assert_eq!(d.vertical, -120);
        assert_eq!(d.horizontal, 0);
        // Finger release after panning must NOT synthesize a stray click.
        assert!(!touch.pointer_up(9));

        // Vertical swipe DOWN (dy = +40px) scrolls up into scrollback (+120).
        touch.pointer_down(11, 300, 400);
        assert_eq!(touch.pointer_update(11, 300, 440).vertical, 120);
        assert!(!touch.pointer_up(11));

        // Legacy WM_GESTURE GID_PAN fallback produces matching natural scroll deltas.
        assert_eq!(touch.gesture_pan(0x0001, 500, 500).vertical, 0);
        assert_eq!(touch.gesture_pan(0, 500, 460).vertical, -120);
        assert_eq!(touch.gesture_pan(0x0004, 500, 460).vertical, 0);

        // Signed screen coordinates (e.g. secondary monitor at negative x) roundtrip cleanly.
        assert_eq!(unpack_lparam_xy(pack_lparam_xy(-420, 180)), (-420, 180));
        assert_eq!(std::mem::size_of::<GestureInfo>(), 56);
    }
}
