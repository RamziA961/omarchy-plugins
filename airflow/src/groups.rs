//! How readings are shown: grouped by the part they measure rather than
//! the chip that reports them, with names people use.
//!
//! The motherboard's fan chip reads the CPU's temperature too; that reading
//! belongs with the CPU, not under Motherboard where it looks like a second
//! CPU. Fans are what someone compares at a glance, so every fan, the
//! graphics card's included, goes in one group of its own.
//!
//! Every name a person sees comes from here; `hwmon` keeps the kernel's.

use crate::hwmon::{Chip, Fan, Kind, Temp};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Part {
    Cpu,
    Gpu,
    Board,
    Memory,
    Drive,
    Fans,
}

impl Part {
    pub fn title(self) -> &'static str {
        match self {
            Part::Cpu => "CPU",
            Part::Gpu => "GPU",
            Part::Board => "Motherboard",
            Part::Memory => "Memory",
            Part::Drive => "Drive",
            Part::Fans => "Fans",
        }
    }
}

/// A group holds temperatures, except Fans, which holds fans.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub part: Part,
    pub temps: Vec<Temp>,
    pub fans: Vec<Fan>,
}

/// Every reading in `chips`, by part, in a steady order. Parts with no
/// readings are left out.
pub fn arrange(chips: &[Chip]) -> Vec<Group> {
    let mut groups: Vec<Group> = [
        Part::Cpu,
        Part::Gpu,
        Part::Board,
        Part::Memory,
        Part::Drive,
        Part::Fans,
    ]
    .into_iter()
    .map(|part| Group {
        part,
        temps: Vec::new(),
        fans: Vec::new(),
    })
    .collect();
    let at = |part: Part| part as usize;

    let gpus_with_fans = chips
        .iter()
        .filter(|c| c.kind == Kind::Gpu && !c.fans.is_empty())
        .count();
    let drives = chips.iter().filter(|c| c.kind == Kind::Drive).count();
    let (mut gpu_n, mut drive_n, mut stick_n) = (0, 0, 0);
    // The board's fans first, in header order, then the graphics cards'.
    let mut gpu_fans = Vec::new();

    for chip in chips {
        match chip.kind {
            Kind::Cpu => {
                for t in &chip.temps {
                    groups[at(Part::Cpu)]
                        .temps
                        .push(renamed(t, cpu_name(&t.label)));
                }
            }
            Kind::Gpu => {
                for t in &chip.temps {
                    groups[at(Part::Gpu)]
                        .temps
                        .push(renamed(t, gpu_name(&t.label)));
                }
                if !chip.fans.is_empty() {
                    gpu_n += 1;
                }
                for (i, f) in chip.fans.iter().enumerate() {
                    let mut name = "GPU fan".to_string();
                    if gpus_with_fans > 1 {
                        name = format!("GPU {gpu_n} fan");
                    }
                    if chip.fans.len() > 1 {
                        name = format!("{name} {}", i + 1);
                    }
                    gpu_fans.push(Fan {
                        label: name,
                        ..f.clone()
                    });
                }
            }
            Kind::Board => {
                for t in &chip.temps {
                    // The board's own reading of the CPU, beside the CPU's.
                    if t.label == "CPU" {
                        groups[at(Part::Cpu)]
                            .temps
                            .push(renamed(t, "Board reading".into()));
                    } else {
                        groups[at(Part::Board)]
                            .temps
                            .push(renamed(t, board_name(&t.label)));
                    }
                }
                for f in &chip.fans {
                    groups[at(Part::Fans)].fans.push(Fan {
                        label: fan_name(&f.label),
                        ..f.clone()
                    });
                }
            }
            // Each RAM stick is a chip of its own with one sensor.
            Kind::Memory => {
                stick_n += 1;
                if let Some(c) = chip.main_temp() {
                    groups[at(Part::Memory)].temps.push(Temp {
                        label: format!("Stick {stick_n}"),
                        celsius: c,
                    });
                }
            }
            // A drive's main temperature says it all; NVMe drives report a
            // second sensor that only repeats it.
            Kind::Drive => {
                drive_n += 1;
                if let Some(c) = chip.main_temp() {
                    let base = if chip.driver == "nvme" {
                        "NVMe"
                    } else {
                        "Drive"
                    };
                    let label = if drives > 1 {
                        format!("{base} {drive_n}")
                    } else {
                        base.to_string()
                    };
                    groups[at(Part::Drive)]
                        .temps
                        .push(Temp { label, celsius: c });
                }
            }
        }
    }
    groups[at(Part::Fans)].fans.extend(gpu_fans);
    groups.retain(|g| !g.temps.is_empty() || !g.fans.is_empty());
    groups
}

fn renamed(t: &Temp, label: String) -> Temp {
    Temp {
        label,
        celsius: t.celsius,
    }
}

/// AMD's Tctl and Intel's package sensor both stand for the whole CPU.
fn cpu_name(raw: &str) -> String {
    match raw {
        "Tctl" | "Package id 0" => "Package".into(),
        _ => match raw.strip_prefix("Tccd") {
            Some(n) => format!("Core die {n}"),
            None => raw.into(),
        },
    }
}

/// amdgpu's names are terse; these are what AMD's own tools call them.
fn gpu_name(raw: &str) -> String {
    match raw {
        "edge" => "Edge".into(),
        "junction" => "Hotspot".into(),
        "mem" => "Memory".into(),
        _ => raw.into(),
    }
}

