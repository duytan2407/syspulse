//! Ghi dữ liệu OSD vào Shared Memory (`Local\SysPulseOSD_v1`) và tự động nạp
//! `syspulse_hook.dll` vào game đang chạy chế độ Exclusive Fullscreen (DX11/DX12).

pub const SHARED_MEM_MAGIC: u32 = 0x5350_4F53; // "SPOS"
pub const SHARED_MEM_VERSION: u32 = 2;
pub const MAX_OSD_LINES: usize = 8;
pub const MAX_OSD_SEGS: usize = 8;
pub const MAX_SEG_TEXT: usize = 48;
pub const MAX_OSD_GRAPHS: usize = 3;
pub const MAX_GRAPH_POINTS: usize = 48;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SharedSegment {
    pub color_rgb: u32,
    pub len: u32,
    pub text: [u8; MAX_SEG_TEXT],
}

impl Default for SharedSegment {
    fn default() -> Self {
        Self {
            color_rgb: 0,
            len: 0,
            text: [0; MAX_SEG_TEXT],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SharedOsdLine {
    pub seg_count: u32,
    pub segs: [SharedSegment; MAX_OSD_SEGS],
}

impl Default for SharedOsdLine {
    fn default() -> Self {
        Self {
            seg_count: 0,
            segs: [SharedSegment::default(); MAX_OSD_SEGS],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SharedGraph {
    pub color_rgb: u32,
    pub max_val: f32,
    pub len: u32,
    pub values: [f32; MAX_GRAPH_POINTS],
}

impl Default for SharedGraph {
    fn default() -> Self {
        Self {
            color_rgb: 0,
            max_val: 100.0,
            len: 0,
            values: [0.0; MAX_GRAPH_POINTS],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SharedOsdData {
    pub magic: u32,
    pub version: u32,
    pub seq: u64,
    pub enabled: u32,
    pub position: u32,
    pub font_size: i32,
    pub opacity_pct: u32,
    pub offset_x: i32,
    pub offset_y: i32,
    pub line_count: u32,
    pub lines: [SharedOsdLine; MAX_OSD_LINES],
    pub graph_count: u32,
    pub graphs: [SharedGraph; MAX_OSD_GRAPHS],
}

#[cfg(target_os = "windows")]
mod imp {
    use std::collections::HashSet;
    use std::ffi::c_void;
    use std::path::PathBuf;
    use std::ptr::{null, null_mut};

    use super::{
        SharedGraph, SharedOsdData, SharedOsdLine, SharedSegment, MAX_GRAPH_POINTS,
        MAX_OSD_GRAPHS, MAX_OSD_LINES, MAX_OSD_SEGS, MAX_SEG_TEXT, SHARED_MEM_MAGIC,
        SHARED_MEM_VERSION,
    };
    use crate::overlay::{OsdConfig, OsdPosition};

    static HOOK_DLL_BYTES: &[u8] = include_bytes!("../hook/target/release/syspulse_hook.dll");

    type Handle = *mut c_void;
    type Hwnd = *mut c_void;
    type Hmonitor = *mut c_void;
    type Hmodule = *mut c_void;
    type Bool = i32;

    const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;
    const PAGE_READWRITE: u32 = 0x04;
    const FILE_MAP_WRITE: u32 = 0x0002;
    const MEM_COMMIT: u32 = 0x1000;
    const MEM_RESERVE: u32 = 0x2000;
    const MEM_RELEASE: u32 = 0x8000;
    const MONITOR_DEFAULTTONEAREST: u32 = 2;

    const PROCESS_CREATE_THREAD: u32 = 0x0002;
    const PROCESS_VM_OPERATION: u32 = 0x0008;
    const PROCESS_VM_READ: u32 = 0x0010;
    const PROCESS_VM_WRITE: u32 = 0x0020;
    const PROCESS_QUERY_INFORMATION: u32 = 0x0400;

    #[repr(C)]
    struct SecurityAttributes {
        n_length: u32,
        lp_security_descriptor: *mut c_void,
        b_inherit_handle: Bool,
    }

    #[repr(C)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    struct MonitorInfo {
        cb_size: u32,
        rc_monitor: Rect,
        rc_work: Rect,
        dw_flags: u32,
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn InitializeSecurityDescriptor(p_security_descriptor: *mut c_void, dw_revision: u32)
            -> Bool;
        fn SetSecurityDescriptorDacl(
            p_security_descriptor: *mut c_void,
            b_dacl_present: Bool,
            p_dacl: *mut c_void,
            b_dacl_defaulted: Bool,
        ) -> Bool;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateFileMappingW(
            h_file: Handle,
            lp_file_mapping_attributes: *mut SecurityAttributes,
            fl_protect: u32,
            dw_maximum_size_high: u32,
            dw_maximum_size_low: u32,
            lp_name: *const u16,
        ) -> Handle;
        fn MapViewOfFile(
            h_file_mapping_object: Handle,
            dw_desired_access: u32,
            dw_file_offset_high: u32,
            dw_file_offset_low: u32,
            dw_number_of_bytes_to_map: usize,
        ) -> *mut c_void;
        fn UnmapViewOfFile(lp_base_address: *const c_void) -> Bool;
        fn CloseHandle(h_object: Handle) -> Bool;
        fn OpenProcess(dw_desired_access: u32, b_inherit_handle: Bool, dw_process_id: u32) -> Handle;
        fn IsWow64Process(h_process: Handle, wow64_process: *mut Bool) -> Bool;
        fn QueryFullProcessImageNameW(
            h_process: Handle,
            dw_flags: u32,
            lp_exe_name: *mut u16,
            lpdw_size: *mut u32,
        ) -> Bool;
        fn VirtualAllocEx(
            h_process: Handle,
            lp_address: *mut c_void,
            dw_size: usize,
            fl_allocation_type: u32,
            fl_protect: u32,
        ) -> *mut c_void;
        fn VirtualFreeEx(
            h_process: Handle,
            lp_address: *mut c_void,
            dw_size: usize,
            dw_free_type: u32,
        ) -> Bool;
        fn WriteProcessMemory(
            h_process: Handle,
            lp_base_address: *mut c_void,
            lp_buffer: *const c_void,
            n_size: usize,
            lp_number_of_bytes_written: *mut usize,
        ) -> Bool;
        fn CreateRemoteThread(
            h_process: Handle,
            lp_thread_attributes: *const c_void,
            dw_stack_size: usize,
            lp_start_address: *const c_void,
            lp_parameter: *mut c_void,
            dw_creation_flags: u32,
            lp_thread_id: *mut u32,
        ) -> Handle;
        fn WaitForSingleObject(h_handle: Handle, dw_milliseconds: u32) -> u32;
        fn GetModuleHandleW(lp_module_name: *const u16) -> Hmodule;
        fn GetProcAddress(h_module: Hmodule, lp_proc_name: *const u8) -> *const c_void;
    }

    #[link(name = "user32")]
    extern "system" {
        fn GetForegroundWindow() -> Hwnd;
        fn GetWindowThreadProcessId(hwnd: Hwnd, lpdw_process_id: *mut u32) -> u32;
        fn GetWindowRect(hwnd: Hwnd, lp_rect: *mut Rect) -> Bool;
        fn MonitorFromWindow(hwnd: Hwnd, dw_flags: u32) -> Hmonitor;
        fn GetMonitorInfoW(h_monitor: Hmonitor, lpmi: *mut MonitorInfo) -> Bool;
    }

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn ensure_hook_dll_on_disk() -> Option<PathBuf> {
        let mut candidates = Vec::new();
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                candidates.push(dir.join("syspulse_hook.dll"));
            }
        }
        candidates.push(std::env::temp_dir().join("syspulse_hook.dll"));

        for path in candidates {
            let needs_write = match std::fs::metadata(&path) {
                Ok(m) => m.len() != HOOK_DLL_BYTES.len() as u64,
                Err(_) => true,
            };
            if !needs_write || std::fs::write(&path, HOOK_DLL_BYTES).is_ok() {
                return Some(path);
            }
        }
        None
    }

    pub struct SharedOsdBridge {
        mapping: Handle,
        view: *mut SharedOsdData,
        seq: u64,
        dll_path: Option<PathBuf>,
        injected_pids: HashSet<u32>,
        skipped_pids: HashSet<u32>,
        pub status_note: Option<String>,
    }

    unsafe impl Send for SharedOsdBridge {}

    impl SharedOsdBridge {
        pub fn new() -> Self {
            unsafe {
                // Tạo Security Descriptor với NULL DACL để game chạy non-Admin vẫn đọc được.
                let mut sd = [0u8; 64];
                let mut sa = SecurityAttributes {
                    n_length: std::mem::size_of::<SecurityAttributes>() as u32,
                    lp_security_descriptor: null_mut(),
                    b_inherit_handle: 0,
                };
                if InitializeSecurityDescriptor(sd.as_mut_ptr() as *mut c_void, 1) != 0
                    && SetSecurityDescriptorDacl(sd.as_mut_ptr() as *mut c_void, 1, null_mut(), 0)
                        != 0
                {
                    sa.lp_security_descriptor = sd.as_mut_ptr() as *mut c_void;
                }

                let name = to_wide("Local\\SysPulseOSD_v1");
                let mapping = CreateFileMappingW(
                    INVALID_HANDLE_VALUE,
                    &mut sa,
                    PAGE_READWRITE,
                    0,
                    std::mem::size_of::<SharedOsdData>() as u32,
                    name.as_ptr(),
                );
                let mut view: *mut SharedOsdData = null_mut();
                if !mapping.is_null() {
                    let ptr = MapViewOfFile(
                        mapping,
                        FILE_MAP_WRITE,
                        0,
                        0,
                        std::mem::size_of::<SharedOsdData>(),
                    );
                    if !ptr.is_null() {
                        view = ptr as *mut SharedOsdData;
                        std::ptr::write_bytes(view, 0, 1);
                        (*view).magic = SHARED_MEM_MAGIC;
                        (*view).version = SHARED_MEM_VERSION;
                    }
                }

                Self {
                    mapping,
                    view,
                    seq: 1,
                    dll_path: ensure_hook_dll_on_disk(),
                    injected_pids: HashSet::new(),
                    skipped_pids: HashSet::new(),
                    status_note: None,
                }
            }
        }

        pub fn publish_lines(
            &mut self,
            cfg: &OsdConfig,
            lines: &[Vec<(String, u32)>],
            graphs: &[(u32, f32, Vec<f32>)],
        ) {
            if self.view.is_null() {
                return;
            }
            self.seq = self.seq.wrapping_add(1);
            unsafe {
                let dst = &mut *self.view;
                dst.magic = SHARED_MEM_MAGIC;
                dst.version = SHARED_MEM_VERSION;
                dst.enabled = u32::from(cfg.enabled && cfg.fullscreen_hook);
                dst.position = match cfg.position {
                    OsdPosition::TopLeft => 0,
                    OsdPosition::TopCenter => 1,
                    OsdPosition::TopRight => 2,
                    OsdPosition::MiddleLeft => 3,
                    OsdPosition::MiddleRight => 4,
                    OsdPosition::BottomLeft => 5,
                    OsdPosition::BottomCenter => 6,
                    OsdPosition::BottomRight => 7,
                };
                dst.font_size = cfg.font_size;
                dst.opacity_pct = cfg.opacity_pct as u32;
                dst.offset_x = cfg.offset_x;
                dst.offset_y = cfg.offset_y;

                let count = lines.len().min(MAX_OSD_LINES);
                dst.line_count = count as u32;
                for (i, line) in lines.iter().take(count).enumerate() {
                    let mut sh_line = SharedOsdLine::default();
                    let seg_count = line.len().min(MAX_OSD_SEGS);
                    sh_line.seg_count = seg_count as u32;
                    for (j, (text, color)) in line.iter().take(seg_count).enumerate() {
                        let mut sh_seg = SharedSegment::default();
                        sh_seg.color_rgb = *color;
                        let bytes = text.as_bytes();
                        let copy_len = bytes.len().min(MAX_SEG_TEXT);
                        sh_seg.len = copy_len as u32;
                        sh_seg.text[..copy_len].copy_from_slice(&bytes[..copy_len]);
                        sh_line.segs[j] = sh_seg;
                    }
                    dst.lines[i] = sh_line;
                }

                let g_count = graphs.len().min(MAX_OSD_GRAPHS);
                dst.graph_count = g_count as u32;
                for (i, (color, max_v, vals)) in graphs.iter().take(g_count).enumerate() {
                    let mut sg = SharedGraph::default();
                    sg.color_rgb = *color;
                    sg.max_val = *max_v;
                    let n = vals.len().min(MAX_GRAPH_POINTS);
                    let start = vals.len().saturating_sub(n);
                    sg.len = n as u32;
                    for (k, &v) in vals[start..].iter().enumerate() {
                        sg.values[k] = v;
                    }
                    dst.graphs[i] = sg;
                }

                std::sync::atomic::fence(std::sync::atomic::Ordering::Release);
                dst.seq = self.seq;
            }
        }

        pub fn publish_snapshot(
            &mut self,
            cfg: &OsdConfig,
            snap: &crate::metrics::MetricsSnapshot,
            selected_gpu: usize,
            graphs: &[(u32, f32, Vec<f32>)],
        ) {
            if cfg.fullscreen_hook {
                let lines = crate::overlay::format_osd_lines(cfg, snap, selected_gpu);
                self.publish_lines(cfg, &lines, graphs);
                self.maybe_inject_foreground(cfg);
            }
        }

        pub fn maybe_inject_foreground(&mut self, cfg: &OsdConfig) {
            if !cfg.enabled || !cfg.fullscreen_hook {
                return;
            }
            let Some(dll_path) = self.dll_path.as_ref() else {
                self.status_note = Some("Không ghi được syspulse_hook.dll".to_owned());
                return;
            };

            unsafe {
                let hwnd = GetForegroundWindow();
                if hwnd.is_null() {
                    return;
                }
                let mut pid = 0u32;
                let _ = GetWindowThreadProcessId(hwnd, &mut pid);
                if pid == 0
                    || pid == std::process::id()
                    || self.injected_pids.contains(&pid)
                    || self.skipped_pids.contains(&pid)
                {
                    return;
                }

                // Chỉ tự động hook khi cửa sổ đang phủ toàn màn hình (Exclusive / Borderless Fullscreen).
                let mut w_rect = Rect {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                };
                if GetWindowRect(hwnd, &mut w_rect) == 0 {
                    return;
                }
                let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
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
                if GetMonitorInfoW(hmon, &mut mi) == 0 {
                    return;
                }
                let is_fullscreen = w_rect.left <= mi.rc_monitor.left
                    && w_rect.top <= mi.rc_monitor.top
                    && w_rect.right >= mi.rc_monitor.right
                    && w_rect.bottom >= mi.rc_monitor.bottom;
                if !is_fullscreen {
                    return;
                }

                let access = PROCESS_CREATE_THREAD
                    | PROCESS_VM_OPERATION
                    | PROCESS_VM_READ
                    | PROCESS_VM_WRITE
                    | PROCESS_QUERY_INFORMATION;
                let h_proc = OpenProcess(access, 0, pid);
                if h_proc.is_null() {
                    self.skipped_pids.insert(pid);
                    return;
                }

                let mut exe_buf = [0u16; 512];
                let mut exe_len = exe_buf.len() as u32;
                let exe_name = if QueryFullProcessImageNameW(h_proc, 0, exe_buf.as_mut_ptr(), &mut exe_len) != 0 {
                    let s = String::from_utf16_lossy(&exe_buf[..exe_len as usize]);
                    s.rsplit('\\').next().unwrap_or(&s).to_owned()
                } else {
                    String::new()
                };

                let lower = exe_name.to_ascii_lowercase();
                const EXCLUDED: &[&str] = &[
                    "explorer.exe",
                    "dwm.exe",
                    "shellexperiencehost.exe",
                    "searchhost.exe",
                    "startmenuexperiencehost.exe",
                    "applicationframehost.exe",
                    "lockapp.exe",
                    "chrome.exe",
                    "msedge.exe",
                    "firefox.exe",
                    "brave.exe",
                    "opera.exe",
                    "discord.exe",
                    "code.exe",
                    "devenv.exe",
                    "windowsterminal.exe",
                    "powershell.exe",
                    "cmd.exe",
                    "taskmgr.exe",
                    "vlc.exe",
                ];
                if EXCLUDED.iter().any(|&ex| lower == ex) {
                    CloseHandle(h_proc);
                    self.skipped_pids.insert(pid);
                    return;
                }

                let mut is_wow64 = 0;
                if IsWow64Process(h_proc, &mut is_wow64) != 0 && is_wow64 != 0 {
                    CloseHandle(h_proc);
                    self.skipped_pids.insert(pid);
                    self.status_note = Some(format!("{exe_name} là app 32-bit (chỉ hỗ trợ 64-bit)"));
                    return;
                }

                let dll_wide = to_wide(&dll_path.to_string_lossy());
                let byte_len = dll_wide.len() * 2;
                let remote_mem =
                    VirtualAllocEx(h_proc, null_mut(), byte_len, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
                if remote_mem.is_null() {
                    CloseHandle(h_proc);
                    self.skipped_pids.insert(pid);
                    return;
                }

                let mut written = 0usize;
                let ok_write = WriteProcessMemory(
                    h_proc,
                    remote_mem,
                    dll_wide.as_ptr() as *const c_void,
                    byte_len,
                    &mut written,
                );
                if ok_write == 0 {
                    VirtualFreeEx(h_proc, remote_mem, 0, MEM_RELEASE);
                    CloseHandle(h_proc);
                    self.skipped_pids.insert(pid);
                    return;
                }

                let k32 = GetModuleHandleW(to_wide("kernel32.dll").as_ptr());
                let load_lib = GetProcAddress(k32, b"LoadLibraryW\0".as_ptr());
                if load_lib.is_null() {
                    VirtualFreeEx(h_proc, remote_mem, 0, MEM_RELEASE);
                    CloseHandle(h_proc);
                    return;
                }

                let h_thread = CreateRemoteThread(
                    h_proc,
                    null(),
                    0,
                    load_lib,
                    remote_mem,
                    0,
                    null_mut(),
                );
                if !h_thread.is_null() {
                    let _ = WaitForSingleObject(h_thread, 2500);
                    CloseHandle(h_thread);
                    self.injected_pids.insert(pid);
                    self.status_note = Some(format!("✓ Đã hook DX11/DX12 vào {exe_name} (PID {pid})"));
                } else {
                    self.skipped_pids.insert(pid);
                    self.status_note = Some(format!("Không thể hook {exe_name} (bị Anti-Cheat chặn?)"));
                }

                VirtualFreeEx(h_proc, remote_mem, 0, MEM_RELEASE);
                CloseHandle(h_proc);
            }
        }
    }

    impl Drop for SharedOsdBridge {
        fn drop(&mut self) {
            unsafe {
                if !self.view.is_null() {
                    (*self.view).enabled = 0;
                    (*self.view).seq = self.seq.wrapping_add(1);
                    UnmapViewOfFile(self.view as *const c_void);
                    self.view = null_mut();
                }
                if !self.mapping.is_null() {
                    CloseHandle(self.mapping);
                    self.mapping = null_mut();
                }
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::OsdConfig;

    pub struct SharedOsdBridge {
        pub status_note: Option<String>,
    }

    impl SharedOsdBridge {
        pub fn new() -> Self {
            Self { status_note: None }
        }
        pub fn publish_lines(
            &mut self,
            _cfg: &OsdConfig,
            _lines: &[Vec<(String, u32)>],
            _graphs: &[(u32, f32, Vec<f32>)],
        ) {
        }
        pub fn maybe_inject_foreground(&mut self, _cfg: &OsdConfig) {}
        pub fn publish_snapshot(
            &mut self,
            _cfg: &OsdConfig,
            _snap: &crate::metrics::MetricsSnapshot,
            _selected_gpu: usize,
            _graphs: &[(u32, f32, Vec<f32>)],
        ) {
        }
    }
}

pub use imp::SharedOsdBridge;
