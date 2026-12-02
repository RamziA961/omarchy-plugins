//! Takes a reading of everything pulse shows, and keeps what it needs
//! between readings: the last CPU and process times, which percentages are
//! worked out from, and the graphs' history.

use crate::config::Config;
use crate::cpu::{Load, Snapshot};
use crate::gpu::{self, Card};
use crate::history::History;
use crate::memory::Usage;
use crate::procs::{self, Samples};
use crate::protocol::{self, Cpu, Gpu, Memory, State};
use common::theme::Heat;
use std::path::PathBuf;

/// Where readings come from. Tests point these at folders of their own.
#[derive(Clone, Debug)]
pub struct Sources {
    pub proc: PathBuf,
    pub drm: PathBuf,
    pub pci_ids: PathBuf,
}

impl Sources {
    pub fn system() -> Sources {
        Sources {
            proc: PathBuf::from("/proc"),
            drm: PathBuf::from(gpu::DRM_ROOT),
            pci_ids: PathBuf::from(gpu::PCI_IDS),
        }
    }
}

pub struct Sampler {
    sources: Sources,
    /// Found once: graphics cards don't come and go while running.
    cards: Vec<Card>,
    cpu: Option<Snapshot>,
    procs: Samples,
    cpu_history: History,
    memory_history: History,
    gpu_history: Vec<History>,
}

impl Sampler {
    /// Finds the graphics cards and takes the first CPU and process times,
    /// which the first `read` measures from.
    pub fn new(sources: Sources) -> Sampler {
        let pci_ids = gpu::read_pci_ids(&sources.pci_ids);
        let cards = gpu::find(&sources.drm, pci_ids.as_deref());
        Sampler {
            gpu_history: vec![History::default(); cards.len()],
            cards,
            cpu: Snapshot::read(&sources.proc.join("stat")),
            procs: procs::read_all(&sources.proc),
            cpu_history: History::default(),
            memory_history: History::default(),
            sources,
        }
    }

    /// Everything now, measured since the last reading.
    pub fn read(&mut self, config: &Config, theme: Heat) -> State {
        let proc = &self.sources.proc;
        let now = Snapshot::read(&proc.join("stat"));
        let ((percent, cores), elapsed) = match (&now, &self.cpu) {
            (Some(now), Some(before)) => (
                now.since(before),
                now.all.total.saturating_sub(before.all.total),
            ),
            _ => ((None, Vec::new()), 0),
        };
        if now.is_some() {
            self.cpu = now;
        }
        if let Some(p) = percent {
            self.cpu_history.push(p);
        }

        let processes = procs::read_all(proc);
        let (top_cpu, top_memory) = procs::top(&self.procs, &processes, elapsed, procs::TOP);
        self.procs = processes;

        let memory = Usage::read(&proc.join("meminfo")).map(|usage| {
            let percent = usage.percent();
            self.memory_history.push(percent);
            Memory {
                usage,
                percent,
                history: self.memory_history.to_vec(),
            }
        });

        let gpus = self
            .cards
            .iter()
            .zip(&mut self.gpu_history)
            .map(|(card, history)| {
                let reading = card.read();
                history.push(reading.busy.unwrap_or(0.0));
                Gpu {
                    name: card.name.clone(),
                    reading,
                    history: history.to_vec(),
                }
            })
            .collect();

        State {
            cpu: Cpu {
                percent,
                cores,
                load: Load::read(&proc.join("loadavg")),
                history: self.cpu_history.to_vec(),
            },
            memory,
            gpus,
            top_cpu,
            top_memory,
            busy: config.busy,
            maxed: config.maxed,
            theme,
            read_at: protocol::unix_now(),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::testing::{FakeProc, TempDir};

    /// A machine of two cores, one program and one graphics card.
    pub fn machine(dir: &TempDir) -> Sources {
        dir.put(
            "proc/stat",
            "cpu 0 0 0 100 0 0 0 0\ncpu0 0 0 0 50 0 0 0 0\ncpu1 0 0 0 50 0 0 0 0",
        );
        dir.put("proc/meminfo", "MemTotal: 1000 kB\nMemAvailable: 750 kB");
        dir.put("proc/loadavg", "1.00 0.50 0.25 1/100 42");
        dir.process("proc", 10, "cargo", 0, 25);
        dir.files(
            "drm/card0/device",
            &[("gpu_busy_percent", "30"), ("mem_info_vram_total", "8")],
        );
        Sources {
            proc: dir.path("proc"),
            drm: dir.path("drm"),
            pci_ids: dir.path("pci.ids"),
        }
    }

    #[test]
    fn measures_each_reading_from_the_last() {
        let dir = TempDir::new("sampler");
        let mut s = Sampler::new(machine(&dir));
        dir.put(
            "proc/stat",
            "cpu 50 0 0 150 0 0 0 0\ncpu0 40 0 0 60 0 0 0 0\ncpu1 10 0 0 90 0 0 0 0",
        );
        dir.process("proc", 10, "cargo", 25, 25);
        let state = s.read(&Config::default(), Heat::default());
        assert_eq!(state.cpu.percent, Some(50.0));
        assert_eq!(state.cpu.cores, [80.0, 20.0]);
        assert_eq!(state.cpu.history, [50.0]);
        assert_eq!(state.cpu.load.unwrap().one, 1.0);
        assert_eq!(state.top_cpu[0].name, "cargo");
        assert_eq!(state.top_cpu[0].cpu, 25.0);
        let memory = state.memory.unwrap();
        assert_eq!((memory.percent, memory.history.len()), (25.0, 1));
        assert_eq!(state.gpus.len(), 1);
        assert_eq!(
            (state.gpus[0].name.as_str(), state.gpus[0].reading.busy),
            ("GPU", Some(30.0))
        );

        // Nothing changed: no time passed, so no CPU figure, but memory and
        // the card still add to their graphs.
        let state = s.read(&Config::default(), Heat::default());
        assert_eq!(state.cpu.percent, None);
        assert_eq!(state.cpu.history.len(), 1);
        assert_eq!(state.memory.unwrap().history.len(), 2);
        assert_eq!(state.gpus[0].history, [30.0, 30.0]);
        assert!(state.top_cpu.is_empty());
    }

    #[test]
    fn a_machine_without_proc_still_reads() {
        let dir = TempDir::new("sampler");
        let mut s = Sampler::new(Sources {
            proc: dir.path("proc"),
            drm: dir.path("drm"),
            pci_ids: dir.path("pci.ids"),
        });
        let state = s.read(&Config::default(), Heat::default());
        assert_eq!(state.cpu, Cpu::default());
        assert!(state.memory.is_none() && state.gpus.is_empty());
    }
}
