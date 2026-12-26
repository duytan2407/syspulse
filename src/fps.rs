//! Đo FPS & Frametime (ms) theo thời gian thực qua Windows ETW (Microsoft-Windows-DXGI):
//! - Đọc sự kiện `Present_Start` (Event ID 42) ở mức hệ điều hành, hoàn toàn không inject DLL
//! - An toàn với game có anti-cheat (EAC, BattlEye, Vanguard...)
//! - Tự động bám theo cửa sổ đang focus (foreground window)

#[derive(Debug, Clone, Copy, Default)]
pub struct FpsSample {
    pub fps: Option<f32>,
    pub fps_1pct_low: Option<f32>,
    pub frametime_ms: Option<f32>,
}

pub(crate) fn compute_fps_from_qpc(timestamps: &[i64], qpc_freq: i64) -> FpsSample {
    if timestamps.len() < 2 || qpc_freq <= 0 {
        return FpsSample::default();
    }
    let first = timestamps[0];
    let last = timestamps[timestamps.len() - 1];
    let span_secs = (last - first) as f64 / qpc_freq as f64;
    if span_secs <= 0.05 {
        return FpsSample::default();
    }

    let fps = ((timestamps.len() - 1) as f64 / span_secs) as f32;
    let frametime_ms = if fps > 0.1 { 1000.0 / fps } else { 0.0 };

    let fps_1pct_low = if timestamps.len() >= 5 {
        let mut deltas_ms: Vec<f64> = timestamps
            .windows(2)
            .filter_map(|w| {
                let dt = (w[1] - w[0]) as f64 * 1000.0 / qpc_freq as f64;
                if dt > 0.05 {
                    Some(dt)
                } else {
                    None
                }
            })
            .collect();
        if deltas_ms.is_empty() {
            None
        } else {
            deltas_ms.sort_by(|a, b| a.total_cmp(b));
            let idx = (deltas_ms.len() - 1).saturating_sub(deltas_ms.len() / 100);
            let slow_ms = deltas_ms[idx];
            if slow_ms > 0.05 {
                Some((1000.0 / slow_ms) as f32)
            } else {
                None
            }
        }
    } else {
        None
    };

    FpsSample {
        fps: Some(fps),
        fps_1pct_low,
        frametime_ms: Some(frametime_ms),
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use std::collections::{HashMap, VecDeque};
    use std::ffi::c_void;
    use std::ptr::null;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};
    use std::thread::{self, JoinHandle};

    use super::FpsSample;

    type Handle = *mut c_void;
    type Hwnd = *mut c_void;
    type TraceHandle = u64;
    type Bool = i32;

    const INVALID_PROCESSTRACE_HANDLE: TraceHandle = u64::MAX;
    const WNODE_FLAG_TRACED_GUID: u32 = 0x0002_0000;
    const EVENT_TRACE_REAL_TIME_MODE: u32 = 0x0000_0100;
    const PROCESS_TRACE_MODE_REAL_TIME: u32 = 0x0000_0100;
    const PROCESS_TRACE_MODE_EVENT_RECORD: u32 = 0x1000_0000;
    const EVENT_TRACE_CONTROL_STOP: u32 = 1;
    const EVENT_CONTROL_CODE_ENABLE_PROVIDER: u32 = 1;
    const TRACE_LEVEL_INFORMATION: u8 = 4;

    const DXGI_EVENT_PRESENT_START: u16 = 42;

    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Eq)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    // Microsoft-Windows-DXGI: {CA11C036-0102-4A2D-A6AD-F03CFED5D3C9}
    const GUID_DXGI: Guid = Guid {
        data1: 0xCA11_C036,
        data2: 0x0102,
        data3: 0x4A2D,
        data4: [0xA6, 0xAD, 0xF0, 0x3C, 0xFE, 0xD5, 0xD3, 0xC9],
    };

    // {9F5B8C11-4E2A-4D88-9F10-5E7A88C10001}
    const GUID_SESSION: Guid = Guid {
        data1: 0x9F5B_8C11,
        data2: 0x4E2A,
        data3: 0x4D88,
        data4: [0x9F, 0x10, 0x5E, 0x7A, 0x88, 0xC1, 0x00, 0x01],
    };

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct WnodeHeader {
        buffer_size: u32,
        provider_id: u32,
        historical_context: u64,
        time_stamp: i64,
        guid: Guid,
        client_context: u32,
        flags: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct EventTraceProperties {
        wnode: WnodeHeader,
        buffer_size: u32,
        minimum_buffers: u32,
        maximum_buffers: u32,
        maximum_file_size: u32,
        log_file_mode: u32,
        flush_timer: u32,
        enable_flags: u32,
        age_limit: i32,
        number_of_buffers: u32,
        free_buffers: u32,
        events_lost: u32,
        buffers_written: u32,
        log_buffers_lost: u32,
        real_time_buffers_lost: u32,
        logger_thread_id: Handle,
        log_file_name_offset: u32,
        logger_name_offset: u32,
    }

    #[repr(C)]
    struct PropertiesWithName {
        props: EventTraceProperties,
        logger_name: [u16; 64],
    }

    #[repr(C)]
    struct TraceLogfileHeader {
        buffer_size: u32,
        version: u32,
        provider_version: u32,
        number_of_processors: u32,
        end_time: i64,
        timer_resolution: u32,
        maximum_file_size: u32,
        log_file_mode: u32,
        buffers_written: u32,
        log_instance_guid: Guid,
        logger_name: *mut u16,
        log_file_name: *mut u16,
        time_zone: [u8; 172],
        boot_time: i64,
        perf_freq: i64,
        start_time: i64,
        reserved_flags: u32,
        buffers_lost: u32,
    }

    #[repr(C)]
    struct EventTraceHeader {
        size: u16,
        field_type_flags: u16,
        version_type_level: u32,
        thread_id: u32,
        process_id: u32,
        time_stamp: i64,
        guid: Guid,
        processor_time: u64,
    }

    #[repr(C)]
    struct EventTrace {
        header: EventTraceHeader,
        instance_id: u32,
        parent_instance_id: u32,
        parent_guid: Guid,
        mof_data: *mut c_void,
        mof_length: u32,
        client_context: u32,
    }

    #[repr(C)]
    struct EventTraceLogfileW {
        log_file_name: *mut u16,
        logger_name: *mut u16,
        current_time: i64,
        buffers_read: u32,
        log_file_mode: u32,
        current_event: EventTrace,
        logfile_header: TraceLogfileHeader,
        buffer_callback: *const c_void,
        buffer_size: u32,
        filled: u32,
        events_lost: u32,
        event_record_callback: Option<unsafe extern "system" fn(*const EventRecord)>,
        is_kernel_trace: u32,
        context: *mut c_void,
    }

    #[repr(C)]
    struct EventDescriptor {
        id: u16,
        version: u8,
        channel: u8,
        level: u8,
        opcode: u8,
        task: u16,
        keyword: u64,
    }

    #[repr(C)]
    struct EventHeader {
        size: u16,
        header_type: u16,
        flags: u16,
        event_property: u16,
        thread_id: u32,
        process_id: u32,
        time_stamp: i64,
        provider_id: Guid,
        event_descriptor: EventDescriptor,
        processor_time: u64,
        activity_id: Guid,
    }

    #[repr(C)]
    struct EventRecord {
        event_header: EventHeader,
        buffer_context: u32,
        extended_data_count: u16,
        user_data_length: u16,
        extended_data: *const c_void,
        user_data: *const c_void,
        user_context: *mut c_void,
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn StartTraceW(
            trace_handle: *mut TraceHandle,
            instance_name: *const u16,
            properties: *mut EventTraceProperties,
        ) -> u32;
        fn ControlTraceW(
            trace_handle: TraceHandle,
            instance_name: *const u16,
            properties: *mut EventTraceProperties,
            control_code: u32,
        ) -> u32;
        fn EnableTraceEx2(
            trace_handle: TraceHandle,
            provider_id: *const Guid,
            control_code: u32,
            level: u8,
            match_any_keyword: u64,
            match_all_keyword: u64,
            timeout: u32,
            enable_parameters: *const c_void,
        ) -> u32;
        fn OpenTraceW(logfile: *mut EventTraceLogfileW) -> TraceHandle;
        fn ProcessTrace(
            handle_array: *const TraceHandle,
            handle_count: u32,
            start_time: *const i64,
            end_time: *const i64,
        ) -> u32;
        fn CloseTrace(trace_handle: TraceHandle) -> u32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn QueryPerformanceCounter(lp_performance_count: *mut i64) -> Bool;
        fn QueryPerformanceFrequency(lp_frequency: *mut i64) -> Bool;
    }

    #[link(name = "user32")]
    extern "system" {
        fn GetForegroundWindow() -> Hwnd;
        fn GetWindowThreadProcessId(hwnd: Hwnd, lpdw_process_id: *mut u32) -> u32;
    }

    struct FpsTracker {
        own_pid: u32,
        qpc_freq: i64,
        frames_by_pid: HashMap<u32, VecDeque<i64>>,
    }

    impl FpsTracker {
        fn new() -> Self {
            let mut freq = 0i64;
            unsafe {
                let _ = QueryPerformanceFrequency(&mut freq);
            }
            Self {
                own_pid: std::process::id(),
                qpc_freq: freq.max(1),
                frames_by_pid: HashMap::new(),
            }
        }

        fn push_frame(&mut self, pid: u32, qpc_ts: i64) {
            if pid == 0 || pid == self.own_pid {
                return;
            }
            let buf = self
                .frames_by_pid
                .entry(pid)
                .or_insert_with(|| VecDeque::with_capacity(256));
            buf.push_back(qpc_ts);
            while buf.len() > 256 {
                buf.pop_front();
            }
        }

        fn sample(&mut self) -> FpsSample {
            let mut now_qpc = 0i64;
            unsafe {
                let _ = QueryPerformanceCounter(&mut now_qpc);
            }
            let window_ticks = (self.qpc_freq as f64 * 1.25) as i64;
            let cutoff = now_qpc.saturating_sub(window_ticks);

            self.frames_by_pid.retain(|_, q| {
                while let Some(&front) = q.front() {
                    if front < cutoff {
                        q.pop_front();
                    } else {
                        break;
                    }
                }
                !q.is_empty()
            });

            let fg_pid = foreground_pid();
            let target_pid = if fg_pid != 0 && fg_pid != self.own_pid {
                if self.frames_by_pid.contains_key(&fg_pid) {
                    Some(fg_pid)
                } else {
                    None
                }
            } else {
                // Nếu đang focus vào chính SysPulse hoặc desktop, lấy tiến trình vừa render gần nhất.
                self.frames_by_pid
                    .iter()
                    .max_by_key(|(_, q)| q.back().copied().unwrap_or(0))
                    .map(|(&pid, _)| pid)
            };

            let Some(pid) = target_pid else {
                return FpsSample::default();
            };
            let Some(q) = self.frames_by_pid.get_mut(&pid) else {
                return FpsSample::default();
            };
            if q.len() < 2 {
                return FpsSample::default();
            }
            let slice = q.make_contiguous();
            super::compute_fps_from_qpc(slice, self.qpc_freq)
        }
    }

    static TRACKER: OnceLock<Arc<Mutex<FpsTracker>>> = OnceLock::new();
    static OWN_PID: AtomicU32 = AtomicU32::new(0);

    fn global_tracker() -> &'static Arc<Mutex<FpsTracker>> {
        TRACKER.get_or_init(|| {
            OWN_PID.store(std::process::id(), Ordering::Relaxed);
            Arc::new(Mutex::new(FpsTracker::new()))
        })
    }

    unsafe extern "system" fn on_event_record(record: *const EventRecord) {
        if record.is_null() {
            return;
        }
        let rec = &*record;
        if rec.event_header.provider_id == GUID_DXGI
            && rec.event_header.event_descriptor.id == DXGI_EVENT_PRESENT_START
        {
            let pid = rec.event_header.process_id;
            if pid == 0 || pid == OWN_PID.load(Ordering::Relaxed) {
                return;
            }
            if let Ok(mut tracker) = global_tracker().lock() {
                tracker.push_frame(pid, rec.event_header.time_stamp);
            }
        }
    }

    fn foreground_pid() -> u32 {
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.is_null() {
                return 0;
            }
            let mut pid = 0u32;
            let _ = GetWindowThreadProcessId(hwnd, &mut pid);
            pid
        }
    }

    fn to_wide_fixed<const N: usize>(s: &str) -> [u16; N] {
        let mut buf = [0u16; N];
        for (i, ch) in s.encode_utf16().take(N - 1).enumerate() {
            buf[i] = ch;
        }
        buf
    }

    fn make_session_props() -> PropertiesWithName {
        let mut props: PropertiesWithName = unsafe { std::mem::zeroed() };
        props.props.wnode.buffer_size = std::mem::size_of::<PropertiesWithName>() as u32;
        props.props.wnode.guid = GUID_SESSION;
        props.props.wnode.client_context = 1; // QPC timestamps
        props.props.wnode.flags = WNODE_FLAG_TRACED_GUID;
        props.props.buffer_size = 16;
        props.props.minimum_buffers = 2;
        props.props.maximum_buffers = 4;
        props.props.log_file_mode = EVENT_TRACE_REAL_TIME_MODE;
        props.props.flush_timer = 1;
        props.props.logger_name_offset = std::mem::size_of::<EventTraceProperties>() as u32;
        props.logger_name = to_wide_fixed::<64>("SysPulseFPS");
        props
    }

    pub struct FpsMonitor {
        session_handle: TraceHandle,
        trace_handle: TraceHandle,
        join_handle: Option<JoinHandle<()>>,
    }

    impl FpsMonitor {
        pub fn start() -> Self {
            let _ = global_tracker();
            let session_name = to_wide_fixed::<64>("SysPulseFPS");

            // Dọn session cũ nếu lần chạy trước bị tắt đột ngột.
            let mut stop_props = make_session_props();
            unsafe {
                let _ = ControlTraceW(
                    0,
                    session_name.as_ptr(),
                    &mut stop_props.props,
                    EVENT_TRACE_CONTROL_STOP,
                );
            }

            let mut props = make_session_props();
            let mut session_handle: TraceHandle = 0;
            let status = unsafe {
                StartTraceW(&mut session_handle, session_name.as_ptr(), &mut props.props)
            };

            if status != 0 || session_handle == 0 {
                return Self {
                    session_handle: 0,
                    trace_handle: INVALID_PROCESSTRACE_HANDLE,
                    join_handle: None,
                };
            }

            let enable_status = unsafe {
                EnableTraceEx2(
                    session_handle,
                    &GUID_DXGI,
                    EVENT_CONTROL_CODE_ENABLE_PROVIDER,
                    TRACE_LEVEL_INFORMATION,
                    0,
                    0,
                    0,
                    null(),
                )
            };

            if enable_status != 0 {
                let mut clean_props = make_session_props();
                unsafe {
                    let _ = ControlTraceW(
                        session_handle,
                        null(),
                        &mut clean_props.props,
                        EVENT_TRACE_CONTROL_STOP,
                    );
                }
                return Self {
                    session_handle: 0,
                    trace_handle: INVALID_PROCESSTRACE_HANDLE,
                    join_handle: None,
                };
            }

            let mut logger_name_buf = to_wide_fixed::<64>("SysPulseFPS");
            let mut logfile: EventTraceLogfileW = unsafe { std::mem::zeroed() };
            logfile.logger_name = logger_name_buf.as_mut_ptr();
            logfile.log_file_mode = PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
            logfile.event_record_callback = Some(on_event_record);

            let trace_handle = unsafe { OpenTraceW(&mut logfile) };
            if trace_handle == INVALID_PROCESSTRACE_HANDLE {
                let mut clean_props = make_session_props();
                unsafe {
                    let _ = ControlTraceW(
                        session_handle,
                        null(),
                        &mut clean_props.props,
                        EVENT_TRACE_CONTROL_STOP,
                    );
                }
                return Self {
                    session_handle: 0,
                    trace_handle: INVALID_PROCESSTRACE_HANDLE,
                    join_handle: None,
                };
            }

            let join_handle = thread::Builder::new()
                .name("syspulse-etw-fps".to_owned())
                .spawn(move || unsafe {
                    let handles = [trace_handle];
                    let _ = ProcessTrace(handles.as_ptr(), 1, null(), null());
                })
                .ok();

            Self {
                session_handle,
                trace_handle,
                join_handle,
            }
        }

        pub fn sample(&self) -> FpsSample {
            if self.session_handle == 0 {
                return FpsSample::default();
            }
            if let Ok(mut tracker) = global_tracker().lock() {
                tracker.sample()
            } else {
                FpsSample::default()
            }
        }

        pub fn stop(&mut self) {
            if self.session_handle != 0 {
                let mut props = make_session_props();
                unsafe {
                    let _ = ControlTraceW(
                        self.session_handle,
                        null(),
                        &mut props.props,
                        EVENT_TRACE_CONTROL_STOP,
                    );
                }
                self.session_handle = 0;
            }
            if self.trace_handle != INVALID_PROCESSTRACE_HANDLE {
                unsafe {
                    let _ = CloseTrace(self.trace_handle);
                }
                self.trace_handle = INVALID_PROCESSTRACE_HANDLE;
            }
            // Không chờ ProcessTrace() flush để tránh làm chậm khi đóng ứng dụng.
            let _ = self.join_handle.take();
        }
    }

    impl Drop for FpsMonitor {
        fn drop(&mut self) {
            self.stop();
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::FpsSample;

    pub struct FpsMonitor;

    impl FpsMonitor {
        pub fn start() -> Self {
            Self
        }
        pub fn sample(&self) -> FpsSample {
            FpsSample::default()
        }
        pub fn stop(&mut self) {}
    }
}

pub use imp::FpsMonitor;

#[cfg(test)]
mod tests {
    use super::compute_fps_from_qpc;

    #[test]
    fn test_compute_fps_steady_60fps() {
        let freq = 10_000_000i64; // 10 MHz QPC
        let step = freq / 60;
        let ts: Vec<i64> = (0..61).map(|i| i * step).collect();
        let sample = compute_fps_from_qpc(&ts, freq);
        let fps = sample.fps.unwrap();
        assert!((fps - 60.0).abs() < 0.5, "expected ~60 fps, got {fps}");
        let low = sample.fps_1pct_low.unwrap();
        assert!((low - 60.0).abs() < 0.5, "expected ~60 1% low, got {low}");
    }

    #[test]
    fn test_compute_fps_with_spike() {
        let freq = 10_000_000i64;
        let step = freq / 100; // 10ms per frame
        let mut ts = Vec::new();
        let mut cur = 0i64;
        for i in 0..50 {
            ts.push(cur);
            cur += if i == 25 { step * 4 } else { step }; // one 40ms spike (25 FPS)
        }
        let sample = compute_fps_from_qpc(&ts, freq);
        assert!(sample.fps.unwrap() > 80.0);
        assert!((sample.fps_1pct_low.unwrap() - 25.0).abs() < 1.0);
    }
}
