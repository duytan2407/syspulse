use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use eframe::egui;
use nvml_wrapper::enum_wrappers::device::{Clock, TemperatureSensor};
use nvml_wrapper::Nvml;
use serde_json::Value;
use sysinfo::{Components, CpuRefreshKind, MemoryRefreshKind, RefreshKind, System};

use crate::fps::FpsMonitor;
use crate::metrics::{CollectorConfig, CoreMetric, CpuMetrics, GpuMetrics, MetricsSnapshot};
use crate::overlay::OsdHandle;
use crate::pawnio::PawnIoReader;
use crate::shared_osd::SharedOsdBridge;

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Quản lý luồng thu thập cảm biến ở nền để không bao giờ làm khựng giao diện.
pub struct CollectorHandle {
    pub receiver: mpsc::Receiver<MetricsSnapshot>,
    config: Arc<Mutex<CollectorConfig>>,
    stop_flag: Arc<AtomicBool>,
    join_handle: Option<JoinHandle<()>>,
}

impl CollectorHandle {
    pub fn start(
        ctx: egui::Context,
        initial_config: CollectorConfig,
        osd: Arc<OsdHandle>,
        shared_osd: Arc<Mutex<SharedOsdBridge>>,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        let config = Arc::new(Mutex::new(initial_config));
        let stop_flag = Arc::new(AtomicBool::new(false));

        let config_clone = Arc::clone(&config);
        let stop_clone = Arc::clone(&stop_flag);

        let join_handle = thread::Builder::new()
            .name("hw-monitor-collector".to_owned())
            .spawn(move || {
                run_collector_loop(ctx, tx, config_clone, stop_clone, osd, shared_osd);
            })
            .expect("Không thể khởi tạo luồng thu thập cảm biến");

        Self {
            receiver: rx,
            config,
            stop_flag,
            join_handle: Some(join_handle),
        }
    }

