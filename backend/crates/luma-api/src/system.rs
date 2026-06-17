//! Host resource snapshot for the admin UI (CPU, RAM, NVIDIA GPU).

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::Serialize;
use sysinfo::{CpuRefreshKind, MemoryRefreshKind, RefreshKind, System};

#[derive(Debug, Clone, Serialize)]
pub struct GpuStats {
    pub util_pct: f32,
    pub vram_used_mb: u64,
    pub vram_total_mb: u64,
    pub vram_pct: f32,
    pub temp_c: Option<f32>,
    pub power_w: Option<f32>,
    pub name: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SystemStats {
    pub cpu_pct: f32,
    pub ram_used_mb: u64,
    pub ram_total_mb: u64,
    pub ram_pct: f32,
    pub load_label: String,
    pub gpu: Option<GpuStats>,
    pub sampled_at: String,
}

struct Monitor {
    sys: System,
    last_cpu_sample: Instant,
    cached: SystemStats,
}

static MONITOR: OnceLock<Mutex<Monitor>> = OnceLock::new();

fn monitor() -> &'static Mutex<Monitor> {
    MONITOR.get_or_init(|| {
        let mut sys = System::new_with_specifics(
            RefreshKind::nothing()
                .with_cpu(CpuRefreshKind::everything())
                .with_memory(MemoryRefreshKind::everything()),
        );
        sys.refresh_cpu_all();
        Mutex::new(Monitor {
            sys,
            last_cpu_sample: Instant::now(),
            cached: empty_stats(),
        })
    })
}

pub fn empty_stats() -> SystemStats {
    SystemStats {
        cpu_pct: 0.0,
        ram_used_mb: 0,
        ram_total_mb: 0,
        ram_pct: 0.0,
        load_label: "Waiting for sample…".into(),
        gpu: None,
        sampled_at: chrono::Utc::now().to_rfc3339(),
    }
}

fn load_label(cpu_pct: f32, ram_pct: f32, gpu_util: Option<f32>) -> String {
    let gpu = gpu_util.unwrap_or(0.0);
    if gpu >= 85.0 || cpu_pct >= 90.0 || ram_pct >= 92.0 {
        format!("Heavy load · CPU {cpu_pct:.0}% · RAM {ram_pct:.0}% · GPU {gpu:.0}%")
    } else if gpu >= 55.0 || cpu_pct >= 70.0 || ram_pct >= 80.0 {
        format!("Busy · CPU {cpu_pct:.0}% · RAM {ram_pct:.0}% · GPU {gpu:.0}%")
    } else if gpu >= 20.0 || cpu_pct >= 35.0 || ram_pct >= 60.0 {
        format!("Moderate · CPU {cpu_pct:.0}% · RAM {ram_pct:.0}% · GPU {gpu:.0}%")
    } else {
        format!("Idle · CPU {cpu_pct:.0}% · RAM {ram_pct:.0}% · GPU {gpu:.0}%")
    }
}

fn query_nvidia_gpu() -> Option<GpuStats> {
    let out = std::process::Command::new("nvidia-smi")
        .args([
            "--query-gpu=name,utilization.gpu,memory.used,memory.total,temperature.gpu,power.draw",
            "--format=csv,noheader,nounits",
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let line = String::from_utf8_lossy(&out.stdout);
    let line = line.lines().next()?.trim();
    let parts: Vec<&str> = line.split(',').map(str::trim).collect();
    if parts.len() < 6 {
        return None;
    }
    let util_pct = parts[1].parse::<f32>().unwrap_or(0.0);
    let vram_used_mb = parts[2].parse::<u64>().unwrap_or(0);
    let vram_total_mb = parts[3].parse::<u64>().unwrap_or(0).max(1);
    let vram_pct = (vram_used_mb as f32 / vram_total_mb as f32) * 100.0;
    let temp_c = parts[4].parse::<f32>().ok();
    let power_w = parts[5].parse::<f32>().ok();
    Some(GpuStats {
        util_pct,
        vram_used_mb,
        vram_total_mb,
        vram_pct,
        temp_c,
        power_w,
        name: parts[0].to_string(),
    })
}

fn sample_locked(m: &mut Monitor) -> SystemStats {
    let elapsed = m.last_cpu_sample.elapsed();
    if elapsed < Duration::from_millis(400) {
        std::thread::sleep(Duration::from_millis(400) - elapsed);
    }
    m.sys.refresh_cpu_all();
    m.last_cpu_sample = Instant::now();

    m.sys.refresh_memory();

    let cpu_pct = m.sys.global_cpu_usage();
    let ram_total_mb = m.sys.total_memory() / 1024 / 1024;
    let ram_used_mb = m.sys.used_memory() / 1024 / 1024;
    let ram_pct = if m.sys.total_memory() > 0 {
        (m.sys.used_memory() as f32 / m.sys.total_memory() as f32) * 100.0
    } else {
        0.0
    };

    let gpu = query_nvidia_gpu();
    let load_label = load_label(cpu_pct, ram_pct, gpu.as_ref().map(|g| g.util_pct));

    SystemStats {
        cpu_pct,
        ram_used_mb,
        ram_total_mb,
        ram_pct,
        load_label,
        gpu,
        sampled_at: chrono::Utc::now().to_rfc3339(),
    }
}

/// Refresh and return current host stats (cheap enough for ~1 Hz polling).
pub fn current_stats() -> SystemStats {
    let mut guard = monitor().lock().expect("system monitor lock");
    guard.cached = sample_locked(&mut guard);
    guard.cached.clone()
}
