//! An sRGB color and the blend used for fades.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

pub const BLACK: Rgb = Rgb { r: 0, g: 0, b: 0 };

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Rgb { r, g, b }
    }

    /// Reads `#rrggbb` or `rrggbb`, and Hyprland's `aarrggbb`, whose alpha
    /// means nothing to an LED and is dropped.
    pub fn parse(text: &str) -> Option<Rgb> {
        let hex = text.trim().trim_start_matches('#');
        let hex = match hex.len() {
            6 => hex,
            8 => &hex[2..],
            _ => return None,
        };
        let value = u32::from_str_radix(hex, 16).ok()?;
        Some(Rgb::new(
            (value >> 16) as u8,
            (value >> 8) as u8,
            value as u8,
        ))
    }

    pub fn hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }

    /// Blends in linear light rather than straight sRGB, so a fade between
    /// two bright colors doesn't sag into a muddy, darker middle.
    pub fn mix(self, other: Rgb, t: f64) -> Rgb {
        let t = t.clamp(0.0, 1.0);
        let channel = |a: u8, b: u8| {
            let (a, b) = (to_linear(a), to_linear(b));
            from_linear(a + (b - a) * t)
        };
        Rgb::new(
            channel(self.r, other.r),
            channel(self.g, other.g),
            channel(self.b, other.b),
        )
    }

    /// Pushes a color toward full saturation, keeping its hue and its
    /// brightest channel. Themes pick soft colors for a dark screen, but an
    /// LED makes softness by adding white light, so a theme's pastel reads
    /// as washed out on a fan. `amount` 0 leaves the color as it is; 1
    /// removes the white entirely.
    pub fn vivid(self, amount: f64) -> Rgb {
        let amount = amount.clamp(0.0, 1.0);
        let max = self.r.max(self.g).max(self.b) as f64;
        let min = self.r.min(self.g).min(self.b) as f64;
        if max == 0.0 || max == min {
            // Black and grays have no hue to saturate toward.
            return self;
        }
        // Scaling each channel's distance from the top keeps the hue; the
        // smallest channel goes from `min` toward zero.
        let target_min = min * (1.0 - amount);
        let scale = (max - target_min) / (max - min);
        let channel = |c: u8| (max - (max - c as f64) * scale).round().clamp(0.0, 255.0) as u8;
        Rgb::new(channel(self.r), channel(self.g), channel(self.b))
    }
}

fn to_linear(c: u8) -> f64 {
    let c = c as f64 / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn from_linear(c: f64) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let s = if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round() as u8
}

/// Eases a fade in and out, so colors linger a little before moving on.
pub fn smoothstep(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_theme_and_hyprland_forms() {
        assert_eq!(Rgb::parse("#7aa2f7"), Some(Rgb::new(0x7a, 0xa2, 0xf7)));
        assert_eq!(Rgb::parse("ff7aa2f7"), Some(Rgb::new(0x7a, 0xa2, 0xf7)));
        assert_eq!(Rgb::parse("#7aa2"), None);
        assert_eq!(Rgb::parse("#zzzzzz"), None);
    }

    #[test]
    fn mix_hits_both_ends_exactly() {
        let a = Rgb::new(0xf7, 0x76, 0x8e);
        let b = Rgb::new(0x7a, 0xa2, 0xf7);
        assert_eq!(a.mix(b, 0.0), a);
        assert_eq!(a.mix(b, 1.0), b);
        assert_eq!(a.hex(), "#f7768e");
    }

    #[test]
    fn vivid_removes_white_and_keeps_hue() {
        let red = Rgb::new(0xf7, 0x76, 0x8e);
        assert_eq!(red.vivid(0.0), red);
        let full = red.vivid(1.0);
        assert_eq!((full.r, full.g), (0xf7, 0));
        // The blue channel stays in proportion, so it's still a pink-red.
        assert!(full.b > 0 && full.b < 0x40);
        assert_eq!(Rgb::new(9, 9, 9).vivid(1.0), Rgb::new(9, 9, 9));
        assert_eq!(BLACK.vivid(1.0), BLACK);
    }
}
