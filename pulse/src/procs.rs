//! The busiest programs, by CPU and by memory, from `/proc/<pid>`.
//!
//! Processes with the same name are added together, so a browser's dozens
//! of processes show as one line with a count. Memory is each process's
//! resident memory added up, which counts memory they share more than once:
//! a fair guide to which program is biggest, not an exact figure.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

/// The size of a memory page. `statm` counts pages; every x86-64 kernel,
/// which is what Omarchy runs on, uses 4 KiB pages.
const PAGE: u64 = 4096;
/// How many programs each list holds.
pub const TOP: usize = 5;

/// One process, as read now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sample {
    pub name: String,
    /// CPU time used since it started, in jiffies, its threads included.
    pub jiffies: u64,
    /// Resident memory, in bytes.
    pub memory: u64,
}

/// Every process, by pid.
pub type Samples = HashMap<u32, Sample>;

/// A program in a top list: its processes added together.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Program {
    pub name: String,
    /// How many processes it has.
    pub count: u32,
    /// Its share of the whole CPU, in percent, so the programs add up to the
    /// CPU's own figure.
    pub cpu: f64,
    /// Bytes.
    pub memory: u64,
}

/// Reads every process under `proc_root`. One that exits midway is just
/// left out.
pub fn read_all(proc_root: &Path) -> Samples {
    let Ok(entries) = std::fs::read_dir(proc_root) else {
        return Samples::new();
    };
    entries
        .flatten()
        .filter_map(|e| {
            let pid: u32 = e.file_name().to_str()?.parse().ok()?;
            let stat = std::fs::read_to_string(e.path().join("stat")).ok()?;
            let (name, jiffies) = parse_stat(&stat)?;
            // Kernel threads have no memory of their own and read 0.
            let memory = std::fs::read_to_string(e.path().join("statm"))
                .ok()
                .and_then(|t| parse_statm(&t))
                .unwrap_or(0);
            Some((
                pid,
                Sample {
                    name,
                    jiffies,
                    memory,
                },
            ))
        })
        .collect()
}

/// The name and CPU time from `/proc/<pid>/stat`. The name sits in
/// parentheses and may hold spaces and parentheses of its own, so the
/// fields are counted from the last `)`.
fn parse_stat(text: &str) -> Option<(String, u64)> {
    let open = text.find('(')?;
    let close = text.rfind(')')?;
    let name = text.get(open + 1..close)?.to_string();
    let fields: Vec<&str> = text.get(close + 1..)?.split_whitespace().collect();
    // After the name: state is field 3, utime 14, stime 15.
    let user: u64 = fields.get(11)?.parse().ok()?;
    let system: u64 = fields.get(12)?.parse().ok()?;
    Some((name, user + system))
}

/// Resident memory from `/proc/<pid>/statm`, its second field, in bytes.
fn parse_statm(text: &str) -> Option<u64> {
    let pages: u64 = text.split_whitespace().nth(1)?.parse().ok()?;
    Some(pages * PAGE)
}