    pub fn update_config(&self, interval: Duration, paused: bool) {
        if let Ok(mut cfg) = self.config.lock() {
            cfg.interval = interval;
            cfg.paused = paused;
        }
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(handle) = self.join_handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for CollectorHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run_collector_loop(
    ctx: egui::Context,
    tx: mpsc::Sender<MetricsSnapshot>,
    config: Arc<Mutex<CollectorConfig>>,
    stop_flag: Arc<AtomicBool>,
    osd: Arc<OsdHandle>,
    shared_osd: Arc<Mutex<SharedOsdBridge>>,
) {
    let mut sys = System::new_with_specifics(
        RefreshKind::nothing()
            .with_cpu(CpuRefreshKind::nothing().with_cpu_usage().with_frequency())
            .with_memory(MemoryRefreshKind::nothing().with_ram()),
    );
    let mut components = Components::new_with_refreshed_list();

    // Khởi tạo NVML (tải động nvml.dll / libnvidia-ml.so.1 ở runtime).
    let nvml = Nvml::init().ok();

    // Khởi tạo NVAPI (nvapi64.dll) để đọc GPU Hot Spot trên Windows.
    #[cfg(target_os = "windows")]
    let nvapi = NvApiThermal::init();

    // Khởi tạo bộ đọc PawnIO trực tiếp từ MSR/RAPL trên Windows (không cần LHM).
    let (mut pawnio_reader, pawnio_note) = match PawnIoReader::init() {
        Ok(reader) => (Some(reader), None),
        Err(err) => (None, Some(err)),
    };

    // Khởi tạo bộ đo FPS qua ETW (Microsoft-Windows-DXGI, không inject DLL).
    let mut fps_monitor = FpsMonitor::start();

    // Bộ đọc RAPL trên Linux (nếu khả dụng).
    #[cfg(target_os = "linux")]
    let mut rapl = RaplReader::new();

    // Tránh thử kết nối TCP liên tục nếu người dùng không bật LibreHardwareMonitor.
    let mut lhm_next_probe = Instant::now();
    let mut lhm_was_connected = false;

    // Đo lần đầu để sysinfo có mốc delta chính xác cho CPU usage.
    sys.refresh_cpu_all();
    thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);

    let cached_cpu_name = sys
        .cpus()
        .first()
        .map(|c| c.brand().trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "CPU không rõ".to_owned());
    let cached_physical_cores = sys.physical_core_count();

    while !stop_flag.load(Ordering::Relaxed) {
        let cfg = config.lock().map(|c| c.clone()).unwrap_or_default();

        if !cfg.paused {
            sys.refresh_cpu_all();
            sys.refresh_memory();

            // 1. Đọc trực tiếp nhiệt độ & công suất CPU qua PawnIO (MSR/RAPL).
            let mut cpu_temp: Option<f32> = None;
            let mut cpu_temp_src: Option<&'static str> = None;
            let mut cpu_power: Option<f32> = None;
            let mut cpu_power_src: Option<&'static str> = None;
            let mut pawnio_active = false;

            if let Some(reader) = pawnio_reader.as_mut() {
                let p = reader.read();
                if p.cpu_temp_c.is_some() {
                    cpu_temp = p.cpu_temp_c;
                    cpu_temp_src = Some("PawnIO");
                    pawnio_active = true;
                }
                if p.cpu_power_w.is_some() {
                    cpu_power = p.cpu_power_w;
                    cpu_power_src = Some("PawnIO");
                    pawnio_active = true;
                }
            }

            // 2. Chỉ làm mới sysinfo components khi thiếu nhiệt độ từ PawnIO (tránh poll ACPI/WMI thừa).
            if cpu_temp.is_none() {
                components.refresh(false);
                let (t, s) = read_cpu_temp_from_sysinfo(&components);
                if t.is_some() {
                    cpu_temp = t;
                    cpu_temp_src = s;
                }
            }

            // 3. Fallback sang Linux RAPL nếu có.
            #[cfg(target_os = "linux")]
            if cpu_power.is_none() {
                if let Some(watts) = rapl.read_power_w() {
                    cpu_power = Some(watts);
                    cpu_power_src = Some("RAPL");
                }
            }

            // 4. Chỉ thăm dò LibreHardwareMonitor (cổng 8085) nếu vẫn thiếu cảm biến CPU.
            let mut lhm_connected = false;
            let mut lhm_gpu_hotspot: Option<f32> = None;
            if cpu_temp.is_none() || cpu_power.is_none() {
                let mut lhm_data = LhmReading::default();
                if Instant::now() >= lhm_next_probe {
                    if let Some(reading) = fetch_libre_hardware_monitor() {
                        lhm_data = reading;
                        lhm_connected = true;
                        lhm_was_connected = true;
                        lhm_next_probe = Instant::now();
                    } else {
                        lhm_was_connected = false;
                        lhm_next_probe = Instant::now() + Duration::from_secs(3);
                    }
                } else if lhm_was_connected {
                    if let Some(reading) = fetch_libre_hardware_monitor() {
                        lhm_data = reading;
                        lhm_connected = true;
                    } else {
                        lhm_was_connected = false;
                        lhm_next_probe = Instant::now() + Duration::from_secs(3);
                    }
                }

                if cpu_temp.is_none() && lhm_data.cpu_temp_c.is_some() {
                    cpu_temp = lhm_data.cpu_temp_c;
                    cpu_temp_src = Some("LHM:8085");
                }
                if cpu_power.is_none() && lhm_data.cpu_power_w.is_some() {
                    cpu_power = lhm_data.cpu_power_w;
                    cpu_power_src = Some("LHM:8085");
                }
                lhm_gpu_hotspot = lhm_data.gpu_hotspot_c;
            }

            let cpus = sys.cpus();

            let freq_mhz = if cpus.is_empty() {
                0
            } else {
                let sum: u64 = cpus.iter().map(|c| c.frequency()).sum();
                sum / cpus.len() as u64
            };

            let cores = cpus
                .iter()
                .enumerate()
                .map(|(i, c)| CoreMetric {
                    index: i,
                    usage_pct: c.cpu_usage().clamp(0.0, 100.0),
                    frequency_mhz: c.frequency(),
                })
                .collect();

            let cpu = CpuMetrics {
                name: cached_cpu_name.clone(),
                physical_cores: cached_physical_cores,
                logical_cores: cpus.len(),
                usage_pct: sys.global_cpu_usage().clamp(0.0, 100.0),
                frequency_mhz: freq_mhz,
                temperature_c: cpu_temp,
                temperature_source: cpu_temp_src,
                power_w: cpu_power,
                power_source: cpu_power_src,
                ram_used_bytes: sys.used_memory(),
                ram_total_bytes: sys.total_memory(),
                cores,
            };

            // Đọc GPU: ưu tiên NVML, fallback sang nvidia-smi.
            #[cfg(target_os = "windows")]
            let (gpus, gpu_note) = read_gpus(nvml.as_ref(), nvapi.as_ref(), lhm_gpu_hotspot);
            #[cfg(not(target_os = "windows"))]
            let (gpus, gpu_note) = read_gpus(nvml.as_ref(), lhm_gpu_hotspot);
            let fps_sample = fps_monitor.sample();

            let cpu_sensor_note = if pawnio_active {
                None
            } else {
                pawnio_note.clone()
            };

            let snapshot = MetricsSnapshot {
                timestamp: Instant::now(),
                cpu,
                gpus,
                lhm_connected,
                pawnio_active,
                cpu_sensor_note,
                gpu_note,
                fps: fps_sample.fps,
                fps_1pct_low: fps_sample.fps_1pct_low,
                frametime_ms: fps_sample.frametime_ms,
            };

            // Cập nhật OSD & SharedOSD ngay tại luồng collector để vẫn realtime khi cửa sổ chính đang ẩn.
            let mut gpu_idx = osd.selected_gpu();
            if gpu_idx >= snapshot.gpus.len() {
                gpu_idx = 0;
            }
            osd.update_snapshot(&snapshot, gpu_idx);

            let osd_cfg = osd.config_snapshot();
            if osd_cfg.fullscreen_hook {
                let graphs = osd.graph_series(&osd_cfg);
                if let Ok(mut bridge) = shared_osd.lock() {
                    bridge.publish_snapshot(&osd_cfg, &snapshot, gpu_idx, &graphs);
                }
            }

            if tx.send(snapshot).is_err() {
                break;
            }
            ctx.request_repaint();
        }

        // Ngủ theo từng lát nhỏ để dừng/đổi chu kỳ phản hồi nhanh.
        let mut waited = Duration::ZERO;
        let step = Duration::from_millis(50);
        while waited < cfg.interval && !stop_flag.load(Ordering::Relaxed) {
            let sleep_for = step.min(cfg.interval.saturating_sub(waited));
            thread::sleep(sleep_for);
            waited += sleep_for;
        }
    }

    fps_monitor.stop();
}

fn read_cpu_temp_from_sysinfo(components: &Components) -> (Option<f32>, Option<&'static str>) {
    let mut best_priority = u8::MAX;
    let mut best_temp: Option<f32> = None;

    for comp in components {
        let Some(temp) = comp.temperature() else {
            continue;
        };
        if !temp.is_finite() || temp <= 0.0 || temp > 130.0 {
            continue;
        }

        let label = comp.label().to_ascii_lowercase();
        let priority = if label.contains("package")
            || label.contains("tctl")
            || label.contains("tdie")
            || label.contains("cpu die")
        {
            0
        } else if label.contains("coretemp")
            || label.contains("k10temp")
            || label.contains("zenpower")
            || label.contains("cpu")
        {
            1
        } else if label.contains("core ") || label.contains("thermal") || label.contains("acpi") {
            2
        } else {
            continue;
        };

        if priority < best_priority || (priority == best_priority && best_temp.map_or(true, |b| temp > b)) {
            best_priority = priority;
            best_temp = Some(temp);
        }
    }

    if best_temp.is_some() {
        (best_temp, Some("sysinfo"))
    } else {
        (None, None)
    }
}

#[cfg(target_os = "windows")]
fn read_gpus(
    nvml: Option<&Nvml>,
    nvapi: Option<&NvApiThermal>,
    lhm_hotspot: Option<f32>,
) -> (Vec<GpuMetrics>, Option<String>) {
    read_gpus_inner(
        nvml,
        |idx| nvapi.and_then(|api| api.read_hotspot_c(idx as usize)).or(if idx == 0 { lhm_hotspot } else { None }),
    )
}

#[cfg(not(target_os = "windows"))]
fn read_gpus(nvml: Option<&Nvml>, lhm_hotspot: Option<f32>) -> (Vec<GpuMetrics>, Option<String>) {
    read_gpus_inner(nvml, |idx| if idx == 0 { lhm_hotspot } else { None })
}

fn read_gpus_inner<F>(nvml: Option<&Nvml>, read_hotspot: F) -> (Vec<GpuMetrics>, Option<String>)
where
    F: Fn(u32) -> Option<f32>,
{
    if let Some(nvml) = nvml {
        if let Ok(count) = nvml.device_count() {
            if count > 0 {
                let mut list = Vec::with_capacity(count as usize);
                for idx in 0..count {
                    if let Ok(dev) = nvml.device_by_index(idx) {
                        let name = dev
                            .name()
                            .unwrap_or_else(|_| format!("NVIDIA GPU #{idx}"));
                        let usage_pct = dev.utilization_rates().ok().map(|u| u.gpu as f32);
                        let temperature_c = dev
                            .temperature(TemperatureSensor::Gpu)
                            .ok()
                            .map(|t| t as f32);
                        let hotspot_c = read_hotspot(idx);
                        let power_w = dev.power_usage().ok().map(|mw| mw as f32 / 1000.0);
                        let power_limit_w = dev
                            .power_management_limit()
                            .ok()
                            .map(|mw| mw as f32 / 1000.0);
                        let mem = dev.memory_info().ok();
                        let vram_used_bytes = mem.as_ref().map(|m| m.used);
                        let vram_total_bytes = mem.as_ref().map(|m| m.total);
                        let clock_mhz = dev.clock_info(Clock::Graphics).ok();
                        let fan_pct = dev.fan_speed(0).ok();

                        list.push(GpuMetrics {
                            index: idx,
                            name,
                            backend: "NVML",
                            usage_pct,
                            temperature_c,
                            hotspot_c,
                            power_w,
                            power_limit_w,
                            vram_used_bytes,
                            vram_total_bytes,
                            clock_mhz,
                            fan_pct,
                        });
                    }
                }
                if !list.is_empty() {
                    return (list, None);
                }
            }
        }
    }

    // Fallback: gọi nvidia-smi (ẩn cửa sổ console trên Windows).
    match read_gpus_from_nvidia_smi(&read_hotspot) {
        Ok(list) if !list.is_empty() => (list, None),
        Ok(_) => (
            Vec::new(),
            Some("Không tìm thấy GPU NVIDIA. Chỉ hỗ trợ NVML / nvidia-smi.".to_owned()),
        ),
        Err(err) => (Vec::new(), Some(err)),
    }
}

fn read_gpus_from_nvidia_smi<F>(read_hotspot: &F) -> Result<Vec<GpuMetrics>, String>
where
    F: Fn(u32) -> Option<f32>,
{
    let mut cmd = Command::new("nvidia-smi");
    cmd.args([
        "--query-gpu=index,name,utilization.gpu,temperature.gpu,power.draw,power.limit,memory.used,memory.total,clocks.gr,fan.speed",
        "--format=csv,noheader,nounits",
    ]);

    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let output = cmd
        .output()
        .map_err(|_| "Không thể khởi chạy NVML hoặc nvidia-smi. Hãy kiểm tra driver GPU NVIDIA.".to_owned())?;

    if !output.status.success() {
        return Err("nvidia-smi trả về lỗi khi đọc thông số GPU.".to_owned());
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut gpus = Vec::new();

    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let cols: Vec<&str> = trimmed.split(',').map(|s| s.trim()).collect();
        if cols.len() < 10 {
            continue;
        }

        let index = cols[0].parse::<u32>().unwrap_or(gpus.len() as u32);
        let name = cols[1].to_owned();
        let usage_pct = parse_optional_f32(cols[2]);
        let temperature_c = parse_optional_f32(cols[3]);
        let power_w = parse_optional_f32(cols[4]);
        let power_limit_w = parse_optional_f32(cols[5]);
        let vram_used_bytes = parse_optional_f32(cols[6]).map(|mib| (mib * 1024.0 * 1024.0) as u64);
        let vram_total_bytes = parse_optional_f32(cols[7]).map(|mib| (mib * 1024.0 * 1024.0) as u64);
        let clock_mhz = parse_optional_f32(cols[8]).map(|v| v.round() as u32);
        let fan_pct = parse_optional_f32(cols[9]).map(|v| v.round() as u32);

        gpus.push(GpuMetrics {
            index,
            name,
            backend: "nvidia-smi",
            usage_pct,
            temperature_c,
            hotspot_c: read_hotspot(index),
            power_w,
            power_limit_w,
            vram_used_bytes,
            vram_total_bytes,
            clock_mhz,
            fan_pct,
        });
    }

    Ok(gpus)
}

fn parse_optional_f32(raw: &str) -> Option<f32> {
    let s = raw.trim();
    if s.is_empty() || s.starts_with('[') || s.eq_ignore_ascii_case("n/a") {
        return None;
    }
    s.parse::<f32>().ok().filter(|v| v.is_finite())
}

/// Kết quả tùy chọn từ LibreHardwareMonitor Remote Web Server (http://127.0.0.1:8085/data.json).
#[derive(Debug, Default)]
struct LhmReading {
    cpu_temp_c: Option<f32>,
    cpu_temp_priority: u8,
    cpu_power_w: Option<f32>,
    cpu_power_priority: u8,
    gpu_hotspot_c: Option<f32>,
}

fn fetch_libre_hardware_monitor() -> Option<LhmReading> {
    let addr: SocketAddr = "127.0.0.1:8085".parse().ok()?;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(120)).ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(250)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(120)));

    let request = "GET /data.json HTTP/1.0\r\nHost: 127.0.0.1:8085\r\nConnection: close\r\n\r\n";
    stream.write_all(request.as_bytes()).ok()?;

    let mut buf = Vec::with_capacity(32 * 1024);
    stream.read_to_end(&mut buf).ok()?;

    let body = if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
        &buf[pos + 4..]
    } else if let Some(pos) = buf.windows(2).position(|w| w == b"\n\n") {
        &buf[pos + 2..]
    } else {
        return None;
    };

    let json: Value = serde_json::from_slice(body).ok()?;
    let mut out = LhmReading {
        cpu_temp_priority: u8::MAX,
        cpu_power_priority: u8::MAX,
        ..Default::default()
    };

    walk_lhm_node(&json, false, false, None, &mut out);

    if out.cpu_temp_c.is_some() || out.cpu_power_w.is_some() || out.gpu_hotspot_c.is_some() {
        Some(out)
    } else {
        None
    }
}

