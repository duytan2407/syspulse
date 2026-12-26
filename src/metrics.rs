use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Thông số của từng luồng (logical core) CPU.
#[derive(Debug, Clone)]
pub struct CoreMetric {
    pub index: usize,
    pub usage_pct: f32,
    pub frequency_mhz: u64,
}

/// Dữ liệu tức thời của CPU.
#[derive(Debug, Clone)]
pub struct CpuMetrics {
    pub name: String,
    pub physical_cores: Option<usize>,
    pub logical_cores: usize,
    pub usage_pct: f32,
    pub frequency_mhz: u64,
    pub temperature_c: Option<f32>,
    pub temperature_source: Option<&'static str>,
    pub power_w: Option<f32>,
    pub power_source: Option<&'static str>,
    pub ram_used_bytes: u64,
    pub ram_total_bytes: u64,
    pub cores: Vec<CoreMetric>,
}

impl Default for CpuMetrics {
    fn default() -> Self {
        Self {
            name: "Đang nhận diện CPU...".to_owned(),
            physical_cores: None,
            logical_cores: 0,
            usage_pct: 0.0,
            frequency_mhz: 0,
            temperature_c: None,
            temperature_source: None,
            power_w: None,
            power_source: None,
            ram_used_bytes: 0,
            ram_total_bytes: 0,
            cores: Vec::new(),
        }
    }
}

/// Dữ liệu tức thời của GPU.
#[derive(Debug, Clone)]
pub struct GpuMetrics {
    pub index: u32,
    pub name: String,
    pub backend: &'static str,
    pub usage_pct: Option<f32>,
    pub temperature_c: Option<f32>,
    pub hotspot_c: Option<f32>,
    pub power_w: Option<f32>,
    pub power_limit_w: Option<f32>,
    pub vram_used_bytes: Option<u64>,
    pub vram_total_bytes: Option<u64>,
    pub clock_mhz: Option<u32>,
    pub fan_pct: Option<u32>,
}

/// Một bản chụp đầy đủ toàn bộ cảm biến tại một thời điểm.
#[derive(Debug, Clone)]
pub struct MetricsSnapshot {
    pub timestamp: Instant,
    pub cpu: CpuMetrics,
    pub gpus: Vec<GpuMetrics>,
    pub lhm_connected: bool,
    pub pawnio_active: bool,
    pub cpu_sensor_note: Option<String>,
    pub gpu_note: Option<String>,
    pub fps: Option<f32>,
    pub fps_1pct_low: Option<f32>,
    pub frametime_ms: Option<f32>,
}

impl Default for MetricsSnapshot {
    fn default() -> Self {
        Self {
            timestamp: Instant::now(),
            cpu: CpuMetrics::default(),
            gpus: Vec::new(),
            lhm_connected: false,
            pawnio_active: false,
            cpu_sensor_note: None,
            gpu_note: None,
            fps: None,
            fps_1pct_low: None,
            frametime_ms: None,
        }
    }
}

/// Bộ đệm vòng lưu lịch sử giá trị theo thời gian để vẽ biểu đồ.
#[derive(Debug, Clone)]
pub struct MetricSeries {
    points: VecDeque<(f64, Option<f32>)>,
    max_age_secs: f64,
}

impl MetricSeries {
    pub fn new(max_age_secs: f64) -> Self {
        Self {
            points: VecDeque::with_capacity(600),
            max_age_secs,
        }
    }

    pub fn set_max_age(&mut self, max_age_secs: f64) {
        self.max_age_secs = max_age_secs;
    }

    pub fn push(&mut self, time_secs: f64, value: Option<f32>) {
        self.points.push_back((time_secs, value));
        self.prune(time_secs);
    }

    pub fn prune(&mut self, now_secs: f64) {
        let cutoff = now_secs - self.max_age_secs;
        while let Some((t, _)) = self.points.front() {
            if *t < cutoff {
                self.points.pop_front();
            } else {
                break;
            }
        }
    }

    pub fn clear(&mut self) {
        self.points.clear();
    }

    pub fn iter(&self) -> impl Iterator<Item = &(f64, Option<f32>)> {
        self.points.iter()
    }

    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// Tính (min, avg, max) trên các mẫu hợp lệ trong cửa sổ hiện tại.
    pub fn stats(&self) -> Option<(f32, f32, f32)> {
        let mut min = f32::INFINITY;
        let mut max = f32::NEG_INFINITY;
        let mut sum = 0.0f64;
        let mut count = 0u64;

        for (_, v) in &self.points {
            if let Some(val) = v {
                if val.is_finite() {
                    min = min.min(*val);
                    max = max.max(*val);
                    sum += *val as f64;
                    count += 1;
                }
            }
        }

        if count == 0 {
            None
        } else {
            Some((min, (sum / count as f64) as f32, max))
        }
    }
}

