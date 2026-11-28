//! Reads temperatures and fan speeds from the kernel's hwmon files, under
//! `/sys/class/hwmon`.
//!
//! The `hwmonN` numbers depend on the order drivers load and can change
//! between boots, so chips are known by their driver's name instead.
//! Only chips worth showing are read: the CPU, GPUs, the motherboard's fan
//! chip, RAM and drives. Network cards, Wi-Fi and USB controllers report
//! temperatures too, but nobody cools a machine by them.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const ROOT: &str = "/sys/class/hwmon";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Cpu,
    Gpu,
    Board,
    Memory,
    Drive,
}

impl Kind {
    /// Which kind a driver belongs to, or None for chips airflow skips.
    pub fn of(driver: &str) -> Option<Kind> {
        match driver {
            "k10temp" | "zenpower" | "coretemp" => Some(Kind::Cpu),
            "amdgpu" | "radeon" | "nouveau" | "i915" | "xe" => Some(Kind::Gpu),
            d if d.starts_with("nct") || d.starts_with("it87") || d.starts_with("asus") => {
                Some(Kind::Board)
            }
            "spd5118" | "jc42" => Some(Kind::Memory),
            "nvme" | "drivetemp" => Some(Kind::Drive),
            _ => None,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Kind::Cpu => "CPU",
            Kind::Gpu => "GPU",
            Kind::Board => "Motherboard",
            Kind::Memory => "Memory",
            Kind::Drive => "Drive",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Temp {
    pub label: String,
    pub celsius: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fan {
    pub label: String,
    pub rpm: u32,
    /// The number in `fanN_input`, which later picks the `pwmN` that drives it.
    pub channel: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Chip {
    pub kind: Kind,
    /// The driver's name, such as `k10temp` or `nct6687`.
    pub driver: String,
    pub temps: Vec<Temp>,
    pub fans: Vec<Fan>,
}

impl Chip {
    /// The temperature that stands for the whole chip: the CPU's control
    /// temperature, a GPU's edge, or else the first one.
    pub fn main_temp(&self) -> Option<f64> {
        let preferred = ["Tctl", "Package id 0", "Edge", "Composite"];
        preferred
            .iter()
            .find_map(|want| self.temps.iter().find(|t| t.label == *want))
            .or(self.temps.first())
            .map(|t| t.celsius)
    }
}

/// The temperature that stands for a kind of chip, such as the CPU's: the
/// first chip of that kind that has one.
pub fn main_temp(chips: &[Chip], kind: Kind) -> Option<f64> {
    chips
        .iter()
        .filter(|c| c.kind == kind)
        .find_map(Chip::main_temp)
}

/// Every chip worth showing, in a steady order: by kind, then by where it
/// was found.
pub fn read_all(root: &Path) -> Vec<Chip> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    // hwmon10 after hwmon9, not after hwmon1.
    dirs.sort_by_key(|p| {
        let name = p.file_name().unwrap_or_default().to_string_lossy();
        name.trim_start_matches("hwmon")
            .parse::<u32>()
            .unwrap_or(u32::MAX)
    });
    let mut chips: Vec<Chip> = dirs.iter().filter_map(|d| read_chip(d)).collect();
    // A CPU's built-in graphics show up as a GPU with no fan; beside a
    // graphics card, which has one, they're just noise.
    let gpu_with_fan = chips
        .iter()
        .any(|c| c.kind == Kind::Gpu && !c.fans.is_empty());
    if gpu_with_fan {
        chips.retain(|c| c.kind != Kind::Gpu || !c.fans.is_empty());
    }
    merge_memory(&mut chips);
    chips.sort_by_key(|c| c.kind);
    chips
}

/// Each RAM stick is its own chip with one sensor; shown together, as
/// one group with a line per stick, they read as what they are.
fn merge_memory(chips: &mut Vec<Chip>) {
    let (sticks, rest): (Vec<Chip>, Vec<Chip>) =
        chips.drain(..).partition(|c| c.kind == Kind::Memory);
    *chips = rest;
    let Some(first) = sticks.first() else {
        return;
    };
    let mut merged = Chip {
        temps: Vec::new(),
        fans: Vec::new(),
        ..first.clone()
    };
    for (i, stick) in sticks.iter().enumerate() {
        if let Some(c) = stick.main_temp() {
            merged.temps.push(Temp {
                label: format!("Stick {}", i + 1),
                celsius: c,
            });
        }
    }
    chips.push(merged);
}

/// Reads one `hwmonN` folder. Temperatures reading exactly zero are left
/// out: that's a sensor the board doesn't wire up. So are motherboard
/// headers at 0 RPM, which have no fan on them. A graphics card's fan is
/// always there, and stopping when idle is normal, so it stays at 0.
pub fn read_chip(dir: &Path) -> Option<Chip> {
    let driver = read_text(&dir.join("name"))?;
    let kind = Kind::of(&driver)?;
    let mut temps = Vec::new();
    let mut fans = Vec::new();
    for n in channels(dir, "temp") {
        let Some(milli) = read_number(&dir.join(format!("temp{n}_input"))) else {
            continue;
        };
        if milli == 0 {
            continue;
        }
        temps.push(Temp {
            label: label(dir, "temp", n),
            celsius: milli as f64 / 1000.0,
        });
    }
    for n in channels(dir, "fan") {
        let Some(rpm) = read_number(&dir.join(format!("fan{n}_input"))) else {
            continue;
        };
        if rpm < 0 || (rpm == 0 && kind == Kind::Board) {
            continue;
        }
        fans.push(Fan {
            label: label(dir, "fan", n),
            rpm: rpm as u32,
            channel: n,
        });
    }
    if temps.is_empty() && fans.is_empty() {
        return None;
    }
    Some(Chip {
        kind,
        driver,
        temps,
        fans,
    })
}

/// The N of every `{prefix}N_input` in the folder, in order.
fn channels(dir: &Path, prefix: &str) -> Vec<u32> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<u32> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            name.strip_prefix(prefix)?
                .strip_suffix("_input")?
                .parse()
                .ok()
        })
        .collect();
    found.sort_unstable();
    found
}

fn label(dir: &Path, prefix: &str, n: u32) -> String {
    let Some(raw) = read_text(&dir.join(format!("{prefix}{n}_label"))) else {
        return format!("{}{n}", if prefix == "temp" { "Sensor " } else { "Fan " });
    };
    // amdgpu's names are terse; these are what AMD's own tools call them.
    match raw.as_str() {
        "edge" => "Edge".into(),
        "junction" => "Hotspot".into(),
        "mem" => "Memory".into(),
        _ => raw,
    }
}

fn read_text(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// A sensor that can't be read right now (a sleeping GPU answers with an
/// error) is skipped rather than shown as zero.
fn read_number(path: &Path) -> Option<i64> {
    read_text(path)?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A throwaway `/sys/class/hwmon` look-alike, removed when dropped.
    struct FakeSys(PathBuf);

    impl FakeSys {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!(
                "airflow-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&dir).unwrap();
            FakeSys(dir)
        }

        fn chip(&self, hwmon: &str, files: &[(&str, &str)]) {
            let dir = self.0.join(hwmon);
            std::fs::create_dir_all(&dir).unwrap();
            for (name, value) in files {
                std::fs::write(dir.join(name), format!("{value}\n")).unwrap();
            }
        }
    }

    impl Drop for FakeSys {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The machine this was written on, roughly.
    fn desktop() -> FakeSys {
        let sys = FakeSys::new();
        sys.chip(
            "hwmon0",
            &[
                ("name", "nvme"),
                ("temp1_input", "38850"),
                ("temp1_label", "Composite"),
            ],
        );
        sys.chip(
            "hwmon1",
            &[
                ("name", "amdgpu"),
                ("temp1_input", "41000"),
                ("temp1_label", "edge"),
                ("temp2_input", "45000"),
                ("temp2_label", "junction"),
                ("fan1_input", "0"),
                ("pwm1", "0"),
            ],
        );
        sys.chip(
            "hwmon2",
            &[
                ("name", "amdgpu"),
                ("temp1_input", "39000"),
                ("temp1_label", "edge"),
            ],
        );
        sys.chip(
            "hwmon5",
            &[("name", "r8169_0_600:00"), ("temp1_input", "50000")],
        );
        sys.chip(
            "hwmon4",
            &[
                ("name", "k10temp"),
                ("temp1_input", "32125"),
                ("temp1_label", "Tctl"),
                ("temp3_input", "30000"),
                ("temp3_label", "Tccd1"),
            ],
        );
        sys.chip(
            "hwmon10",
            &[
                ("name", "nct6687"),
                ("fan1_input", "617"),
                ("fan1_label", "CPU Fan"),
                ("fan2_input", "0"),
                ("fan2_label", "Pump Fan"),
                ("fan4_input", "585"),
                ("fan4_label", "System Fan #2"),
                ("temp1_input", "32000"),
                ("temp1_label", "CPU"),
                ("temp5_input", "0"),
                ("temp5_label", "CPU Socket"),
            ],
        );
        sys
    }

    #[test]
    fn finds_chips_by_driver_and_orders_them_by_kind() {
        let sys = desktop();
        let chips = read_all(&sys.0);
        let drivers: Vec<&str> = chips.iter().map(|c| c.driver.as_str()).collect();
        assert_eq!(drivers, ["k10temp", "amdgpu", "nct6687", "nvme"]);
        assert!(
            chips.iter().all(|c| c.driver != "r8169_0_600:00"),
            "network card skipped"
        );
    }

    #[test]
    fn reads_temperatures_in_celsius_with_their_labels() {
        let sys = desktop();
        let cpu = read_all(&sys.0)
            .into_iter()
            .find(|c| c.kind == Kind::Cpu)
            .unwrap();
        assert_eq!(
            cpu.temps[0],
            Temp {
                label: "Tctl".into(),
                celsius: 32.125
            }
        );
        assert_eq!(cpu.main_temp(), Some(32.125));
    }

    #[test]
    fn leaves_out_empty_headers_and_unwired_sensors() {
        let sys = desktop();
        let board = read_all(&sys.0)
            .into_iter()
            .find(|c| c.kind == Kind::Board)
            .unwrap();
        let fans: Vec<(&str, u32, u32)> = board
            .fans
            .iter()
            .map(|f| (f.label.as_str(), f.rpm, f.channel))
            .collect();
        assert_eq!(fans, [("CPU Fan", 617, 1), ("System Fan #2", 585, 4)]);
        assert_eq!(
            board.temps.len(),
            1,
            "the socket sensor reads 0 and is left out"
        );
    }

    #[test]
    fn a_graphics_card_fan_stopped_at_idle_is_still_shown() {
        let sys = desktop();
        let gpus: Vec<Chip> = read_all(&sys.0)
            .into_iter()
            .filter(|c| c.kind == Kind::Gpu)
            .collect();
        assert_eq!(gpus.len(), 1, "built-in graphics dropped beside the card");
        assert_eq!(gpus[0].fans[0].rpm, 0);
    }

    #[test]
    fn keeps_built_in_graphics_when_there_is_no_card() {
        let sys = FakeSys::new();
        sys.chip(
            "hwmon2",
            &[
                ("name", "amdgpu"),
                ("temp1_input", "39000"),
                ("temp1_label", "edge"),
            ],
        );
        let gpus = read_all(&sys.0)
            .into_iter()
            .filter(|c| c.kind == Kind::Gpu)
            .count();
        assert_eq!(gpus, 1);
    }

    #[test]
    fn hwmon_numbers_dont_matter() {
        let sys = FakeSys::new();
        sys.chip(
            "hwmon7",
            &[
                ("name", "k10temp"),
                ("temp1_input", "40000"),
                ("temp1_label", "Tctl"),
            ],
        );
        let chips = read_all(&sys.0);
        assert_eq!(chips[0].kind, Kind::Cpu);
    }

    #[test]
    fn unreadable_sensors_and_missing_labels() {
        let sys = FakeSys::new();
        sys.chip(
            "hwmon0",
            &[
                ("name", "nvme"),
                ("temp1_input", "garbage"),
                ("temp2_input", "35000"),
            ],
        );
        let chip = &read_all(&sys.0)[0];
        assert_eq!(
            chip.temps,
            [Temp {
                label: "Sensor 2".into(),
                celsius: 35.0
            }]
        );
    }

    #[test]
    fn ram_sticks_become_one_group() {
        let sys = FakeSys::new();
        sys.chip("hwmon6", &[("name", "spd5118"), ("temp1_input", "24250")]);
        sys.chip("hwmon7", &[("name", "spd5118"), ("temp1_input", "23000")]);
        let chips = read_all(&sys.0);
        assert_eq!(chips.len(), 1);
        let labels: Vec<&str> = chips[0].temps.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(labels, ["Stick 1", "Stick 2"]);
    }

    #[test]
    fn gpu_sensors_get_readable_names() {
        let sys = desktop();
        let gpu = read_all(&sys.0)
            .into_iter()
            .find(|c| c.kind == Kind::Gpu)
            .unwrap();
        let labels: Vec<&str> = gpu.temps.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(labels, ["Edge", "Hotspot"]);
        assert_eq!(gpu.main_temp(), Some(41.0));
    }

    #[test]
    fn a_missing_root_gives_no_chips() {
        assert!(read_all(Path::new("/nonexistent/hwmon")).is_empty());
    }
}