fn walk_lhm_node(
    node: &Value,
    in_cpu: bool,
    in_gpu: bool,
    sensor_group: Option<&str>,
    out: &mut LhmReading,
) {
    let text = node.get("Text").and_then(Value::as_str).unwrap_or("");
    let text_lower = text.to_ascii_lowercase();
    let image_url = node
        .get("ImageURL")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_ascii_lowercase();

    let next_in_cpu = in_cpu
        || image_url.contains("cpu.png")
        || text_lower.contains("intel core")
        || text_lower.contains("amd ryzen")
        || text_lower.contains("intel xeon")
        || text_lower.contains("amd athlon");

    let next_in_gpu = !next_in_cpu
        && (in_gpu
            || image_url.contains("nvidia")
            || image_url.contains("gpu")
            || text_lower.contains("geforce")
            || text_lower.contains("radeon"));

    let next_group = if text_lower == "temperatures" {
        Some("temp")
    } else if text_lower == "powers" {
        Some("power")
    } else {
        sensor_group
    };

    if next_in_gpu && next_group == Some("temp") {
        if text_lower.contains("hot spot") || text_lower.contains("hotspot") {
            if let Some(val_str) = node.get("Value").and_then(Value::as_str) {
                if let Some(temp) = parse_lhm_number(val_str, &["°c", "c"]) {
                    if temp > 0.0 && temp <= 140.0 && out.gpu_hotspot_c.is_none() {
                        out.gpu_hotspot_c = Some(temp);
                    }
                }
            }
        }
    }

    if next_in_cpu {
        if let Some(val_str) = node.get("Value").and_then(Value::as_str) {
            match next_group {
                Some("temp") => {
                    if let Some(temp) = parse_lhm_number(val_str, &["°c", "c"]) {
                        let prio = if text_lower.contains("cpu package")
                            || text_lower.contains("core (tctl/tdie)")
                            || text_lower.contains("core (tdie)")
                        {
                            0
                        } else if text_lower.contains("core max")
                            || text_lower.contains("core average")
                            || text_lower.contains("package")
                            || text_lower.contains("cpu die")
                        {
                            1
                        } else if text_lower.contains("core") {
                            2
                        } else {
                            u8::MAX
                        };
                        if prio < out.cpu_temp_priority && temp > 0.0 && temp <= 130.0 {
                            out.cpu_temp_priority = prio;
                            out.cpu_temp_c = Some(temp);
                        }
                    }
                }
                Some("power") => {
                    if let Some(watts) = parse_lhm_number(val_str, &["w"]) {
                        let prio = if text_lower.contains("cpu package")
                            || text_lower == "package"
                            || text_lower == "ppt"
                        {
                            0
                        } else if text_lower.contains("cpu total")
                            || text_lower.contains("cpu cores")
                        {
                            1
                        } else {
                            u8::MAX
                        };
                        if prio < out.cpu_power_priority && watts >= 0.0 && watts <= 1000.0 {
                            out.cpu_power_priority = prio;
                            out.cpu_power_w = Some(watts);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    if let Some(children) = node.get("Children").and_then(Value::as_array) {
        for child in children {
            walk_lhm_node(child, next_in_cpu, next_in_gpu, next_group, out);
        }
    }
}

fn parse_lhm_number(raw: &str, units: &[&str]) -> Option<f32> {
    let lower = raw.trim().to_ascii_lowercase();
    let has_unit = units.iter().any(|u| lower.ends_with(u));
    if !has_unit {
        return None;
    }

    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '.' || *c == ',' || *c == '-')
        .collect();
    if cleaned.is_empty() {
        return None;
    }
    cleaned.replace(',', ".").parse::<f32>().ok().filter(|v| v.is_finite())
}

#[cfg(target_os = "linux")]
struct RaplReader {
    energy_path: Option<std::path::PathBuf>,
    prev_energy_uj: Option<u64>,
    prev_time: Option<Instant>,
}

#[cfg(target_os = "linux")]
impl RaplReader {
    fn new() -> Self {
        let candidate = std::path::PathBuf::from("/sys/class/powercap/intel-rapl/intel-rapl:0/energy_uj");
        let energy_path = candidate.exists().then_some(candidate);
        Self {
            energy_path,
            prev_energy_uj: None,
            prev_time: None,
        }
    }

    fn read_power_w(&mut self) -> Option<f32> {
        let path = self.energy_path.as_ref()?;
        let content = std::fs::read_to_string(path).ok()?;
        let energy_uj = content.trim().parse::<u64>().ok()?;
        let now = Instant::now();

        let watts = match (self.prev_energy_uj, self.prev_time) {
            (Some(prev_e), Some(prev_t)) if energy_uj >= prev_e => {
                let dt = now.duration_since(prev_t).as_secs_f64();
                if dt > 0.05 {
                    let delta_j = (energy_uj - prev_e) as f64 / 1_000_000.0;
                    Some((delta_j / dt) as f32)
                } else {
                    None
                }
            }
            _ => None,
        };

        self.prev_energy_uj = Some(energy_uj);
        self.prev_time = Some(now);
        watts.filter(|w| w.is_finite() && *w >= 0.0 && *w <= 1000.0)
    }
}

/// Đọc nhiệt độ GPU Hot Spot qua nvapi64.dll (NvAPI_GPU_ThermalGetSensors).
#[cfg(target_os = "windows")]
struct NvApiThermal {
    _lib: libloading::Library,
    handles: Vec<usize>,
    thermal_get_sensors: unsafe extern "C" fn(usize, *mut i32) -> i32,
}

#[cfg(target_os = "windows")]
impl NvApiThermal {
    fn init() -> Option<Self> {
        unsafe {
            let lib = libloading::Library::new("nvapi64.dll").ok()?;
            let query_iface: libloading::Symbol<unsafe extern "C" fn(u32) -> *const std::ffi::c_void> =
                lib.get(b"nvapi_QueryInterface\0").ok()?;

            let init_ptr = query_iface(0x0150_E828);
            let enum_ptr = query_iface(0xE5AC_921F);
            let therm_ptr = query_iface(0x65FE_3AAD);
            if init_ptr.is_null() || enum_ptr.is_null() || therm_ptr.is_null() {
                return None;
            }

            let nv_init: unsafe extern "C" fn() -> i32 = std::mem::transmute(init_ptr);
            let nv_enum: unsafe extern "C" fn(*mut usize, *mut u32) -> i32 =
                std::mem::transmute(enum_ptr);
            let thermal_get_sensors: unsafe extern "C" fn(usize, *mut i32) -> i32 =
                std::mem::transmute(therm_ptr);

            if nv_init() != 0 {
                return None;
            }

            let mut raw_handles = [0usize; 64];
            let mut count: u32 = 0;
            if nv_enum(raw_handles.as_mut_ptr(), &mut count) != 0 || count == 0 {
                return None;
            }

            let handles = raw_handles[..(count as usize).min(64)].to_vec();
            Some(Self {
                _lib: lib,
                handles,
                thermal_get_sensors,
            })
        }
    }

    fn read_hotspot_c(&self, gpu_index: usize) -> Option<f32> {
        let &handle = self.handles.get(gpu_index)?;
        // NvAPI_GPU_ThermalGetSensors v2: 168 bytes (42 x i32), version = 0x200a8,
        // mask = 0x3 (kênh 0: Core tại index 10, kênh 1: Hot Spot tại index 11, đơn vị 1/256 °C).
        let mut buf = [0i32; 42];
        buf[0] = 0x0002_00A8u32 as i32;
        buf[1] = 0x3;
        let status = unsafe { (self.thermal_get_sensors)(handle, buf.as_mut_ptr()) };
        if status != 0 {
            return None;
        }
        let raw_hotspot = buf[11];
        if raw_hotspot <= 0 {
            return None;
        }
        let temp_c = raw_hotspot as f32 / 256.0;
        (temp_c.is_finite() && temp_c > 0.0 && temp_c <= 140.0).then_some(temp_c)
    }
}
