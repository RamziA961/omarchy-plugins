//! Checks that airflow can drive one fan on this board, before you turn on
//! `mode = "on"`. Takes about 40 seconds:
//!
//! A. Arms the driver's safety timer, sets the fan faster than the BIOS
//!    has it, and watches its RPM; then hands it back.
//! B. Sets it again with a short timer that isn't renewed, and watches the
//!    driver hand it back by itself.
//!
//!     cargo run --example fantest -- "System fan 2"
//!
//! It touches only the fan you name, only ever speeds it up, and hands it
//! back however it ends. If it's killed, the safety timer hands the fan
//! back within 30 seconds. It needs write access: run bin/install, then
//! log out and back in.

use airflow::fanchip::{self, FanChip};
use airflow::groups;
use airflow::hwmon;
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

/// Covers part A, and a Ctrl-C at any point in it.
const LEASE: u32 = 30;
/// Short, so part B sees the driver hand the fan back by itself.
const SHORT_LEASE: u32 = 8;

/// Hands the fan back and stops the timer when the test ends: on success,
/// on an error, and on a panic.
struct HandBack<'a> {
    chip: &'a FanChip,
    n: u32,
}

impl Drop for HandBack<'_> {
    fn drop(&mut self) {
        let back = self.chip.release(self.n).is_ok();
        let off = self.chip.disarm().is_ok();
        println!(
            "Handed back: {}",
            if back && off {
                "the fan is on the BIOS again and the timer is off"
            } else {
                "couldn't write it; the safety timer hands it back within 30 seconds"
            }
        );
    }
}

fn main() -> ExitCode {
    let Some(name) = std::env::args().nth(1) else {
        eprintln!(
            "usage: cargo run --example fantest -- \"<fan>\"   (a name from `airflow sensors`)"
        );
        return ExitCode::FAILURE;
    };
    match run(&name) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("fantest: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(name: &str) -> Result<(), String> {
    let dir = fanchip::find(Path::new(hwmon::ROOT))
        .ok_or("no nct6687 fan chip; is the driver loaded? (bin/install adds it on MSI boards)")?;
    let chip = FanChip::at(dir);
    let n = chip.channels(&[name.to_string()], groups::fan_name, true)?[0].n;
    let get = |f: &str| {
        std::fs::read_to_string(chip.dir().join(f))
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|_| "?".into())
    };
    let number = |f: &str| get(f).parse::<u32>().unwrap_or(0);
    if chip.is_manual(n) {
        return Err(format!(
            "{name} is already driven by software (is the airflow service in `on` mode?); \
             stop that first so this test starts from the BIOS"
        ));
    }
    let start_rpm = number(&format!("fan{n}_input"));
    let start_pwm = number(&format!("pwm{n}"));
    // Faster than the BIOS has it, never slower.
    let target = (start_pwm + 60).clamp(180, 255) as u8;
    println!("{name} (header {n}): {start_rpm} RPM, pwm {start_pwm} on the BIOS");

    let watch = |secs: u32, note: &str| {
        let mut peak = 0;
        for i in 1..=secs {
            std::thread::sleep(Duration::from_secs(1));
            let rpm = number(&format!("fan{n}_input"));
            peak = peak.max(rpm);
            println!(
                "  {i:>2}s  rpm={rpm:<5} pwm={:<3} mode={} timer={}  {note}",
                get(&format!("pwm{n}")),
                if chip.is_manual(n) {
                    "manual"
                } else {
                    "BIOS  "
                },
                get("fan_control_watchdog"),
            );
        }
        peak
    };

    println!("\nA. Set to {target}/255 with a {LEASE}s safety timer:");
    chip.arm(LEASE)
        .map_err(|e| format!("couldn't arm the safety timer: {e}"))?;
    let peak = {
        let _back = HandBack { chip: &chip, n };
        chip.set(n, target).map_err(|e| {
            format!(
                "the chip refused the speed: {e}. On newer MSI boards case fans need the \
                 driver's msi_fan_brute_force option, which bin/install sets"
            )
        })?;
        watch(8, "airflow has it")
    };
    watch(4, "back on the BIOS");

    println!("\nB. Set it again with a {SHORT_LEASE}s timer that isn't renewed:");
    chip.arm(SHORT_LEASE)
        .map_err(|e| format!("couldn't arm the safety timer: {e}"))?;
    let handed_back = {
        let _back = HandBack { chip: &chip, n };
        chip.set(n, target)
            .map_err(|e| format!("couldn't set it: {e}"))?;
        watch(SHORT_LEASE + 4, "the driver should hand it back");
        !chip.is_manual(n)
    };

    println!("\nResults:");
    if peak > start_rpm + 100 {
        println!("  Setting a speed works: {start_rpm} → {peak} RPM.");
    } else {
        println!(
            "  The speed didn't take: {start_rpm} → {peak} RPM. Check the driver's fan layout \
             with `cargo run --example probe` before using `mode = \"on\"`."
        );
    }
    if handed_back {
        println!("  The safety timer works: the driver handed the fan back by itself.");
    } else {
        println!(
            "  The safety timer didn't hand the fan back; don't use `mode = \"on\"` on this board."
        );
    }
    Ok(())
}