/// Tập hợp lịch sử các biểu đồ của ứng dụng.
#[derive(Debug, Clone)]
pub struct HistoryData {
    pub start_time: Instant,
    pub window_secs: f64,
    pub cpu_usage: MetricSeries,
    pub cpu_temp: MetricSeries,
    pub cpu_power: MetricSeries,
    pub gpu_usage: MetricSeries,
    pub gpu_temp: MetricSeries,
    pub gpu_hotspot: MetricSeries,
    pub gpu_power: MetricSeries,
    pub fps: MetricSeries,
}

impl HistoryData {
    pub fn new(window_secs: f64) -> Self {
        Self {
            start_time: Instant::now(),
            window_secs,
            cpu_usage: MetricSeries::new(window_secs),
            cpu_temp: MetricSeries::new(window_secs),
            cpu_power: MetricSeries::new(window_secs),
            gpu_usage: MetricSeries::new(window_secs),
            gpu_temp: MetricSeries::new(window_secs),
            gpu_hotspot: MetricSeries::new(window_secs),
            gpu_power: MetricSeries::new(window_secs),
            fps: MetricSeries::new(window_secs),
        }
    }

    pub fn set_window_secs(&mut self, window_secs: f64) {
        self.window_secs = window_secs;
        self.cpu_usage.set_max_age(window_secs);
        self.cpu_temp.set_max_age(window_secs);
        self.cpu_power.set_max_age(window_secs);
        self.gpu_usage.set_max_age(window_secs);
        self.gpu_temp.set_max_age(window_secs);
        self.gpu_hotspot.set_max_age(window_secs);
        self.gpu_power.set_max_age(window_secs);
        self.fps.set_max_age(window_secs);
    }

    pub fn clear(&mut self) {
        self.start_time = Instant::now();
        self.cpu_usage.clear();
        self.cpu_temp.clear();
        self.cpu_power.clear();
        self.gpu_usage.clear();
        self.gpu_temp.clear();
        self.gpu_hotspot.clear();
        self.gpu_power.clear();
        self.fps.clear();
    }

    pub fn clear_gpu(&mut self) {
        self.gpu_usage.clear();
        self.gpu_temp.clear();
        self.gpu_hotspot.clear();
        self.gpu_power.clear();
    }

    pub fn now_secs(&self) -> f64 {
        self.start_time.elapsed().as_secs_f64()
    }

    pub fn record(&mut self, snap: &MetricsSnapshot, selected_gpu_idx: usize) {
        let t = snap
            .timestamp
            .saturating_duration_since(self.start_time)
            .as_secs_f64();

        self.cpu_usage.push(t, Some(snap.cpu.usage_pct));
        self.cpu_temp.push(t, snap.cpu.temperature_c);
        self.cpu_power.push(t, snap.cpu.power_w);
        self.fps.push(t, snap.fps);

        if let Some(gpu) = snap.gpus.get(selected_gpu_idx) {
            self.gpu_usage.push(t, gpu.usage_pct);
            self.gpu_temp.push(t, gpu.temperature_c);
            self.gpu_hotspot.push(t, gpu.hotspot_c);
            self.gpu_power.push(t, gpu.power_w);
        } else {
            self.gpu_usage.push(t, None);
            self.gpu_temp.push(t, None);
            self.gpu_hotspot.push(t, None);
            self.gpu_power.push(t, None);
        }
    }
}

/// Cấu hình dùng chung giữa UI thread và collector thread.
#[derive(Debug, Clone)]
pub struct CollectorConfig {
    pub interval: Duration,
    pub paused: bool,
}

impl Default for CollectorConfig {
    fn default() -> Self {
        Self {
            interval: Duration::from_millis(1000),
            paused: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{HistoryData, MetricSeries, MetricsSnapshot};

    #[test]
    fn test_metric_series_stats_and_prune() {
        let mut s = MetricSeries::new(10.0);
        s.push(1.0, Some(10.0));
        s.push(5.0, None);
        s.push(6.0, Some(30.0));
        s.push(12.0, Some(20.0)); // prunes t=1.0 (< 2.0)

        let (min, avg, max) = s.stats().unwrap();
        assert!((min - 20.0).abs() < 0.01);
        assert!((avg - 25.0).abs() < 0.01);
        assert!((max - 30.0).abs() < 0.01);
    }

    #[test]
    fn test_history_records_fps() {
        let mut h = HistoryData::new(30.0);
        let mut snap = MetricsSnapshot::default();
        snap.fps = Some(144.0);
        h.record(&snap, 0);
        let (_, avg, _) = h.fps.stats().unwrap();
        assert!((avg - 144.0).abs() < 0.01);
    }
}
