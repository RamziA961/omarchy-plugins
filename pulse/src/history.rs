//! The last few minutes of a figure, for the graphs.

use std::collections::VecDeque;

/// Two minutes of readings, one a second: long enough to see what a build
/// or a game did, short enough to send whole every second.
pub const LENGTH: usize = 120;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct History(VecDeque<f64>);

impl History {
    /// Adds a reading, dropping the oldest once full.
    pub fn push(&mut self, value: f64) {
        if self.0.len() == LENGTH {
            self.0.pop_front();
        }
        self.0.push_back(value);
    }

    /// Oldest first.
    pub fn to_vec(&self) -> Vec<f64> {
        self.0.iter().copied().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_latest_readings_oldest_first() {
        let mut h = History::default();
        assert!(h.to_vec().is_empty());
        for i in 0..LENGTH + 5 {
            h.push(i as f64);
        }
        let v = h.to_vec();
        assert_eq!(v.len(), LENGTH);
        assert_eq!(v[0], 5.0);
        assert_eq!(v[LENGTH - 1], (LENGTH + 4) as f64);
    }
}