/// The top programs by CPU and by memory, from two readings
/// `elapsed` jiffies of the whole CPU apart (every core's time added up). A
/// process that wasn't there in `before` has used no CPU yet, as far as
/// pulse can tell. Ties go by name, so the lists don't shuffle.
pub fn top(
    before: &Samples,
    now: &Samples,
    elapsed: u64,
    n: usize,
) -> (Vec<Program>, Vec<Program>) {
    let mut programs: HashMap<&str, Program> = HashMap::new();
    for (pid, s) in now {
        let used = before
            .get(pid)
            .filter(|b| b.name == s.name)
            .map_or(0, |b| s.jiffies.saturating_sub(b.jiffies));
        let p = programs.entry(&s.name).or_insert_with(|| Program {
            name: s.name.clone(),
            count: 0,
            cpu: 0.0,
            memory: 0,
        });
        p.count += 1;
        if elapsed > 0 {
            p.cpu += used as f64 * 100.0 / elapsed as f64;
        }
        p.memory += s.memory;
    }
    let all: Vec<Program> = programs.into_values().collect();
    let mut by_cpu: Vec<Program> = all.iter().filter(|p| p.cpu > 0.0).cloned().collect();
    by_cpu.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then_with(|| a.name.cmp(&b.name)));
    by_cpu.truncate(n);
    for p in &mut by_cpu {
        p.cpu = p.cpu.min(100.0);
    }
    let mut by_memory: Vec<Program> = all.into_iter().filter(|p| p.memory > 0).collect();
    by_memory.sort_by(|a, b| b.memory.cmp(&a.memory).then_with(|| a.name.cmp(&b.name)));
    by_memory.truncate(n);
    (by_cpu, by_memory)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{FakeProc, TempDir};

    #[test]
    fn reads_names_with_spaces_and_parentheses() {
        let stat = "42 (Web Content (x)) S 1 1 1 0 -1 0 0 0 0 0 30 12 0 0 20 0 1 0 1 1 1";
        assert_eq!(parse_stat(stat), Some(("Web Content (x)".into(), 42)));
        assert_eq!(parse_stat("42 (short) S 1"), None);
        assert_eq!(parse_statm("1000 250 10"), Some(250 * PAGE));
        assert_eq!(parse_statm("1000"), None);
    }

    #[test]
    fn reads_every_process_and_skips_the_rest() {
        let dir = TempDir::new("procs");
        dir.process("proc", 1, "systemd", 100, 3000);
        dir.process("proc", 2, "kthreadd", 5, 0);
        dir.put("proc/meminfo", "MemTotal: 1 kB");
        dir.put("proc/77/stat", "garbage");
        let all = read_all(&dir.path("proc"));
        assert_eq!(all.len(), 2);
        assert_eq!(
            all[&1],
            Sample {
                name: "systemd".into(),
                jiffies: 100,
                memory: 3000 * PAGE
            }
        );
        assert_eq!(all[&2].memory, 0);
        assert!(read_all(&dir.path("missing")).is_empty());
    }

    fn sample(name: &str, jiffies: u64, memory: u64) -> Sample {
        Sample {
            name: name.into(),
            jiffies,
            memory,
        }
    }

    #[test]
    fn adds_up_programs_and_ranks_them() {
        let before: Samples = [
            (1, sample("brave", 100, 0)),
            (2, sample("brave", 100, 0)),
            (3, sample("cargo", 0, 0)),
            (4, sample("idle", 5, 0)),
        ]
        .into();
        let now: Samples = [
            (1, sample("brave", 110, 300)),
            (2, sample("brave", 120, 300)),
            (3, sample("cargo", 50, 100)),
            (4, sample("idle", 5, 900)),
            // New since: no CPU counted yet.
            (5, sample("rustc", 400, 50)),
        ]
        .into();
        let (cpu, memory) = top(&before, &now, 200, 5);
        let names = |l: &[Program]| l.iter().map(|p| p.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&cpu), ["cargo", "brave"], "idle ones are left out");
        assert_eq!(cpu[0].cpu, 25.0);
        assert_eq!((cpu[1].cpu, cpu[1].count), (15.0, 2));
        assert_eq!(names(&memory), ["idle", "brave", "cargo", "rustc"]);
        assert_eq!(memory[1].memory, 600);
        let (cpu, memory) = top(&before, &now, 200, 1);
        assert_eq!((cpu.len(), memory.len()), (1, 1));
    }

    #[test]
    fn a_reused_pid_and_no_elapsed_time_count_no_cpu() {
        let before: Samples = [(1, sample("old", 0, 0))].into();
        let now: Samples = [(1, sample("new", 500, 1))].into();
        assert!(top(&before, &now, 100, 5).0.is_empty());
        let now: Samples = [(1, sample("old", 500, 1))].into();
        assert!(top(&before, &now, 0, 5).0.is_empty());
    }
}
