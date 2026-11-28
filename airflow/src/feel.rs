//! A word for how warm the machine is, from the CPU's temperature.
//!
//! The top two follow the config: Toasty from the yellow point, Boiling
//! from the red one. Below yellow, the 10 degrees just under it are Warm,
//! and anything under 40°C is Chilly; Cool is the rest.

use crate::config::Config;
use serde::{Deserialize, Serialize};

/// Under this the CPU is barely working, whatever the config says.
const CHILLY_BELOW: f64 = 40.0;
/// How far below the yellow point "Warm" starts.
const WARM_SPAN: f64 = 10.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Feel {
    Chilly,
    Cool,
    Warm,
    Toasty,
    Boiling,
}

impl Feel {
    pub fn of(cpu: f64, config: &Config) -> Feel {
        if cpu >= config.hot {
            Feel::Boiling
        } else if cpu >= config.warm {
            Feel::Toasty
        } else if cpu >= config.warm - WARM_SPAN {
            Feel::Warm
        } else if cpu >= CHILLY_BELOW {
            Feel::Cool
        } else {
            Feel::Chilly
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Feel::Chilly => "Chilly",
            Feel::Cool => "Cool",
            Feel::Warm => "Warm",
            Feel::Toasty => "Toasty",
            Feel::Boiling => "Boiling",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_scale() {
        let c = Config::default();
        let at = |t| Feel::of(t, &c);
        assert_eq!(at(25.0), Feel::Chilly);
        assert_eq!(at(40.0), Feel::Cool);
        assert_eq!(at(54.9), Feel::Cool);
        assert_eq!(at(55.0), Feel::Warm);
        assert_eq!(at(65.0), Feel::Toasty);
        assert_eq!(at(84.9), Feel::Toasty);
        assert_eq!(at(85.0), Feel::Boiling);
    }

    #[test]
    fn follows_the_configured_thresholds() {
        let c = Config {
            warm: 50.0,
            hot: 70.0,
            ..Config::default()
        };
        assert_eq!(
            Feel::of(42.0, &c),
            Feel::Warm,
            "Warm starts 10 below yellow"
        );
        assert_eq!(Feel::of(39.0, &c), Feel::Chilly, "Chilly stays under 40");
        assert_eq!(Feel::of(60.0, &c), Feel::Toasty);
        assert_eq!(Feel::of(70.0, &c), Feel::Boiling);
    }
}
