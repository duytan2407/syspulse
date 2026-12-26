//! Icon khay hệ thống (System Tray) viết thuần Rust qua Win32 Shell_NotifyIconW.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    ShowWindow,
    ToggleOsd,
    Exit,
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

    use super::TrayAction;

    type Hwnd = *mut c_void;
    type Hinstance = *mut c_void;
    type Hicon = *mut c_void;
    type Hmenu = *mut c_void;
    type Bool = i32;
    type Lresult = isize;
    type Wparam = usize;
    type Lparam = isize;

    const WM_DESTROY: u32 = 0x0002;
    const WM_COMMAND: u32 = 0x0111;
    const WM_LBUTTONUP: u32 = 0x0202;
    const WM_LBUTTONDBLCLK: u32 = 0x0203;
    const WM_RBUTTONUP: u32 = 0x0205;
    const WM_APP: u32 = 0x8000;
    const WM_TRAY_ICON: u32 = WM_APP + 10;
    const WM_TRAY_QUIT: u32 = WM_APP + 11;

    const NIM_ADD: u32 = 0x0000_0000;
    const NIM_DELETE: u32 = 0x0000_0002;
    const NIF_MESSAGE: u32 = 0x0000_0001;
    const NIF_ICON: u32 = 0x0000_0002;
    const NIF_TIP: u32 = 0x0000_0004;

    const MF_STRING: u32 = 0x0000_0000;
    const MF_SEPARATOR: u32 = 0x0000_0800;
    const TPM_RIGHTBUTTON: u32 = 0x0002;

    const ID_MENU_SHOW: usize = 1001;
    const ID_MENU_OSD: usize = 1002;
    const ID_MENU_EXIT: usize = 1003;

    #[repr(C)]
    struct WndClassExW {
        cb_size: u32,
        style: u32,
        lpfn_wnd_proc: Option<unsafe extern "system" fn(Hwnd, u32, Wparam, Lparam) -> Lresult>,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: Hinstance,
        h_icon: Hicon,
        h_cursor: *mut c_void,
        hbr_background: *mut c_void,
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
    struct NotifyIconDataW {
        cb_size: u32,
        hwnd: Hwnd,
        u_id: u32,
        u_flags: u32,
        u_callback_message: u32,
        h_icon: Hicon,
        sz_tip: [u16; 128],
        dw_state: u32,
        dw_state_mask: u32,
        sz_info: [u16; 256],
        u_timeout_or_version: u32,
        sz_info_title: [u16; 64],
        dw_info_flags: u32,
        guid_item: [u8; 16],
        h_balloon_icon: Hicon,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(lp_module_name: *const u16) -> Hinstance;
    }

    #[link(name = "shell32")]
    extern "system" {
        fn Shell_NotifyIconW(dw_message: u32, lp_data: *const NotifyIconDataW) -> Bool;
    }

    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassExW(wc: *const WndClassExW) -> u16;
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
        fn PostMessageW(hwnd: Hwnd, msg: u32, w_param: Wparam, l_param: Lparam) -> Bool;
        fn PostQuitMessage(exit_code: i32);
        fn GetMessageW(lp_msg: *mut Msg, hwnd: Hwnd, min: u32, max: u32) -> Bool;
        fn TranslateMessage(lp_msg: *const Msg) -> Bool;
        fn DispatchMessageW(lp_msg: *const Msg) -> Lresult;
        fn LoadIconW(h_instance: Hinstance, lp_icon_name: *const u16) -> Hicon;
        fn CreatePopupMenu() -> Hmenu;
        fn AppendMenuW(h_menu: Hmenu, u_flags: u32, u_id_new_item: usize, lp_new_item: *const u16) -> Bool;
        fn TrackPopupMenu(
            h_menu: Hmenu,
            u_flags: u32,
            x: i32,
            y: i32,
            n_reserved: i32,
            hwnd: Hwnd,
            prc_rect: *const c_void,
        ) -> Bool;
        fn DestroyMenu(h_menu: Hmenu) -> Bool;
        fn GetCursorPos(lp_point: *mut Point) -> Bool;
        fn SetForegroundWindow(hwnd: Hwnd) -> Bool;
        fn FindWindowW(lp_class_name: *const u16, lp_window_name: *const u16) -> Hwnd;
        fn ShowWindow(hwnd: Hwnd, n_cmd_show: i32) -> Bool;
    }

    struct TrayCtx {
        actions: Arc<Mutex<VecDeque<TrayAction>>>,
        egui_ctx: egui::Context,
    }

    thread_local! {
        static TRAY_CTX: RefCell<Option<TrayCtx>> = const { RefCell::new(None) };
    }

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn push_action(act: TrayAction) {
        TRAY_CTX.with(|slot| {
            if let Some(ctx) = slot.borrow().as_ref() {
                if let Ok(mut q) = ctx.actions.lock() {
                    q.push_back(act);
                }
                ctx.egui_ctx.request_repaint();
            }
        });
    }

    unsafe fn show_main_window_now() {
        let title = to_wide("SysPulse — Giám sát CPU & GPU");
        let main_hwnd = FindWindowW(null(), title.as_ptr());
        if !main_hwnd.is_null() {
            let _ = ShowWindow(main_hwnd, 9 /* SW_RESTORE */);
            let _ = SetForegroundWindow(main_hwnd);
        }
    }

    pub struct TrayHandle {
        actions: Arc<Mutex<VecDeque<TrayAction>>>,
        hwnd_raw: Arc<AtomicIsize>,
        join_handle: Option<JoinHandle<()>>,
    }

    impl TrayHandle {
        pub fn start(egui_ctx: egui::Context) -> Self {
            let actions = Arc::new(Mutex::new(VecDeque::new()));
            let hwnd_raw = Arc::new(AtomicIsize::new(0));
            let act_c = Arc::clone(&actions);
            let hwnd_c = Arc::clone(&hwnd_raw);

            let join_handle = thread::Builder::new()
                .name("syspulse-tray".to_owned())
                .spawn(move || run_tray_thread(act_c, hwnd_c, egui_ctx))
                .ok();

            Self {
                actions,
                hwnd_raw,
                join_handle,
            }
        }

        pub fn poll_action(&self) -> Option<TrayAction> {
            self.actions.lock().ok()?.pop_front()
        }

        pub fn stop(&mut self) {
            let raw = self.hwnd_raw.load(Ordering::Acquire);
            if raw != 0 {
                unsafe {
                    let _ = PostMessageW(raw as Hwnd, WM_TRAY_QUIT, 0, 0);
                }
            }
            if let Some(h) = self.join_handle.take() {
                let _ = h.join();
            }
        }
    }

    impl Drop for TrayHandle {
        fn drop(&mut self) {
            self.stop();
        }
    }

    fn run_tray_thread(
        actions: Arc<Mutex<VecDeque<TrayAction>>>,
        hwnd_raw: Arc<AtomicIsize>,
        egui_ctx: egui::Context,
    ) {
        unsafe {
            let h_inst = GetModuleHandleW(null());
            let cls = to_wide("SysPulseTrayCls");
            let wc = WndClassExW {
                cb_size: std::mem::size_of::<WndClassExW>() as u32,
                style: 0,
                lpfn_wnd_proc: Some(tray_wnd_proc),
                cb_cls_extra: 0,
                cb_wnd_extra: 0,
                h_instance: h_inst,
                h_icon: null_mut(),
                h_cursor: null_mut(),
                hbr_background: null_mut(),
                lpsz_menu_name: null(),
                lpsz_class_name: cls.as_ptr(),
                h_icon_sm: null_mut(),
            };
            let _ = RegisterClassExW(&wc);

            let hwnd = CreateWindowExW(
                0,
                cls.as_ptr(),
                cls.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                h_inst,
                null_mut(),
            );
            if hwnd.is_null() {
                return;
            }

            TRAY_CTX.with(|slot| {
                *slot.borrow_mut() = Some(TrayCtx { actions, egui_ctx });
            });
            hwnd_raw.store(hwnd as isize, Ordering::Release);

            // Tải icon nhúng ID=1 (fallback về IDI_APPLICATION = 32512).
            let mut icon = LoadIconW(h_inst, 1usize as *const u16);
            if icon.is_null() {
                icon = LoadIconW(null_mut(), 32512usize as *const u16);
            }

            let mut nid: NotifyIconDataW = std::mem::zeroed();
            nid.cb_size = std::mem::size_of::<NotifyIconDataW>() as u32;
            nid.hwnd = hwnd;
            nid.u_id = 1;
            nid.u_flags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
            nid.u_callback_message = WM_TRAY_ICON;
            nid.h_icon = icon;
            let tip = "SysPulse — Giám sát CPU, GPU & FPS";
            for (i, ch) in tip.encode_utf16().take(127).enumerate() {
                nid.sz_tip[i] = ch;
            }
            let _ = Shell_NotifyIconW(NIM_ADD, &nid);

            let mut msg: Msg = std::mem::zeroed();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            hwnd_raw.store(0, Ordering::Release);
            TRAY_CTX.with(|slot| {
                *slot.borrow_mut() = None;
            });
        }
    }

    unsafe extern "system" fn tray_wnd_proc(
        hwnd: Hwnd,
        msg: u32,
        w_param: Wparam,
        l_param: Lparam,
    ) -> Lresult {
        match msg {
            WM_TRAY_ICON => {
                let event = (l_param as u32) & 0xFFFF;
                if event == WM_LBUTTONUP || event == WM_LBUTTONDBLCLK {
                    show_main_window_now();
                    push_action(TrayAction::ShowWindow);
                } else if event == WM_RBUTTONUP {
                    let menu = CreatePopupMenu();
                    if !menu.is_null() {
                        let s_show = to_wide("Mở SysPulse");
                        let s_osd = to_wide("Bật / Tắt OSD (Ctrl+Shift+O)");
                        let s_exit = to_wide("Thoát hẳn");
                        let _ = AppendMenuW(menu, MF_STRING, ID_MENU_SHOW, s_show.as_ptr());
                        let _ = AppendMenuW(menu, MF_STRING, ID_MENU_OSD, s_osd.as_ptr());
                        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, null());
                        let _ = AppendMenuW(menu, MF_STRING, ID_MENU_EXIT, s_exit.as_ptr());

                        let mut pt = Point { x: 0, y: 0 };
                        let _ = GetCursorPos(&mut pt);
                        let _ = SetForegroundWindow(hwnd);
                        let _ = TrackPopupMenu(menu, TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, null());
                        let _ = DestroyMenu(menu);
                    }
                }
                0
            }
            WM_COMMAND => {
                match w_param & 0xFFFF {
                    ID_MENU_SHOW => {
                        show_main_window_now();
                        push_action(TrayAction::ShowWindow);
                    }
                    ID_MENU_OSD => push_action(TrayAction::ToggleOsd),
                    ID_MENU_EXIT => push_action(TrayAction::Exit),
                    _ => {}
                }
                0
            }
            WM_TRAY_QUIT => {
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

    use super::TrayAction;

    pub struct TrayHandle;

    impl TrayHandle {
        pub fn start(_egui_ctx: egui::Context) -> Self {
            Self
        }
        pub fn poll_action(&self) -> Option<TrayAction> {
            None
        }
        pub fn stop(&mut self) {}
    }
}

pub use imp::TrayHandle;
