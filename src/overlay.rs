//! Cửa sổ OSD (On-Screen Display) kiểu RivaTuner viết thuần Rust qua Win32 API:
//! - Luôn nổi trên cùng (WS_EX_TOPMOST)
//! - Xuyên chuột hoàn toàn (WS_EX_TRANSPARENT) & không cướp focus game (WS_EX_NOACTIVATE)
//! - Không inject DLL nên an toàn 100% với game có anti-cheat
//! - Phím tắt toàn cục Ctrl+Shift+O để bật/tắt ngay khi đang chơi game

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OsdPosition {
    TopLeft,
    TopCenter,
    TopRight,
    MiddleLeft,
    MiddleRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OsdLayout {
    Vertical,
    Horizontal,
    Graph,
}

impl OsdLayout {
    pub fn label(self) -> &'static str {
        match self {
            Self::Vertical => "Dọc (RTSS)",
            Self::Horizontal => "Ngang (1 dòng)",
            Self::Graph => "Biểu đồ (Đồ thị)",
        }
    }
}

#[derive(Debug, Clone)]
pub struct OsdConfig {
    pub enabled: bool,
    pub position: OsdPosition,
    pub layout: OsdLayout,
    pub font_size: i32,
    pub opacity_pct: u8,
    pub offset_x: i32,
    pub offset_y: i32,
    pub monitor_index: usize,
    pub show_fps: bool,
    pub show_cpu: bool,
    pub show_gpu: bool,
    pub show_ram: bool,
    pub show_vram: bool,
    pub show_clocks: bool,
    pub fullscreen_hook: bool,
}

