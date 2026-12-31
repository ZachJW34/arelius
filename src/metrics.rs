use nvml_wrapper::{Nvml, enum_wrappers::device::TemperatureSensor};
use serde::{Deserialize, Serialize};
use sysinfo::{Components, Disks, System};
use tokio::sync::watch;

#[derive(Clone, Serialize, Deserialize)]
pub struct Metrics {
    cpu: f32,
    processor: String,
    temperature: Option<f32>,
    memory: u64,
    memory_total: u64,
    disk: u64,
    disk_total: u64,
    pub gpu: Option<Gpu>,
    uptime: u64,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Gpu {
    name: String,
    usage: u32,
    temperature: Option<u32>,
    vram: u64,
    vram_total: u64,
}

fn gpu(nvml: &Nvml) -> Option<Gpu> {
    let device = nvml.device_by_index(0).ok()?;
    let mem = device.memory_info().ok()?;
    Some(Gpu {
        name: device.name().ok()?,
        usage: device.utilization_rates().ok()?.gpu,
        temperature: device.temperature(TemperatureSensor::Gpu).ok(),
        vram: mem.used,
        vram_total: mem.total,
    })
}

// Keep one sampler per host; extra controllers don't affect CPU deltas.
pub fn sample() -> watch::Receiver<Option<Metrics>> {
    let (tx, rx) = watch::channel(None);
    std::thread::spawn(move || {
        let mut system = System::new();
        system.refresh_cpu_all();
        let mut disks = Disks::new_with_refreshed_list();
        let root = crate::platform::system_drive();
        let mut sensors = Components::new_with_refreshed_list();
        let nvml = Nvml::init().ok();
        std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
        loop {
            system.refresh_cpu_usage();
            system.refresh_memory();
            disks.refresh(false);
            sensors.refresh(false);
            let (disk, disk_total) = disks
                .iter()
                .find(|d| d.mount_point() == root)
                .map(|d| {
                    (
                        d.total_space().saturating_sub(d.available_space()),
                        d.total_space(),
                    )
                })
                .unwrap_or_default();
            let temperature = sensors
                .iter()
                .filter(|s| {
                    ["coretemp", "k10temp", "cpu", "package", "tctl"]
                        .iter()
                        .any(|k| s.label().to_lowercase().contains(k))
                })
                .filter_map(|s| s.temperature())
                .reduce(f32::max);
            let metrics = Metrics {
                cpu: system.global_cpu_usage(),
                processor: system
                    .cpus()
                    .first()
                    .map(|c| c.brand().to_owned())
                    .unwrap_or_default(),
                temperature,
                memory: system.used_memory(),
                memory_total: system.total_memory(),
                disk,
                disk_total,
                gpu: nvml.as_ref().and_then(gpu),
                uptime: System::uptime(),
            };
            if tx.send(Some(metrics)).is_err() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_secs(2));
        }
    });
    rx
}
