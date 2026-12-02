//! How busy each graphics card is, from its files under `/sys/class/drm`.
//!
//! amdgpu reports how busy a card is in `gpu_busy_percent`, with its video
//! memory, power draw and clock beside it. Cards whose driver has no such
//! file (NVIDIA's own, most Intel) are left out rather than shown at 0%.
//! Names come from the PCI ID list the system keeps for `lspci`.

use common::sysfs;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const DRM_ROOT: &str = "/sys/class/drm";
pub const PCI_IDS: &str = "/usr/share/hwdata/pci.ids";

/// A graphics card found at start, and where to read it.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub name: String,
    device: PathBuf,
}

/// One reading of a card. Each value is None when the card can't say,
/// such as a card that's asleep.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Reading {
    /// Percent.
    pub busy: Option<f64>,
    /// Bytes.
    pub vram_used: Option<u64>,
    pub vram_total: Option<u64>,
    /// Watts.
    pub power: Option<f64>,
    /// The shader clock, in MHz.
    pub clock: Option<f64>,
}

/// Every card that reports how busy it is, the one with the most video
/// memory first: on a machine with a graphics card and integrated
/// graphics, the card. `pci_ids` is the text of the PCI ID list, if any.
pub fn find(drm_root: &Path, pci_ids: Option<&str>) -> Vec<Card> {
    let Ok(entries) = std::fs::read_dir(drm_root) else {
        return Vec::new();
    };
    // card0, card1, …; card0-DP-1 and the like are its outputs.
    let mut names: Vec<String> = entries
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| {
            n.strip_prefix("card")
                .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
        })
        .collect();
    names.sort_by_key(|n| n[4..].parse::<u32>().unwrap_or(u32::MAX));
    let mut cards: Vec<(u64, Card)> = names
        .iter()
        .map(|n| drm_root.join(n).join("device"))
        .filter(|d| d.join("gpu_busy_percent").exists())
        .map(|device| {
            let vram = sysfs::read_number(&device.join("mem_info_vram_total")).unwrap_or(0);
            let name = name_of(&device, pci_ids).unwrap_or_else(|| "GPU".into());
            (vram.max(0) as u64, Card { name, device })
        })
        .collect();
    // Stable, so cards with as much memory keep the kernel's order.
    cards.sort_by_key(|(vram, _)| std::cmp::Reverse(*vram));
    cards.into_iter().map(|(_, c)| c).collect()
}

impl Card {
    pub fn read(&self) -> Reading {
        let d = &self.device;
        let number = |file: &str| sysfs::read_number(&d.join(file));
        let bytes = |file: &str| number(file).and_then(|n| u64::try_from(n).ok());
        let hwmon = sysfs::first_hwmon(&d.join("hwmon"));
        let hw = |file: &str| {
            hwmon
                .as_ref()
                .and_then(|h| sysfs::read_number(&h.join(file)))
        };
        // Newer cards report the power as it is now, older ones an average.
        let micro_watts = hw("power1_average").or_else(|| hw("power1_input"));
        let clock = hwmon.as_ref().and_then(|h| {
            (sysfs::read(&h.join("freq1_label")).as_deref() == Some("sclk"))
                .then(|| sysfs::read_number(&h.join("freq1_input")))
                .flatten()
        });
        Reading {
            busy: number("gpu_busy_percent").map(|p| (p as f64).clamp(0.0, 100.0)),
            vram_used: bytes("mem_info_vram_used"),
            vram_total: bytes("mem_info_vram_total"),
            power: micro_watts.map(|uw| uw as f64 / 1e6),
            clock: clock.map(|hz| hz as f64 / 1e6),
        }
    }
}

/// The card's marketing name from the PCI ID list, such as `Radeon RX
/// 9070/9070 XT/9070 GRE`, from the part in brackets when there is one.
fn name_of(device: &Path, pci_ids: Option<&str>) -> Option<String> {
    let id = |file: &str| {
        let text = sysfs::read(&device.join(file))?;
        Some(text.trim_start_matches("0x").to_ascii_lowercase())
    };
    let full = lookup(pci_ids?, &id("vendor")?, &id("device")?)?;
    let short = match (full.find('['), full.rfind(']')) {
        (Some(a), Some(b)) if a < b => &full[a + 1..b],
        _ => full,
    };
    Some(short.trim().to_string())
}

