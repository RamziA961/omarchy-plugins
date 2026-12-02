//! How much memory and swap is in use, from `/proc/meminfo`.

use serde::{Deserialize, Serialize};

/// Bytes. `used` is what programs hold and can't be given back: everything
/// but what the kernel says is available, as `btop` and GNOME's monitor
/// count it. `cache` is what `free` calls buff/cache: files kept in memory,
/// handed back as soon as anything needs the room.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub total: u64,
    pub used: u64,
    pub available: u64,
    pub cache: u64,
    pub swap_total: u64,
    pub swap_used: u64,
}

impl Usage {
    pub fn parse(text: &str) -> Option<Usage> {
        let field = |name: &str| -> Option<u64> {
            text.lines().find_map(|line| {
                let rest = line.strip_prefix(name)?.strip_prefix(':')?;
                let kib: u64 = rest.split_whitespace().next()?.parse().ok()?;
                Some(kib * 1024)
            })
        };
        let total = field("MemTotal")?;
        let available = field("MemAvailable")?.min(total);
        let cache = field("Buffers").unwrap_or(0)
            + field("Cached").unwrap_or(0)
            + field("SReclaimable").unwrap_or(0);
        let swap_total = field("SwapTotal").unwrap_or(0);
        let swap_free = field("SwapFree").unwrap_or(0).min(swap_total);
        Some(Usage {
            total,
            used: total - available,
            available,
            cache,
            swap_total,
            swap_used: swap_total - swap_free,
        })
    }

    pub fn read(path: &std::path::Path) -> Option<Usage> {
        Usage::parse(&std::fs::read_to_string(path).ok()?)
    }

    /// The share of memory in use, in percent.
    pub fn percent(&self) -> f64 {
        if self.total == 0 {
            return 0.0;
        }
        self.used as f64 * 100.0 / self.total as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MEMINFO: &str = "\
MemTotal:       32000000 kB
MemFree:         5000000 kB
MemAvailable:   20000000 kB
Buffers:          100000 kB
Cached:         16000000 kB
SwapCached:            0 kB
SReclaimable:     900000 kB
SwapTotal:       8000000 kB
SwapFree:        7500000 kB
";

    #[test]
    fn used_is_everything_not_available() {
        let m = Usage::parse(MEMINFO).unwrap();
        assert_eq!(m.total, 32_000_000 * 1024);
        assert_eq!(m.used, 12_000_000 * 1024);
        assert_eq!(m.available, 20_000_000 * 1024);
        assert_eq!(m.cache, 17_000_000 * 1024);
        assert_eq!(m.swap_used, 500_000 * 1024);
        assert_eq!(m.percent(), 37.5);
    }

    #[test]
    fn swap_cached_isnt_cached_and_no_swap_is_fine() {
        let m = Usage::parse("MemTotal: 100 kB\nMemAvailable: 40 kB\n").unwrap();
        assert_eq!((m.swap_total, m.swap_used, m.cache), (0, 0, 0));
        assert_eq!(m.used, 60 * 1024);
    }

    #[test]
    fn missing_totals_read_as_nothing() {
        assert_eq!(Usage::parse("MemFree: 1 kB\n"), None);
        assert_eq!(Usage::parse(""), None);
        assert_eq!(Usage::default().percent(), 0.0);
    }
}
