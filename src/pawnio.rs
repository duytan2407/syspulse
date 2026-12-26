//! Đọc trực tiếp nhiệt độ & công suất CPU Intel từ thanh ghi MSR/RAPL
//! thông qua driver đã ký số PawnIO (không cần mở LibreHardwareMonitor).

#[cfg(target_os = "windows")]
mod imp {
    use std::ffi::{c_char, c_void};
    use std::path::Path;
    use std::time::Instant;

    use libloading::Library;

    const INTEL_MSR_MODULE: &[u8] = include_bytes!("../assets/IntelMSR.bin");

    const MSR_IA32_THERM_STATUS: u64 = 0x19C;
    const MSR_IA32_TEMPERATURE_TARGET: u64 = 0x1A2;
    const MSR_IA32_PACKAGE_THERM_STATUS: u64 = 0x1B1;
    const MSR_RAPL_POWER_UNIT: u64 = 0x606;
    const MSR_PKG_ENERGY_STATUS: u64 = 0x611;

    const E_ACCESSDENIED: i32 = 0x8007_0005u32 as i32;
    const STATUS_NOT_SUPPORTED_HR: i32 = 0xC000_00BBu32 as i32;

    type FnPawnIoOpen = unsafe extern "system" fn(*mut *mut c_void) -> i32;
    type FnPawnIoLoad = unsafe extern "system" fn(*mut c_void, *const u8, usize) -> i32;
    type FnPawnIoExecute = unsafe extern "system" fn(
        *mut c_void,
        *const c_char,
        *const u64,
        usize,
        *mut u64,
        usize,
        *mut usize,
    ) -> i32;
    type FnPawnIoClose = unsafe extern "system" fn(*mut c_void) -> i32;

    const IOCTL_READ_MSR: &[u8] = b"ioctl_read_msr\0";

    #[derive(Debug, Clone, Default)]
    pub struct PawnIoReading {
        pub cpu_temp_c: Option<f32>,
        pub cpu_power_w: Option<f32>,
    }

    pub struct PawnIoReader {
        _lib: Library,
        handle: *mut c_void,
        fn_execute: FnPawnIoExecute,
        fn_close: FnPawnIoClose,
        tjmax_c: f32,
        energy_unit_j: Option<f64>,
        prev_energy_raw: Option<u32>,
        prev_time: Option<Instant>,
    }

    // PawnIoReader chỉ được dùng độc quyền bên trong 1 luồng collector duy nhất.
    unsafe impl Send for PawnIoReader {}

    impl PawnIoReader {
        pub fn init() -> Result<Self, String> {
            let candidates = [
                r"C:\Program Files\PawnIO\PawnIOLib.dll",
                "PawnIOLib.dll",
            ];

            let mut loaded_lib = None;
            for path in candidates {
                if path.contains('\\') && !Path::new(path).exists() {
                    continue;
                }
                if let Ok(lib) = unsafe { Library::new(path) } {
                    loaded_lib = Some(lib);
                    break;
                }
            }

            let lib = loaded_lib.ok_or_else(|| {
                "Chưa cài driver PawnIO (không tìm thấy PawnIOLib.dll).".to_owned()
            })?;

            let (fn_open, fn_load, fn_execute, fn_close): (
                FnPawnIoOpen,
                FnPawnIoLoad,
                FnPawnIoExecute,
                FnPawnIoClose,
            ) = unsafe {
                let open = *lib
                    .get::<FnPawnIoOpen>(b"pawnio_open\0")
                    .map_err(|e| format!("Thiếu hàm pawnio_open: {e}"))?;
                let load = *lib
                    .get::<FnPawnIoLoad>(b"pawnio_load\0")
                    .map_err(|e| format!("Thiếu hàm pawnio_load: {e}"))?;
                let execute = *lib
                    .get::<FnPawnIoExecute>(b"pawnio_execute\0")
                    .map_err(|e| format!("Thiếu hàm pawnio_execute: {e}"))?;
                let close = *lib
                    .get::<FnPawnIoClose>(b"pawnio_close\0")
                    .map_err(|e| format!("Thiếu hàm pawnio_close: {e}"))?;
                (open, load, execute, close)
            };

            let mut handle: *mut c_void = std::ptr::null_mut();
            let hr_open = unsafe { fn_open(&mut handle) };
            if hr_open < 0 || handle.is_null() {
                if hr_open == E_ACCESSDENIED {
                    return Err(
                        "Cần chạy SysPulse bằng quyền Administrator để đọc cảm biến CPU (PawnIO)."
                            .to_owned(),
                    );
                }
                return Err(format!("Không mở được driver PawnIO (HRESULT 0x{hr_open:08X})."));
            }

            let hr_load = unsafe {
                fn_load(handle, INTEL_MSR_MODULE.as_ptr(), INTEL_MSR_MODULE.len())
            };
            if hr_load < 0 {
                unsafe {
                    let _ = fn_close(handle);
                }
                if hr_load == STATUS_NOT_SUPPORTED_HR {
                    return Err("Module IntelMSR hiện chỉ hỗ trợ CPU Intel x64.".to_owned());
                }
                return Err(format!(
                    "Không nạp được module IntelMSR.bin (HRESULT 0x{hr_load:08X})."
                ));
            }

            let mut reader = Self {
                _lib: lib,
                handle,
                fn_execute,
                fn_close,
                tjmax_c: 100.0,
                energy_unit_j: None,
                prev_energy_raw: None,
                prev_time: None,
            };

            // Đọc TjMax (MSR_IA32_TEMPERATURE_TARGET).
            if let Some(val) = reader.read_msr(MSR_IA32_TEMPERATURE_TARGET) {
                let target = ((val >> 16) & 0xFF) as f32;
                if (50.0..=125.0).contains(&target) {
                    reader.tjmax_c = target;
                }
            }

            // Đọc đơn vị năng lượng RAPL (MSR_RAPL_POWER_UNIT).
            if let Some(unit_msr) = reader.read_msr(MSR_RAPL_POWER_UNIT) {
                let exp = ((unit_msr >> 8) & 0x1F) as i32;
                let unit_j = 0.5_f64.powi(exp);
                if unit_j.is_finite() && unit_j > 0.0 {
                    reader.energy_unit_j = Some(unit_j);
                }
            }

            // Lấy mốc năng lượng ban đầu để lần đọc tiếp theo có ngay giá trị công suất.
            if let Some(energy_msr) = reader.read_msr(MSR_PKG_ENERGY_STATUS) {
                reader.prev_energy_raw = Some((energy_msr & 0xFFFF_FFFF) as u32);
                reader.prev_time = Some(Instant::now());
            }

            Ok(reader)
        }