/// A device's name in `pci.ids`: vendors start a line, their devices are
/// indented by one tab, and subsystems, indented by two, are skipped.
fn lookup<'a>(pci_ids: &'a str, vendor: &str, device: &str) -> Option<&'a str> {
    let mut in_vendor = false;
    for line in pci_ids.lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix('\t') {
            if in_vendor
                && !rest.starts_with('\t')
                && let Some((id, name)) = rest.split_once("  ")
                && id.eq_ignore_ascii_case(device)
            {
                return Some(name);
            }
        } else if in_vendor {
            // The next vendor: the device isn't listed.
            return None;
        } else {
            in_vendor = line
                .split_once("  ")
                .is_some_and(|(id, _)| id.eq_ignore_ascii_case(vendor));
        }
    }
    None
}

/// Reads the PCI ID list once, at start; it's large, and only changes with
/// a system update.
pub fn read_pci_ids(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempDir;

    const PCI_IDS: &str = "\
# a comment
1002  Advanced Micro Devices, Inc. [AMD/ATI]
\t13c0  Granite Ridge [Radeon 610M]
\t7550  Navi 48 [Radeon RX 9070/9070 XT/9070 GRE]
\t\t1002 7550  Some board
\t7551  Plain Name
10de  NVIDIA Corporation
\t7552  Not AMD's
";

    fn card(dir: &TempDir, n: u32, device: &str, vram: u64) {
        dir.files(
            &format!("drm/card{n}/device"),
            &[
                ("vendor", "0x1002"),
                ("device", device),
                ("gpu_busy_percent", "7"),
                ("mem_info_vram_used", "1000"),
                ("mem_info_vram_total", &vram.to_string()),
            ],
        );
    }

    #[test]
    fn looks_up_names_in_the_pci_list() {
        assert_eq!(
            lookup(PCI_IDS, "1002", "7550"),
            Some("Navi 48 [Radeon RX 9070/9070 XT/9070 GRE]")
        );
        assert_eq!(lookup(PCI_IDS, "1002", "7552"), None, "another vendor's");
        assert_eq!(lookup(PCI_IDS, "8086", "7550"), None);
    }

    #[test]
    fn finds_cards_that_report_busy_the_biggest_first() {
        let dir = TempDir::new("gpu");
        card(&dir, 0, "0x13c0", 512);
        card(&dir, 1, "0x7550", 16_000);
        card(&dir, 2, "0x7551", 100);
        card(&dir, 3, "0x9999", 50);
        // An output and a card with no busy file aren't cards to watch.
        dir.put("drm/card1-DP-1/status", "connected");
        dir.put("drm/card4/device/vendor", "0x10de");
        let names: Vec<String> = find(&dir.path("drm"), Some(PCI_IDS))
            .into_iter()
            .map(|c| c.name)
            .collect();
        assert_eq!(
            names,
            [
                "Radeon RX 9070/9070 XT/9070 GRE",
                "Radeon 610M",
                "Plain Name",
                "GPU"
            ]
        );
        assert!(find(&dir.path("missing"), None).is_empty());
        assert_eq!(find(&dir.path("drm"), None)[0].name, "GPU");
    }

    #[test]
    fn reads_busy_memory_power_and_clock() {
        let dir = TempDir::new("gpu");
        card(&dir, 1, "0x7550", 16_000);
        dir.files(
            "drm/card1/device/hwmon/hwmon5",
            &[
                ("power1_average", "31000000"),
                ("freq1_label", "sclk"),
                ("freq1_input", "802000000"),
            ],
        );
        let r = find(&dir.path("drm"), None)[0].read();
        assert_eq!(
            r,
            Reading {
                busy: Some(7.0),
                vram_used: Some(1000),
                vram_total: Some(16_000),
                power: Some(31.0),
                clock: Some(802.0),
            }
        );
    }

    #[test]
    fn integrated_graphics_report_power_now_and_a_sleeping_card_nothing() {
        let dir = TempDir::new("gpu");
        card(&dir, 0, "0x13c0", 512);
        dir.put("drm/card0/device/hwmon/hwmon6/power1_input", "42000000");
        let c = &find(&dir.path("drm"), None)[0];
        assert_eq!(c.read().power, Some(42.0));
        assert_eq!(c.read().clock, None, "no clock without the sclk label");
        dir.put("drm/card0/device/gpu_busy_percent", "");
        assert_eq!(c.read().busy, None);
    }
}