impl Default for OsdConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            position: OsdPosition::TopLeft,
            layout: OsdLayout::Vertical,
            font_size: 15,
            opacity_pct: 82,
            offset_x: 16,
            offset_y: 16,
            monitor_index: 0,
            show_fps: true,
            show_cpu: true,
            show_gpu: true,
            show_ram: true,
            show_vram: true,
            show_clocks: false,
            fullscreen_hook: false,
        }
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicIsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread::{self, JoinHandle};

    use eframe::egui;

    use super::{OsdConfig, OsdLayout, OsdPosition};
    use crate::metrics::MetricsSnapshot;

    type Hwnd = *mut c_void;
    type Hinstance = *mut c_void;
    type Hdc = *mut c_void;
    type Hgdiobj = *mut c_void;
    type Hbrush = *mut c_void;
    type Hrgn = *mut c_void;
    type Hmenu = *mut c_void;
    type Hicon = *mut c_void;
    type Hcursor = *mut c_void;
    type Hmonitor = *mut c_void;
    type Atom = u16;
    type Bool = i32;
    type Colorref = u32;
    type Lresult = isize;
    type Wparam = usize;
    type Lparam = isize;

    const WM_DESTROY: u32 = 0x0002;
    const WM_PAINT: u32 = 0x000F;
    const WM_ERASEBKGND: u32 = 0x0014;
    const WM_DISPLAYCHANGE: u32 = 0x007E;
    const WM_TIMER: u32 = 0x0113;
    const WM_HOTKEY: u32 = 0x0312;
    const WM_APP: u32 = 0x8000;
    const WM_APP_UPDATE: u32 = WM_APP + 1;
    const WM_APP_QUIT: u32 = WM_APP + 2;

    const TOPMOST_TIMER_ID: usize = 1;

    const WS_POPUP: u32 = 0x8000_0000;
    const WS_EX_TOPMOST: u32 = 0x0000_0008;
    const WS_EX_TRANSPARENT: u32 = 0x0000_0020;
    const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
    const WS_EX_LAYERED: u32 = 0x0008_0000;
    const WS_EX_NOACTIVATE: u32 = 0x0800_0000;

    const SW_HIDE: i32 = 0;
    const GW_HWNDPREV: u32 = 3;
    const HWND_TOPMOST: Hwnd = -1isize as Hwnd;
    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_NOACTIVATE: u32 = 0x0010;
    const SWP_SHOWWINDOW: u32 = 0x0040;

    const LWA_ALPHA: u32 = 0x0000_0002;
    const TRANSPARENT_BK: i32 = 1;
    const SRCCOPY: u32 = 0x00CC_0020;

    const SM_CXSCREEN: i32 = 0;
    const SM_CYSCREEN: i32 = 1;

    const MOD_CONTROL: u32 = 0x0002;
    const MOD_SHIFT: u32 = 0x0004;
    const MOD_NOREPEAT: u32 = 0x4000;
    const VK_O: u32 = 0x4F;
    const HOTKEY_ID: i32 = 1;

    const FW_BOLD: i32 = 700;
    const FW_SEMIBOLD: i32 = 600;
    const DEFAULT_CHARSET: u32 = 1;
    const OUT_DEFAULT_PRECIS: u32 = 0;
    const CLIP_DEFAULT_PRECIS: u32 = 0;
    const CLEARTYPE_QUALITY: u32 = 5;
    const FIXED_PITCH: u32 = 1;

    #[repr(C)]
    struct WndClassExW {
        cb_size: u32,
        style: u32,
        lpfn_wnd_proc: Option<unsafe extern "system" fn(Hwnd, u32, Wparam, Lparam) -> Lresult>,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: Hinstance,
        h_icon: Hicon,
        h_cursor: Hcursor,
        hbr_background: Hbrush,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
        h_icon_sm: Hicon,
    }

    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    struct Size {
        cx: i32,
        cy: i32,
    }

    #[repr(C)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    struct Msg {
        hwnd: Hwnd,
        message: u32,
        w_param: Wparam,
        l_param: Lparam,
        time: u32,
        pt: Point,
        l_private: u32,
    }

    #[repr(C)]
    struct PaintStruct {
        hdc: Hdc,
        f_erase: Bool,
        rc_paint: Rect,
        f_restore: Bool,
        f_inc_update: Bool,
        rgb_reserved: [u8; 32],
    }

    #[repr(C)]
    struct MonitorInfo {
        cb_size: u32,
        rc_monitor: Rect,
        rc_work: Rect,
        dw_flags: u32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(lp_module_name: *const u16) -> Hinstance;
    }

    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassExW(wc: *const WndClassExW) -> Atom;
        fn CreateWindowExW(
            dw_ex_style: u32,
            lp_class_name: *const u16,
            lp_window_name: *const u16,
            dw_style: u32,
            x: i32,
            y: i32,
            n_width: i32,
            n_height: i32,
            h_wnd_parent: Hwnd,
            h_menu: Hmenu,
            h_instance: Hinstance,
            lp_param: *mut c_void,
        ) -> Hwnd;
        fn DefWindowProcW(hwnd: Hwnd, msg: u32, w_param: Wparam, l_param: Lparam) -> Lresult;
        fn DestroyWindow(hwnd: Hwnd) -> Bool;
        fn ShowWindow(hwnd: Hwnd, n_cmd_show: i32) -> Bool;
        fn SetWindowPos(
            hwnd: Hwnd,
            h_wnd_insert_after: Hwnd,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            u_flags: u32,
        ) -> Bool;
        fn GetMessageW(lp_msg: *mut Msg, hwnd: Hwnd, min: u32, max: u32) -> Bool;
        fn TranslateMessage(lp_msg: *const Msg) -> Bool;
        fn DispatchMessageW(lp_msg: *const Msg) -> Lresult;
        fn PostMessageW(hwnd: Hwnd, msg: u32, w_param: Wparam, l_param: Lparam) -> Bool;
        fn PostQuitMessage(exit_code: i32);
        fn GetSystemMetrics(index: i32) -> i32;
        fn SetLayeredWindowAttributes(hwnd: Hwnd, cr_key: Colorref, b_alpha: u8, dw_flags: u32)
            -> Bool;
        fn SetWindowRgn(hwnd: Hwnd, h_rgn: Hrgn, b_redraw: Bool) -> i32;
        fn RegisterHotKey(hwnd: Hwnd, id: i32, fs_modifiers: u32, vk: u32) -> Bool;
        fn UnregisterHotKey(hwnd: Hwnd, id: i32) -> Bool;
        fn SetTimer(hwnd: Hwnd, n_id_event: usize, u_elapse: u32, lp_timer_func: *const c_void) -> usize;
        fn KillTimer(hwnd: Hwnd, u_id_event: usize) -> Bool;
        fn GetWindow(hwnd: Hwnd, u_cmd: u32) -> Hwnd;
        fn IsWindowVisible(hwnd: Hwnd) -> Bool;
        fn EnumDisplayMonitors(
            hdc: Hdc,
            lprc_clip: *const Rect,
            lpfn_enum: unsafe extern "system" fn(Hmonitor, Hdc, *mut Rect, Lparam) -> Bool,
            dw_data: Lparam,
        ) -> Bool;
        fn GetMonitorInfoW(h_monitor: Hmonitor, lpmi: *mut MonitorInfo) -> Bool;
        fn InvalidateRect(hwnd: Hwnd, lp_rect: *const Rect, b_erase: Bool) -> Bool;
        fn BeginPaint(hwnd: Hwnd, lp_paint: *mut PaintStruct) -> Hdc;
        fn EndPaint(hwnd: Hwnd, lp_paint: *const PaintStruct) -> Bool;
        fn FillRect(hdc: Hdc, lprc: *const Rect, hbr: Hbrush) -> i32;
        fn FrameRect(hdc: Hdc, lprc: *const Rect, hbr: Hbrush) -> i32;
        fn GetClientRect(hwnd: Hwnd, lp_rect: *mut Rect) -> Bool;
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn CreateFontW(
            height: i32,
            width: i32,
            escapement: i32,
            orientation: i32,
            weight: i32,
            italic: u32,
            underline: u32,
            strike_out: u32,
            char_set: u32,
            out_precision: u32,
            clip_precision: u32,
            quality: u32,
            pitch_and_family: u32,
            face_name: *const u16,
        ) -> Hgdiobj;
        fn SelectObject(hdc: Hdc, obj: Hgdiobj) -> Hgdiobj;
        fn DeleteObject(obj: Hgdiobj) -> Bool;
        fn SetTextColor(hdc: Hdc, color: Colorref) -> Colorref;
        fn SetBkMode(hdc: Hdc, mode: i32) -> i32;
        fn CreateSolidBrush(color: Colorref) -> Hbrush;
        fn CreatePen(i_style: i32, c_width: i32, color: Colorref) -> Hgdiobj;
        fn MoveToEx(hdc: Hdc, x: i32, y: i32, lppt: *mut Point) -> Bool;
        fn LineTo(hdc: Hdc, x: i32, y: i32) -> Bool;
        fn CreateRoundRectRgn(x1: i32, y1: i32, x2: i32, y2: i32, w: i32, h: i32) -> Hrgn;
        fn TextOutW(hdc: Hdc, x: i32, y: i32, lp_string: *const u16, c: i32) -> Bool;
        fn GetTextExtentPoint32W(hdc: Hdc, lp_string: *const u16, c: i32, lp_size: *mut Size) -> Bool;
        fn CreateCompatibleDC(hdc: Hdc) -> Hdc;
        fn DeleteDC(hdc: Hdc) -> Bool;
        fn CreateCompatibleBitmap(hdc: Hdc, cx: i32, cy: i32) -> Hgdiobj;
        fn BitBlt(
            hdc: Hdc,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            hdc_src: Hdc,
            x1: i32,
            y1: i32,
            rop: u32,
        ) -> Bool;
    }

    const fn rgb(r: u8, g: u8, b: u8) -> Colorref {
        (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
    }

    const COL_BG: Colorref = rgb(13, 17, 23);
    const COL_PLOT_BG: Colorref = rgb(9, 13, 20);
    const COL_BORDER: Colorref = rgb(52, 68, 90);
    const COL_LABEL_CPU: Colorref = rgb(56, 189, 248);
    const COL_LABEL_GPU: Colorref = rgb(52, 211, 153);
    const COL_LABEL_MEM: Colorref = rgb(167, 139, 250);
    const COL_TEXT: Colorref = rgb(236, 242, 249);
    const COL_MUTED: Colorref = rgb(132, 148, 172);
    const COL_GREEN: Colorref = rgb(74, 222, 128);
    const COL_AMBER: Colorref = rgb(251, 191, 36);
    const COL_ROSE: Colorref = rgb(248, 113, 113);
    const COL_VIOLET: Colorref = rgb(196, 181, 253);

    fn temp_rgb(t: Option<f32>) -> Colorref {
        match t {
            Some(v) if v >= 82.0 => COL_ROSE,
            Some(v) if v >= 68.0 => COL_AMBER,
            Some(_) => COL_GREEN,
            None => COL_MUTED,
        }
    }

    fn usage_rgb(u: Option<f32>) -> Colorref {
        match u {
            Some(v) if v >= 90.0 => COL_ROSE,
            Some(v) if v >= 70.0 => COL_AMBER,
            Some(_) => COL_TEXT,
            None => COL_MUTED,
        }
    }

    fn fps_rgb(fps: Option<f32>) -> Colorref {
        match fps {
            Some(v) if v >= 60.0 => COL_GREEN,
            Some(v) if v >= 30.0 => COL_AMBER,
            Some(_) => COL_ROSE,
            None => COL_MUTED,
        }
    }

    unsafe extern "system" fn enum_mon_cb(
        hmon: Hmonitor,
        _hdc: Hdc,
        _rc: *mut Rect,
        data: Lparam,
    ) -> Bool {
        let list = &mut *(data as *mut Vec<(Rect, bool)>);
        let mut mi = MonitorInfo {
            cb_size: std::mem::size_of::<MonitorInfo>() as u32,
            rc_monitor: Rect {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            rc_work: Rect {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            dw_flags: 0,
        };
        if GetMonitorInfoW(hmon, &mut mi) != 0 {
            let is_primary = (mi.dw_flags & 1) != 0;
            list.push((mi.rc_monitor, is_primary));
        }
        1
    }

    pub(super) fn list_monitors_imp() -> Vec<(i32, i32, i32, i32, bool)> {
        let mut raw: Vec<(Rect, bool)> = Vec::new();
        unsafe {
            let _ = EnumDisplayMonitors(
                null_mut(),
                null(),
                enum_mon_cb,
                &mut raw as *mut Vec<(Rect, bool)> as Lparam,
            );
        }
        // Đặt màn hình chính lên đầu (index 0).
        raw.sort_by_key(|(_, primary)| !*primary);
        raw.into_iter()
            .map(|(r, p)| (r.left, r.top, r.right, r.bottom, p))
            .collect()
    }
    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    #[derive(Clone)]
    struct Segment {
        text: String,
        color: Colorref,
    }

    struct OsdLine {
        segments: Vec<Segment>,
    }

    struct SharedState {
        config: OsdConfig,
        snapshot: MetricsSnapshot,
        selected_gpu: usize,
        hotkey_toggled: Option<bool>,
        fps_hist: VecDeque<f32>,
        cpu_hist: VecDeque<f32>,
        gpu_hist: VecDeque<f32>,
    }

    struct ThreadContext {
        shared: Arc<Mutex<SharedState>>,
        egui_ctx: egui::Context,
        cached_font_size: i32,
        font: Hgdiobj,
        bg_brush: Hbrush,
        plot_brush: Hbrush,
        border_brush: Hbrush,
        accent_brush: Hbrush,
        mid_pen: Hgdiobj,
        last_size: (i32, i32),
        hotkey_registered: bool,
    }

    impl Drop for ThreadContext {
        fn drop(&mut self) {
            unsafe {
                if !self.font.is_null() {
                    let _ = DeleteObject(self.font);
                }
                if !self.bg_brush.is_null() {
                    let _ = DeleteObject(self.bg_brush);
                }
                if !self.plot_brush.is_null() {
                    let _ = DeleteObject(self.plot_brush);
                }
                if !self.border_brush.is_null() {
                    let _ = DeleteObject(self.border_brush);
                }
                if !self.accent_brush.is_null() {
                    let _ = DeleteObject(self.accent_brush);
                }
                if !self.mid_pen.is_null() {
                    let _ = DeleteObject(self.mid_pen);
                }
            }
        }
    }

    thread_local! {
        static OSD_CTX: RefCell<Option<ThreadContext>> = const { RefCell::new(None) };
    }

    pub struct OsdHandle {
        shared: Arc<Mutex<SharedState>>,
        hwnd_raw: Arc<AtomicIsize>,
        join_handle: Mutex<Option<JoinHandle<()>>>,
    }

    impl OsdHandle {
        pub fn start(egui_ctx: egui::Context, initial_config: OsdConfig) -> Self {
            let shared = Arc::new(Mutex::new(SharedState {
                config: initial_config,
                snapshot: MetricsSnapshot::default(),
                selected_gpu: 0,
                hotkey_toggled: None,
                fps_hist: VecDeque::with_capacity(48),
                cpu_hist: VecDeque::with_capacity(48),
                gpu_hist: VecDeque::with_capacity(48),
            }));
            let hwnd_raw = Arc::new(AtomicIsize::new(0));

            let shared_clone = Arc::clone(&shared);
            let hwnd_clone = Arc::clone(&hwnd_raw);

            let join_handle = thread::Builder::new()
                .name("syspulse-osd".to_owned())
                .spawn(move || {
                    run_osd_thread(shared_clone, hwnd_clone, egui_ctx);
                })
                .ok();

            Self {
                shared,
                hwnd_raw,
                join_handle: Mutex::new(join_handle),
            }
        }

        pub fn update_snapshot(&self, snap: &MetricsSnapshot, selected_gpu: usize) {
            if let Ok(mut st) = self.shared.lock() {
                st.snapshot = snap.clone();
                st.selected_gpu = selected_gpu;

                let push_cap = |q: &mut VecDeque<f32>, v: f32| {
                    q.push_back(v);
                    while q.len() > 48 {
                        q.pop_front();
                    }
                };
                push_cap(&mut st.fps_hist, snap.fps.unwrap_or(0.0));
                push_cap(&mut st.cpu_hist, snap.cpu.usage_pct);
                let gpu_u = snap
                    .gpus
                    .get(selected_gpu)
                    .and_then(|g| g.usage_pct)
                    .unwrap_or(0.0);
                push_cap(&mut st.gpu_hist, gpu_u);
            }
            self.notify_update();
        }

        pub fn update_config(&self, config: &OsdConfig) {
            if let Ok(mut st) = self.shared.lock() {
                st.config = config.clone();
            }
            self.notify_update();
        }

        pub fn config_snapshot(&self) -> OsdConfig {
            self.shared
                .lock()
                .map(|st| st.config.clone())
                .unwrap_or_default()
        }

        pub fn selected_gpu(&self) -> usize {
            self.shared
                .lock()
                .map(|st| st.selected_gpu)
                .unwrap_or(0)
        }

        pub fn set_selected_gpu(&self, selected_gpu: usize) {
            if let Ok(mut st) = self.shared.lock() {
                st.selected_gpu = selected_gpu;
            }
            self.notify_update();
        }

        /// Trả về Some(enabled) nếu người dùng vừa bấm phím tắt toàn cục Ctrl+Shift+O.
        pub fn take_hotkey_toggle(&self) -> Option<bool> {
            self.shared.lock().ok()?.hotkey_toggled.take()
        }

        pub fn graph_series(&self, cfg: &OsdConfig) -> Vec<(u32, f32, Vec<f32>)> {
            if cfg.layout != super::OsdLayout::Graph {
                return Vec::new();
            }
            let Ok(st) = self.shared.lock() else {
                return Vec::new();
            };
            let mut out = Vec::new();
            if cfg.show_fps {
                let peak = st
                    .fps_hist
                    .iter()
                    .copied()
                    .fold(120.0f32, f32::max)
                    .max(60.0);
                out.push((COL_GREEN, peak, st.fps_hist.iter().copied().collect()));
            }
            if cfg.show_cpu {
                out.push((COL_LABEL_CPU, 100.0, st.cpu_hist.iter().copied().collect()));
            }
            if cfg.show_gpu {
                out.push((COL_LABEL_GPU, 100.0, st.gpu_hist.iter().copied().collect()));
            }
            out
        }

        pub fn stop(&self) {
            let raw = self.hwnd_raw.load(Ordering::Acquire);
            if raw != 0 {
                unsafe {
                    let _ = PostMessageW(raw as Hwnd, WM_APP_QUIT, 0, 0);
                }
            }
            if let Ok(mut slot) = self.join_handle.lock() {
                if let Some(handle) = slot.take() {
                    let _ = handle.join();
                }
            }
        }

        fn notify_update(&self) {
            let raw = self.hwnd_raw.load(Ordering::Acquire);
            if raw != 0 {
                unsafe {
                    let _ = PostMessageW(raw as Hwnd, WM_APP_UPDATE, 0, 0);
                }
            }
        }
    }

    impl Drop for OsdHandle {
        fn drop(&mut self) {
            self.stop();
        }
    }

    fn run_osd_thread(
        shared: Arc<Mutex<SharedState>>,
        hwnd_raw: Arc<AtomicIsize>,
        egui_ctx: egui::Context,
    ) {
        unsafe {
            let h_instance = GetModuleHandleW(null());
            let class_name = to_wide("SysPulseOSDClass");
            let window_title = to_wide("SysPulse OSD");

            let wc = WndClassExW {
                cb_size: std::mem::size_of::<WndClassExW>() as u32,
                style: 0,
                lpfn_wnd_proc: Some(osd_wnd_proc),
                cb_cls_extra: 0,
                cb_wnd_extra: 0,
                h_instance,
                h_icon: null_mut(),
                h_cursor: null_mut(),
                hbr_background: null_mut(),
                lpsz_menu_name: null(),
                lpsz_class_name: class_name.as_ptr(),
                h_icon_sm: null_mut(),
            };

            let _ = RegisterClassExW(&wc);

            let ex_style = WS_EX_TOPMOST
                | WS_EX_TRANSPARENT
                | WS_EX_TOOLWINDOW
                | WS_EX_LAYERED
                | WS_EX_NOACTIVATE;

            let hwnd = CreateWindowExW(
                ex_style,
                class_name.as_ptr(),
                window_title.as_ptr(),
                WS_POPUP,
                16,
                16,
                220,
                80,
                null_mut(),
                null_mut(),
                h_instance,
                null_mut(),
            );

            if hwnd.is_null() {
                return;
            }

            let initial_font_size = shared
                .lock()
                .map(|s| s.config.font_size.clamp(11, 32))
                .unwrap_or(15);

            let font = create_osd_font(initial_font_size);
            let bg_brush = CreateSolidBrush(COL_BG);
            let plot_brush = CreateSolidBrush(COL_PLOT_BG);
            let border_brush = CreateSolidBrush(COL_BORDER);
            let accent_brush = CreateSolidBrush(COL_LABEL_CPU);
            let mid_pen = CreatePen(0, 1, rgb(32, 42, 58));
            let hotkey_registered =
                RegisterHotKey(hwnd, HOTKEY_ID, MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT, VK_O) != 0;
            let _ = SetTimer(hwnd, TOPMOST_TIMER_ID, 250, null());

            OSD_CTX.with(|slot| {
                *slot.borrow_mut() = Some(ThreadContext {
                    shared,
                    egui_ctx,
                    cached_font_size: initial_font_size,
                    font,
                    bg_brush,
                    plot_brush,
                    border_brush,
                    accent_brush,
                    mid_pen,
                    last_size: (0, 0),
                    hotkey_registered,
                });
            });

            hwnd_raw.store(hwnd as isize, Ordering::Release);

            // Vẽ lần đầu theo cấu hình ban đầu.
            update_osd_window(hwnd);

            let mut msg: Msg = std::mem::zeroed();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            hwnd_raw.store(0, Ordering::Release);
            OSD_CTX.with(|slot| {
                *slot.borrow_mut() = None;
            });
        }
    }

    unsafe fn create_osd_font(size_px: i32) -> Hgdiobj {
        let face = to_wide("Consolas");
        CreateFontW(
            -size_px.clamp(11, 32),
            0,
            0,
            0,
            FW_BOLD,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            FIXED_PITCH,
            face.as_ptr(),
        )
    }

    pub(super) fn build_lines_export(
        cfg: &OsdConfig,
        snap: &MetricsSnapshot,
        gpu_idx: usize,
    ) -> Vec<Vec<(String, u32)>> {
        build_lines(cfg, snap, gpu_idx)
            .into_iter()
            .map(|l| l.segments.into_iter().map(|s| (s.text, s.color)).collect())
            .collect()
    }

    fn build_lines(cfg: &OsdConfig, snap: &MetricsSnapshot, gpu_idx: usize) -> Vec<OsdLine> {
        let mut lines = Vec::new();
        let cpu = &snap.cpu;
        let gpu_opt = snap.gpus.get(gpu_idx);

        if cfg.layout != OsdLayout::Horizontal {
            if cfg.show_fps {
                let fps_text = snap
                    .fps
                    .map(|f| format!("{f:5.0} "))
                    .unwrap_or_else(|| "   -- ".to_owned());
                let low_text = snap
                    .fps_1pct_low
                    .map(|l| format!(" 1% {l:.0}"))
                    .unwrap_or_default();
                let ft_text = snap
                    .frametime_ms
                    .map(|ms| format!("  {ms:4.1}ms"))
                    .unwrap_or_default();
                let mut segs = vec![
                    Segment {
                        text: "FPS ".to_owned(),
                        color: COL_GREEN,
                    },
                    Segment {
                        text: fps_text,
                        color: fps_rgb(snap.fps),
                    },
                ];
                if !low_text.is_empty() {
                    segs.push(Segment {
                        text: low_text,
                        color: fps_rgb(snap.fps_1pct_low),
                    });
                }
                if !ft_text.is_empty() {
                    segs.push(Segment {
                        text: ft_text,
                        color: COL_MUTED,
                    });
                }
                lines.push(OsdLine { segments: segs });
            }

            if cfg.show_cpu {
                let mut segs = vec![
                    Segment {
                        text: "CPU ".to_owned(),
                        color: COL_LABEL_CPU,
                    },
                    Segment {
                        text: format!("{:5.1}%", cpu.usage_pct),
                        color: usage_rgb(Some(cpu.usage_pct)),
                    },
                    Segment {
                        text: "  ".to_owned(),
                        color: COL_MUTED,
                    },
                    Segment {
                        text: cpu
                            .temperature_c
                            .map(|t| format!("{t:4.0}°C"))
                            .unwrap_or_else(|| "  N/A ".to_owned()),
                        color: temp_rgb(cpu.temperature_c),
                    },
                    Segment {
                        text: "  ".to_owned(),
                        color: COL_MUTED,
                    },
                    Segment {
                        text: cpu
                            .power_w
                            .map(|w| format!("{w:5.1}W"))
                            .unwrap_or_else(|| "  N/A ".to_owned()),
                        color: if cpu.power_w.is_some() {
                            COL_VIOLET
                        } else {
                            COL_MUTED
                        },
                    },
                ];
                if cfg.show_clocks && cpu.frequency_mhz > 0 {
                    segs.push(Segment {
                        text: format!("  {} MHz", cpu.frequency_mhz),
                        color: COL_MUTED,
                    });
                }
                lines.push(OsdLine { segments: segs });
            }

            if cfg.show_gpu {
                if let Some(gpu) = gpu_opt {
                    let mut segs = vec![
                        Segment {
                            text: "GPU ".to_owned(),
                            color: COL_LABEL_GPU,
                        },
                        Segment {
                            text: gpu
                                .usage_pct
                                .map(|u| format!("{u:5.0}%"))
                                .unwrap_or_else(|| "  N/A ".to_owned()),
                            color: usage_rgb(gpu.usage_pct),
                        },
                        Segment {
                            text: "  ".to_owned(),
                            color: COL_MUTED,
                        },
                        Segment {
                            text: gpu
                                .temperature_c
                                .map(|t| format!("{t:4.0}°C"))
                                .unwrap_or_else(|| "  N/A ".to_owned()),
                            color: temp_rgb(gpu.temperature_c),
                        },
                        Segment {
                            text: gpu
                                .hotspot_c
                                .map(|h| format!("  HS {h:.0}°C"))
                                .unwrap_or_default(),
                            color: temp_rgb(gpu.hotspot_c),
                        },
                        Segment {
                            text: "  ".to_owned(),
                            color: COL_MUTED,
                        },
                        Segment {
                            text: gpu
                                .power_w
                                .map(|w| format!("{w:5.1}W"))
                                .unwrap_or_else(|| "  N/A ".to_owned()),
                            color: if gpu.power_w.is_some() {
                                COL_VIOLET
                            } else {
                                COL_MUTED
                            },
                        },
                    ];
                    if cfg.show_clocks {
                        let clk = gpu
                            .clock_mhz
                            .map(|c| format!("{c}MHz"))
                            .unwrap_or_else(|| "-".to_owned());
                        let fan = gpu
                            .fan_pct
                            .map(|f| format!("{f}%"))
                            .unwrap_or_else(|| "-".to_owned());
                        segs.push(Segment {
                            text: format!("  {clk} {fan}"),
                            color: COL_MUTED,
                        });
                    }
                    lines.push(OsdLine { segments: segs });
                } else {
                    lines.push(OsdLine {
                        segments: vec![
                            Segment {
                                text: "GPU ".to_owned(),
                                color: COL_LABEL_GPU,
                            },
                            Segment {
                                text: "Không tìm thấy".to_owned(),
                                color: COL_MUTED,
                            },
                        ],
                    });
                }
            }

            if cfg.show_ram {
                let used_gb = cpu.ram_used_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
                let total_gb = cpu.ram_total_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
                lines.push(OsdLine {
                    segments: vec![
                        Segment {
                            text: "RAM ".to_owned(),
                            color: COL_LABEL_MEM,
                        },
                        Segment {
                            text: format!("{used_gb:4.1} / {total_gb:.1} GB"),
                            color: COL_TEXT,
                        },
                    ],
                });
            }

            if cfg.show_vram {
                if let Some(gpu) = gpu_opt {
                    if let (Some(used), Some(total)) = (gpu.vram_used_bytes, gpu.vram_total_bytes) {
                        let used_gb = used as f64 / (1024.0 * 1024.0 * 1024.0);
                        let total_gb = total as f64 / (1024.0 * 1024.0 * 1024.0);
                        lines.push(OsdLine {
                            segments: vec![
                                Segment {
                                    text: "VRM ".to_owned(),
                                    color: COL_LABEL_MEM,
                                },
                                Segment {
                                    text: format!("{used_gb:4.2} / {total_gb:.2} GB"),
                                    color: COL_TEXT,
                                },
                            ],
                        });
                    }
                }
            }
        } else {
            // Chế độ ngang 1 dòng gọn gàng.
            let mut segs: Vec<Segment> = Vec::new();
            let push_sep = |v: &mut Vec<Segment>| {
                if !v.is_empty() {
                    v.push(Segment {
                        text: "  |  ".to_owned(),
                        color: COL_MUTED,
                    });
                }
            };

            if cfg.show_fps {
                segs.push(Segment {
                    text: "FPS ".to_owned(),
                    color: COL_GREEN,
                });
                let fps_str = match (snap.fps, snap.frametime_ms) {
                    (Some(f), Some(ms)) => format!("{f:.0} ({ms:.1}ms)"),
                    (Some(f), None) => format!("{f:.0}"),
                    _ => "--".to_owned(),
                };
                segs.push(Segment {
                    text: fps_str,
                    color: fps_rgb(snap.fps),
                });
            }

            if cfg.show_cpu {
                push_sep(&mut segs);
                segs.push(Segment {
                    text: "CPU ".to_owned(),
                    color: COL_LABEL_CPU,
                });
                segs.push(Segment {
                    text: format!("{:.0}% ", cpu.usage_pct),
                    color: usage_rgb(Some(cpu.usage_pct)),
                });
                segs.push(Segment {
                    text: cpu
                        .temperature_c
                        .map(|t| format!("{t:.0}°C "))
                        .unwrap_or_else(|| "N/A ".to_owned()),
                    color: temp_rgb(cpu.temperature_c),
                });
                segs.push(Segment {
                    text: cpu
                        .power_w
                        .map(|w| format!("{w:.1}W"))
                        .unwrap_or_else(|| "N/A".to_owned()),
                    color: if cpu.power_w.is_some() {
                        COL_VIOLET
                    } else {
                        COL_MUTED
                    },
                });
            }

            if cfg.show_gpu {
                push_sep(&mut segs);
                segs.push(Segment {
                    text: "GPU ".to_owned(),
                    color: COL_LABEL_GPU,
                });
                if let Some(gpu) = gpu_opt {
                    segs.push(Segment {
                        text: gpu
                            .usage_pct
                            .map(|u| format!("{u:.0}% "))
                            .unwrap_or_else(|| "N/A ".to_owned()),
                        color: usage_rgb(gpu.usage_pct),
                    });
                    segs.push(Segment {
                        text: gpu
                            .temperature_c
                            .map(|t| format!("{t:.0}°C "))
                            .unwrap_or_else(|| "N/A ".to_owned()),
                        color: temp_rgb(gpu.temperature_c),
                    });
                    if let Some(hs) = gpu.hotspot_c {
                        segs.push(Segment {
                            text: format!("HS {hs:.0}°C "),
                            color: temp_rgb(Some(hs)),
                        });
                    }
                    segs.push(Segment {
                        text: gpu
                            .power_w
                            .map(|w| format!("{w:.1}W"))
                            .unwrap_or_else(|| "N/A".to_owned()),
                        color: if gpu.power_w.is_some() {
                            COL_VIOLET
                        } else {
                            COL_MUTED
                        },
                    });
                } else {
                    segs.push(Segment {
                        text: "N/A".to_owned(),
                        color: COL_MUTED,
                    });
                }
            }

            if cfg.show_ram {
                push_sep(&mut segs);
                let used_gb = cpu.ram_used_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
                segs.push(Segment {
                    text: "RAM ".to_owned(),
                    color: COL_LABEL_MEM,
                });
                segs.push(Segment {
                    text: format!("{used_gb:.1}G"),
                    color: COL_TEXT,
                });
            }

            if cfg.show_vram {
                if let Some(gpu) = gpu_opt {
                    if let Some(used) = gpu.vram_used_bytes {
                        push_sep(&mut segs);
                        let used_gb = used as f64 / (1024.0 * 1024.0 * 1024.0);
                        segs.push(Segment {
                            text: "VRAM ".to_owned(),
                            color: COL_LABEL_MEM,
                        });
                        segs.push(Segment {
                            text: format!("{used_gb:.2}G"),
                            color: COL_TEXT,
                        });
                    }
                }
            }

            if !segs.is_empty() {
                lines.push(OsdLine { segments: segs });
            }
        }

        if lines.is_empty() {
            lines.push(OsdLine {
                segments: vec![Segment {
                    text: "SysPulse OSD".to_owned(),
                    color: COL_LABEL_CPU,
                }],
            });
        }

        lines
    }

    fn graph_count(cfg: &OsdConfig) -> i32 {
        if cfg.layout != OsdLayout::Graph {
            return 0;
        }
        let mut n = 0;
        if cfg.show_fps {
            n += 1;
        }
        if cfg.show_cpu {
            n += 1;
        }
        if cfg.show_gpu {
            n += 1;
        }
        n
    }

    unsafe fn measure_osd_size(
        hdc: Hdc,
        cfg: &OsdConfig,
        lines: &[OsdLine],
        line_gap: i32,
    ) -> (i32, i32, i32) {
        let mut max_w = 0i32;
        let mut line_h = 0i32;
        let mut sz = Size { cx: 0, cy: 0 };

        for line in lines {
            let mut w = 0i32;
            for seg in &line.segments {
                let wide: Vec<u16> = seg.text.encode_utf16().collect();
                if !wide.is_empty() {
                    let _ = GetTextExtentPoint32W(hdc, wide.as_ptr(), wide.len() as i32, &mut sz);
                    w += sz.cx;
                    if sz.cy > line_h {
                        line_h = sz.cy;
                    }
                }
            }
            if w > max_w {
                max_w = w;
            }
        }

        if line_h == 0 {
            line_h = 18;
        }
        let graphs = graph_count(cfg);
        if graphs > 0 {
            max_w = max_w.max(210);
        }
        let plot_h = 26;
        let plot_gap = 5;
        let graphs_h = if graphs > 0 {
            6 + graphs * plot_h + (graphs - 1) * plot_gap
        } else {
            0
        };

        let pad_x = 12;
        let pad_y = 8;
        let total_w = max_w + pad_x * 2;
        let total_h = lines.len() as i32 * line_h
            + (lines.len().saturating_sub(1) as i32) * line_gap
            + graphs_h
            + pad_y * 2;
        (total_w, total_h, line_h)
    }

    unsafe fn update_osd_window(hwnd: Hwnd) {
        OSD_CTX.with(|slot| {
            let mut borrow = slot.borrow_mut();
            let Some(ctx) = borrow.as_mut() else {
                return;
            };

            let (cfg, snap, gpu_idx) = match ctx.shared.lock() {
                Ok(st) => (st.config.clone(), st.snapshot.clone(), st.selected_gpu),
                Err(_) => return,
            };

            if !cfg.enabled {
                let _ = ShowWindow(hwnd, SW_HIDE);
                return;
            }

            let desired_font_size = cfg.font_size.clamp(11, 32);
            if desired_font_size != ctx.cached_font_size {
                if !ctx.font.is_null() {
                    let _ = DeleteObject(ctx.font);
                }
                ctx.font = create_osd_font(desired_font_size);
                ctx.cached_font_size = desired_font_size;
            }

            let lines = build_lines(&cfg, &snap, gpu_idx);
            let line_gap = 4;

            let mem_dc = CreateCompatibleDC(null_mut());
            let old_font = SelectObject(mem_dc, ctx.font);
            let (win_w, win_h, _) = measure_osd_size(mem_dc, &cfg, &lines, line_gap);
            let _ = SelectObject(mem_dc, old_font);
            let _ = DeleteDC(mem_dc);

            let mons = list_monitors_imp();
            let (mon_l, mon_t, mon_r, mon_b) = mons
                .get(cfg.monitor_index)
                .or_else(|| mons.first())
                .map(|&(l, t, r, b, _)| (l, t, r, b))
                .unwrap_or_else(|| {
                    (
                        0,
                        0,
                        GetSystemMetrics(SM_CXSCREEN).max(640),
                        GetSystemMetrics(SM_CYSCREEN).max(480),
                    )
                });
            let screen_w = (mon_r - mon_l).max(640);
            let screen_h = (mon_b - mon_t).max(480);

            let (x, y) = match cfg.position {
                OsdPosition::TopLeft => (mon_l + cfg.offset_x, mon_t + cfg.offset_y),
                OsdPosition::TopCenter => (mon_l + (screen_w - win_w) / 2, mon_t + cfg.offset_y),
                OsdPosition::TopRight => (mon_r - win_w - cfg.offset_x, mon_t + cfg.offset_y),
                OsdPosition::MiddleLeft => (mon_l + cfg.offset_x, mon_t + (screen_h - win_h) / 2),
                OsdPosition::MiddleRight => (mon_r - win_w - cfg.offset_x, mon_t + (screen_h - win_h) / 2),
                OsdPosition::BottomLeft => (mon_l + cfg.offset_x, mon_b - win_h - cfg.offset_y),
                OsdPosition::BottomCenter => (mon_l + (screen_w - win_w) / 2, mon_b - win_h - cfg.offset_y),
                OsdPosition::BottomRight => (
                    mon_r - win_w - cfg.offset_x,
                    mon_b - win_h - cfg.offset_y,
                ),
            };

            let alpha = ((cfg.opacity_pct.clamp(35, 100) as f32 / 100.0) * 255.0).round() as u8;
            let _ = SetLayeredWindowAttributes(hwnd, 0, alpha, LWA_ALPHA);

            if ctx.last_size != (win_w, win_h) {
                let rgn = CreateRoundRectRgn(0, 0, win_w + 1, win_h + 1, 12, 12);
                if !rgn.is_null() {
                    // Hệ điều hành giữ quyền sở hữu rgn khi SetWindowRgn thành công.
                    if SetWindowRgn(hwnd, rgn, 1) == 0 {
                        let _ = DeleteObject(rgn);
                    }
                }
                ctx.last_size = (win_w, win_h);
            }

            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                x.max(mon_l),
                y.max(mon_t),
                win_w,
                win_h,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            let _ = InvalidateRect(hwnd, null(), 0);
        });
    }

    unsafe fn paint_osd(hwnd: Hwnd) {
        let mut ps: PaintStruct = std::mem::zeroed();
        let hdc = BeginPaint(hwnd, &mut ps);
        if hdc.is_null() {
            return;
        }

        let mut rc = Rect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let _ = GetClientRect(hwnd, &mut rc);
        let w = (rc.right - rc.left).max(1);
        let h = (rc.bottom - rc.top).max(1);

        OSD_CTX.with(|slot| {
            let borrow = slot.borrow();
            let Some(ctx) = borrow.as_ref() else {
                return;
            };

            let (cfg, snap, gpu_idx, fps_hist, cpu_hist, gpu_hist) = match ctx.shared.lock() {
                Ok(st) => (
                    st.config.clone(),
                    st.snapshot.clone(),
                    st.selected_gpu,
                    st.fps_hist.clone(),
                    st.cpu_hist.clone(),
                    st.gpu_hist.clone(),
                ),
                Err(_) => return,
            };

            let lines = build_lines(&cfg, &snap, gpu_idx);
            let line_gap = 4;

            // Vẽ double-buffer vào mem_dc để tránh nhấp nháy.
            let mem_dc = CreateCompatibleDC(hdc);
            let mem_bmp = CreateCompatibleBitmap(hdc, w, h);
            let old_bmp = SelectObject(mem_dc, mem_bmp);
            let old_font = SelectObject(mem_dc, ctx.font);

            let _ = FillRect(mem_dc, &rc, ctx.bg_brush);
            let _ = SetBkMode(mem_dc, TRANSPARENT_BK);

            // Thanh accent mỏng bên trái giống phong cách gọn của RivaTuner/Afterburner.
            let accent_rect = Rect {
                left: 0,
                top: 6,
                right: 3,
                bottom: (h - 6).max(6),
            };
            let _ = FillRect(mem_dc, &accent_rect, ctx.accent_brush);

            let (_, _, line_h) = measure_osd_size(mem_dc, &cfg, &lines, line_gap);
            let mut y = 8;
            let mut sz = Size { cx: 0, cy: 0 };

            for line in &lines {
                let mut x = 12;
                for seg in &line.segments {
                    let wide: Vec<u16> = seg.text.encode_utf16().collect();
                    if !wide.is_empty() {
                        let _ = SetTextColor(mem_dc, seg.color);
                        let _ = TextOutW(mem_dc, x, y, wide.as_ptr(), wide.len() as i32);
                        let _ =
                            GetTextExtentPoint32W(mem_dc, wide.as_ptr(), wide.len() as i32, &mut sz);
                        x += sz.cx;
                    }
                }
                y += line_h + line_gap;
            }

            if cfg.layout == OsdLayout::Graph {
                y += 4;
                let plot_x = 12;
                let plot_w = (w - 24).max(80);
                let plot_h = 26;
                let plot_gap = 5;

                let draw_sparkline = |top: i32, series: &VecDeque<f32>, max_v: f32, color: Colorref| {
                    let r = Rect {
                        left: plot_x,
                        top,
                        right: plot_x + plot_w,
                        bottom: top + plot_h,
                    };
                    let _ = FillRect(mem_dc, &r, ctx.plot_brush);
                    let _ = FrameRect(mem_dc, &r, ctx.border_brush);

                    let mid_y = top + plot_h / 2;
                    let old_pen = SelectObject(mem_dc, ctx.mid_pen);
                    let _ = MoveToEx(mem_dc, plot_x + 1, mid_y, null_mut());
                    let _ = LineTo(mem_dc, plot_x + plot_w - 1, mid_y);
                    let _ = SelectObject(mem_dc, old_pen);

                    if series.len() >= 2 && max_v > 0.0 {
                        let line_pen = CreatePen(0, 2, color);
                        let old_p = SelectObject(mem_dc, line_pen);
                        let n = series.len();
                        let inner_w = (plot_w - 4).max(1) as f32;
                        let inner_h = (plot_h - 4).max(1) as f32;
                        for (idx, &val) in series.iter().enumerate() {
                            let frac_x = idx as f32 / (n - 1) as f32;
                            let frac_y = (val / max_v).clamp(0.0, 1.0);
                            let px = plot_x + 2 + (frac_x * inner_w).round() as i32;
                            let py = top + plot_h - 2 - (frac_y * inner_h).round() as i32;
                            if idx == 0 {
                                let _ = MoveToEx(mem_dc, px, py, null_mut());
                            } else {
                                let _ = LineTo(mem_dc, px, py);
                            }
                        }
                        let _ = SelectObject(mem_dc, old_p);
                        let _ = DeleteObject(line_pen);
                    }
                };

                if cfg.show_fps {
                    let peak = fps_hist
                        .iter()
                        .copied()
                        .fold(120.0f32, f32::max)
                        .max(60.0);
                    draw_sparkline(y, &fps_hist, peak, COL_GREEN);
                    y += plot_h + plot_gap;
                }
                if cfg.show_cpu {
                    draw_sparkline(y, &cpu_hist, 100.0, COL_LABEL_CPU);
                    y += plot_h + plot_gap;
                }
                if cfg.show_gpu {
                    draw_sparkline(y, &gpu_hist, 100.0, COL_LABEL_GPU);
                }
            }

            let _ = BitBlt(hdc, 0, 0, w, h, mem_dc, 0, 0, SRCCOPY);
            let _ = SelectObject(mem_dc, old_font);
            let _ = SelectObject(mem_dc, old_bmp);
            let _ = DeleteObject(mem_bmp);
            let _ = DeleteDC(mem_dc);
        });

        let _ = EndPaint(hwnd, &ps);
        let _ = FW_SEMIBOLD;
    }

    unsafe extern "system" fn osd_wnd_proc(
        hwnd: Hwnd,
        msg: u32,
        w_param: Wparam,
        l_param: Lparam,
    ) -> Lresult {
        match msg {
            WM_ERASEBKGND => 1,
            WM_PAINT => {
                paint_osd(hwnd);
                0
            }
            WM_APP_UPDATE | WM_DISPLAYCHANGE => {
                update_osd_window(hwnd);
                0
            }
            WM_TIMER => {
                if w_param == TOPMOST_TIMER_ID {
                    let enabled = OSD_CTX.with(|slot| {
                        slot.borrow()
                            .as_ref()
                            .and_then(|ctx| ctx.shared.lock().ok().map(|st| st.config.enabled))
                            .unwrap_or(false)
                    });
                    if enabled
                        && (IsWindowVisible(hwnd) == 0 || !GetWindow(hwnd, GW_HWNDPREV).is_null())
                    {
                        let _ = SetWindowPos(
                            hwnd,
                            HWND_TOPMOST,
                            0,
                            0,
                            0,
                            0,
                            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                        );
                    }
                }
                0
            }
            WM_HOTKEY => {
                if w_param as i32 == HOTKEY_ID {
                    OSD_CTX.with(|slot| {
                        let borrow = slot.borrow();
                        if let Some(ctx) = borrow.as_ref() {
                            if let Ok(mut st) = ctx.shared.lock() {
                                st.config.enabled = !st.config.enabled;
                                st.hotkey_toggled = Some(st.config.enabled);
                            }
                            ctx.egui_ctx.request_repaint();
                        }
                    });
                    update_osd_window(hwnd);
                }
                0
            }
            WM_APP_QUIT => {
                let _ = KillTimer(hwnd, TOPMOST_TIMER_ID);
                OSD_CTX.with(|slot| {
                    if let Some(ctx) = slot.borrow().as_ref() {
                        if ctx.hotkey_registered {
                            let _ = UnregisterHotKey(hwnd, HOTKEY_ID);
                        }
                    }
                });
                let _ = DestroyWindow(hwnd);
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, w_param, l_param),
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use eframe::egui;

    use super::OsdConfig;
    use crate::metrics::MetricsSnapshot;

    pub struct OsdHandle;

    impl OsdHandle {
        pub fn start(_egui_ctx: egui::Context, _initial_config: OsdConfig) -> Self {
            Self
        }
        pub fn update_snapshot(&self, _snap: &MetricsSnapshot, _selected_gpu: usize) {}
        pub fn update_config(&self, _config: &OsdConfig) {}
        pub fn config_snapshot(&self) -> OsdConfig {
            OsdConfig::default()
        }
        pub fn selected_gpu(&self) -> usize {
            0
        }
        pub fn set_selected_gpu(&self, _selected_gpu: usize) {}
        pub fn take_hotkey_toggle(&self) -> Option<bool> {
            None
        }
        pub fn graph_series(&self, _cfg: &OsdConfig) -> Vec<(u32, f32, Vec<f32>)> {
            Vec::new()
        }
        pub fn stop(&self) {}
    }
}

pub use imp::OsdHandle;

#[derive(Debug, Clone)]
pub struct MonitorDesc {
    pub index: usize,
    pub label: String,
}

#[cfg(target_os = "windows")]
pub fn list_monitors() -> Vec<MonitorDesc> {
    imp::list_monitors_imp()
        .into_iter()
        .enumerate()
        .map(|(i, (l, t, r, b, primary))| {
            let tag = if primary { " · Chính" } else { "" };
            MonitorDesc {
                index: i,
                label: format!("Màn {} ({}×{}{})", i + 1, r - l, b - t, tag),
            }
        })
        .collect()
}

#[cfg(not(target_os = "windows"))]
pub fn list_monitors() -> Vec<MonitorDesc> {
    vec![MonitorDesc {
        index: 0,
        label: "Màn 1".to_owned(),
    }]
}

#[cfg(target_os = "windows")]
pub fn format_osd_lines(
    cfg: &OsdConfig,
    snap: &crate::metrics::MetricsSnapshot,
    gpu_idx: usize,
) -> Vec<Vec<(String, u32)>> {
    imp::build_lines_export(cfg, snap, gpu_idx)
}

#[cfg(not(target_os = "windows"))]
pub fn format_osd_lines(
    _cfg: &OsdConfig,
    _snap: &crate::metrics::MetricsSnapshot,
    _gpu_idx: usize,
) -> Vec<Vec<(String, u32)>> {
    Vec::new()
}
