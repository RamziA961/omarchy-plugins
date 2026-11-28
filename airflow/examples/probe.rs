//! Shows what airflow can see on this machine and whether it could drive
//! the fans, without changing anything: every sensor chip with its raw
//! labels, which ones airflow reads, and for the motherboard's fan chip
//! each header's mode, the safety timer, the driver's settings, and
//! whether this login may write the control files.
//!
//!     cargo run --example probe

use airflow::fanchip::{self, FanChip};
use airflow::groups;
use airflow::hwmon::{self, Kind};
use std::path::Path;
use std::process::Command;

fn main() {
    let root = Path::new(hwmon::ROOT);
    println!("Sensor chips under {}:", root.display());
    let mut dirs: Vec<_> = std::fs::read_dir(root)
        .map(|r| r.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    dirs.sort_by_key(|p| {
        let name = p.file_name().unwrap_or_default().to_string_lossy();
        name.trim_start_matches("hwmon")
            .parse::<u32>()
            .unwrap_or(u32::MAX)
    });
    for dir in &dirs {
        let driver = read(&dir.join("name")).unwrap_or_else(|| "?".into());
        let what = match Kind::of(&driver) {
            Some(kind) => format!("read as {kind:?}"),
            None => "skipped".into(),
        };
        println!(
            "  {} {driver}  ({what})",
            dir.file_name().unwrap_or_default().to_string_lossy()
        );
        for (prefix, unit) in [("temp", "m°C"), ("fan", "RPM")] {
            for n in 1..=16 {
                let Some(value) = read(&dir.join(format!("{prefix}{n}_input"))) else {
                    continue;
                };
                let label = read(&dir.join(format!("{prefix}{n}_label"))).unwrap_or_default();
                let name = format!("{prefix}{n}");
                println!("      {name:<7}{label:<16} {value} {unit}");
            }
        }
    }

    println!("\nWhat airflow shows (airflow sensors):");
    let chips = hwmon::read_all(root);
    for g in groups::arrange(&chips) {
        let names: Vec<&str> = g
            .temps
            .iter()
            .map(|t| t.label.as_str())
            .chain(g.fans.iter().map(|f| f.label.as_str()))
            .collect();
        println!("  {:<12} {}", g.part.title(), names.join(", "));
    }

    println!("\nFan control:");
    let Some(dir) = fanchip::find(root) else {
        println!(
            "  No {} fan chip. airflow can only drive an MSI board's fans; run bin/install there.",
            fanchip::DRIVER
        );
        driver_files();
        return;
    };
    let chip = FanChip::at(dir);
    println!("  {} at {}", fanchip::DRIVER, chip.dir().display());
    println!(
        "  safety timer: {}",
        match read(&chip.dir().join("fan_control_watchdog")).as_deref() {
            Some("0") => "off".to_string(),
            Some(s) => format!("armed, {s}s"),
            None => "missing (this driver is too old for airflow)".into(),
        }
    );
    println!("  header  name             mode    pwm  RPM    this login may write");
    for n in 1..=8 {
        let get = |f: &str| read(&chip.dir().join(f)).unwrap_or_else(|| "-".into());
        let mode = match get(&format!("pwm{n}_enable")).as_str() {
            "1" => "manual",
            "2" => "BIOS",
            other => other,
        }
        .to_string();
        let may = [format!("pwm{n}"), format!("pwm{n}_enable")]
            .iter()
            .map(|f| fanchip::writable(&chip.dir().join(f)))
            .collect::<Result<Vec<_>, _>>();
        println!(
            "  {n:<6}  {:<16} {mode:<7} {:<4} {:<6} {}",
            get(&format!("fan{n}_label")),
            get(&format!("pwm{n}")),
            get(&format!("fan{n}_input")),
            if may.is_ok() { "yes" } else { "no" }
        );
    }
    if let Err(e) = fanchip::writable(&chip.dir().join("fan_control_watchdog")) {
        println!("  {e}");
    }
    driver_files();
}

/// The driver, its settings, and the files bin/install puts in place.
fn driver_files() {
    println!("\nDriver and airflow's system files:");
    let loaded = Path::new("/sys/module").join(fanchip::DRIVER).exists();
    println!(
        "  {} loaded: {}",
        fanchip::DRIVER,
        if loaded { "yes" } else { "no" }
    );
    // The driver says which fan layout it picked, and whether curve
    // writes (msi_fan_brute_force) are on, once when it loads.
    if let Ok(out) = Command::new("journalctl")
        .args([
            "-k",
            "-b",
            "--no-pager",
            "-o",
            "cat",
            "--grep",
            "active fan config",
        ])
        .output()
        && let Some(line) = String::from_utf8_lossy(&out.stdout).lines().last()
    {
        println!("  kernel: {line}");
    }
    for f in [
        "/etc/modules-load.d/airflow.conf",
        "/etc/modprobe.d/airflow.conf",
        "/etc/udev/rules.d/90-airflow.rules",
    ] {
        let state = if Path::new(f).exists() {
            "present"
        } else {
            "missing"
        };
        println!("  {f}: {state}");
    }
    let in_group = |args: &[&str]| {
        Command::new("id").args(args).output().is_ok_and(|o| {
            String::from_utf8_lossy(&o.stdout)
                .split_whitespace()
                .any(|g| g == "airflow")
        })
    };
    let user = std::env::var("USER").unwrap_or_default();
    println!(
        "  airflow group: {} in it; this login {}",
        if in_group(&["-nG", &user]) {
            "you're"
        } else {
            "you're not"
        },
        if in_group(&["-nG"]) {
            "has it"
        } else {
            "doesn't have it yet (log out and back in)"
        }
    );
}

fn read(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}