/// MSI's names for the board's own sensors, as most people know them.
fn board_name(raw: &str) -> String {
    match raw {
        "VRM MOS" => "Power (VRM)".into(),
        "PCH" => "Chipset".into(),
        "CPU Socket" => "CPU socket".into(),
        "PCIe x1" => "PCIe slot".into(),
        _ => match raw.strip_prefix("M2_") {
            Some(n) => format!("M.2 slot {n}"),
            None => raw.into(),
        },
    }
}

/// `CPU Fan` → `CPU fan`, `System Fan #2` → `System fan 2`.
pub fn fan_name(raw: &str) -> String {
    match raw {
        "Pump Fan" => "Pump".into(),
        _ => raw.replace(" Fan", " fan").replace(" #", " "),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temps(list: &[(&str, f64)]) -> Vec<Temp> {
        list.iter()
            .map(|(l, c)| Temp {
                label: (*l).into(),
                celsius: *c,
            })
            .collect()
    }

    fn fans(list: &[(&str, u32)]) -> Vec<Fan> {
        list.iter()
            .map(|(l, rpm)| Fan {
                label: (*l).into(),
                rpm: *rpm,
            })
            .collect()
    }

    fn chip(kind: Kind, driver: &str, t: &[(&str, f64)], f: &[(&str, u32)]) -> Chip {
        Chip {
            kind,
            driver: driver.into(),
            temps: temps(t),
            fans: fans(f),
        }
    }

    /// The machine this was written on.
    fn desktop() -> Vec<Chip> {
        vec![
            chip(
                Kind::Cpu,
                "k10temp",
                &[("Tctl", 42.0), ("Tccd1", 27.0)],
                &[],
            ),
            chip(
                Kind::Gpu,
                "amdgpu",
                &[("edge", 26.0), ("junction", 28.0), ("mem", 50.0)],
                &[("Fan 1", 0)],
            ),
            chip(
                Kind::Board,
                "nct6687",
                &[
                    ("CPU", 42.0),
                    ("System", 25.0),
                    ("VRM MOS", 27.0),
                    ("PCH", 27.5),
                ],
                &[
                    ("CPU Fan", 651),
                    ("System Fan #2", 804),
                    ("System Fan #3", 854),
                ],
            ),
            chip(Kind::Memory, "spd5118", &[("Sensor 1", 24.0)], &[]),
            chip(Kind::Memory, "spd5118", &[("Sensor 1", 23.0)], &[]),
            chip(
                Kind::Drive,
                "nvme",
                &[("Composite", 18.0), ("Sensor 1", 18.0)],
                &[],
            ),
        ]
    }

    fn labels(g: &Group) -> Vec<&str> {
        g.temps
            .iter()
            .map(|t| t.label.as_str())
            .chain(g.fans.iter().map(|f| f.label.as_str()))
            .collect()
    }

    #[test]
    fn groups_by_part_with_every_fan_together() {
        let groups = arrange(&desktop());
        let parts: Vec<Part> = groups.iter().map(|g| g.part).collect();
        assert_eq!(
            parts,
            [
                Part::Cpu,
                Part::Gpu,
                Part::Board,
                Part::Memory,
                Part::Drive,
                Part::Fans
            ]
        );
        assert_eq!(
            labels(&groups[0]),
            ["Package", "Core die 1", "Board reading"]
        );
        assert_eq!(labels(&groups[1]), ["Edge", "Hotspot", "Memory"]);
        assert_eq!(labels(&groups[2]), ["System", "Power (VRM)", "Chipset"]);
        assert_eq!(labels(&groups[3]), ["Stick 1", "Stick 2"]);
        assert_eq!(labels(&groups[4]), ["NVMe"]);
        assert_eq!(
            labels(&groups[5]),
            ["CPU fan", "System fan 2", "System fan 3", "GPU fan"]
        );
        assert_eq!(
            groups[5].fans[3].rpm, 0,
            "an idle GPU fan stays in the list"
        );
    }

    #[test]
    fn several_drives_and_cards_are_numbered() {
        let chips = vec![
            chip(Kind::Drive, "nvme", &[("Composite", 30.0)], &[]),
            chip(Kind::Drive, "drivetemp", &[("Sensor 1", 35.0)], &[]),
            chip(
                Kind::Gpu,
                "amdgpu",
                &[("Edge", 40.0)],
                &[("Fan 1", 900), ("Fan 2", 950)],
            ),
            chip(
                Kind::Gpu,
                "nouveau",
                &[("Sensor 1", 45.0)],
                &[("Fan 1", 1000)],
            ),
        ];
        let groups = arrange(&chips);
        let drive = groups.iter().find(|g| g.part == Part::Drive).unwrap();
        assert_eq!(labels(drive), ["NVMe 1", "Drive 2"]);
        let fans = groups.iter().find(|g| g.part == Part::Fans).unwrap();
        assert_eq!(labels(fans), ["GPU 1 fan 1", "GPU 1 fan 2", "GPU 2 fan"]);
    }

    #[test]
    fn parts_without_readings_are_left_out() {
        let groups = arrange(&[chip(Kind::Cpu, "k10temp", &[("Tctl", 50.0)], &[])]);
        assert_eq!(groups.len(), 1);
        assert!(arrange(&[]).is_empty());
    }

    #[test]
    fn names_people_know() {
        assert_eq!(cpu_name("Tccd2"), "Core die 2");
        assert_eq!(cpu_name("Core 3"), "Core 3");
        assert_eq!(board_name("M2_1"), "M.2 slot 1");
        assert_eq!(fan_name("Pump Fan"), "Pump");
        assert_eq!(fan_name("System Fan #6"), "System fan 6");
    }
}