        fn read_msr(&self, msr: u64) -> Option<u64> {
            let input = [msr];
            let mut output = [0u64; 1];
            let mut returned: usize = 0;

            let hr = unsafe {
                (self.fn_execute)(
                    self.handle,
                    IOCTL_READ_MSR.as_ptr() as *const c_char,
                    input.as_ptr(),
                    input.len(),
                    output.as_mut_ptr(),
                    output.len(),
                    &mut returned,
                )
            };

            if hr >= 0 && returned >= 1 {
                Some(output[0])
            } else {
                None
            }
        }

        pub fn read(&mut self) -> PawnIoReading {
            // Nhiệt độ CPU Package (0x1B1), fallback sang core hiện tại (0x19C).
            let cpu_temp_c = self
                .read_msr(MSR_IA32_PACKAGE_THERM_STATUS)
                .and_then(|val| self.decode_temp(val))
                .or_else(|| {
                    self.read_msr(MSR_IA32_THERM_STATUS)
                        .and_then(|val| self.decode_temp(val))
                });

            // Công suất CPU Package (RAPL 0x611).
            let cpu_power_w = if let Some(unit_j) = self.energy_unit_j {
                if let Some(energy_msr) = self.read_msr(MSR_PKG_ENERGY_STATUS) {
                    let raw = (energy_msr & 0xFFFF_FFFF) as u32;
                    let now = Instant::now();
                    let watts = match (self.prev_energy_raw, self.prev_time) {
                        (Some(prev_raw), Some(prev_t)) => {
                            let dt = now.duration_since(prev_t).as_secs_f64();
                            if dt > 0.05 {
                                let delta = raw.wrapping_sub(prev_raw) as f64;
                                let w = (delta * unit_j) / dt;
                                (w.is_finite() && (0.0..=1000.0).contains(&w)).then_some(w as f32)
                            } else {
                                None
                            }
                        }
                        _ => None,
                    };
                    self.prev_energy_raw = Some(raw);
                    self.prev_time = Some(now);
                    watts
                } else {
                    None
                }
            } else {
                None
            };

            PawnIoReading {
                cpu_temp_c,
                cpu_power_w,
            }
        }

        fn decode_temp(&self, msr_val: u64) -> Option<f32> {
            // Bit 31 = Reading Valid; bits [22:16] = Digital Readout (độ lệch dưới TjMax).
            if (msr_val & (1 << 31)) == 0 {
                return None;
            }
            let delta = ((msr_val >> 16) & 0x7F) as f32;
            let temp = self.tjmax_c - delta;
            (temp.is_finite() && (0.0..=130.0).contains(&temp)).then_some(temp)
        }
    }

    impl Drop for PawnIoReader {
        fn drop(&mut self) {
            if !self.handle.is_null() {
                unsafe {
                    let _ = (self.fn_close)(self.handle);
                }
                self.handle = std::ptr::null_mut();
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    #[derive(Debug, Clone, Default)]
    pub struct PawnIoReading {
        pub cpu_temp_c: Option<f32>,
        pub cpu_power_w: Option<f32>,
    }

    pub struct PawnIoReader;

    impl PawnIoReader {
        pub fn init() -> Result<Self, String> {
            Err("PawnIO chỉ hỗ trợ Windows.".to_owned())
        }

        pub fn read(&mut self) -> PawnIoReading {
            PawnIoReading::default()
        }
    }
}

pub use imp::PawnIoReader;
