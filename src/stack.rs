//! Layered lighting: background and reactive effects blended on the PC, key by key.

use crate::k2he::{Hs, ROWS};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Solid,
    TwoColors,
    ColorCycle,
    Wave,
    WaveDown,
    Pinwheel,
    Spiral,
    KeyFade,
    Glow,
    Ripple,
    Cross,
}

impl Kind {
    pub const BACKGROUND: &'static [(Kind, &'static str)] = &[
        (Kind::Solid, "Solid color"),
        (Kind::TwoColors, "Two colors"),
        (Kind::ColorCycle, "Color cycle"),
        (Kind::Wave, "Rainbow, sideways"),
        (Kind::WaveDown, "Rainbow, downwards"),
        (Kind::Pinwheel, "Rainbow pinwheel"),
        (Kind::Spiral, "Rainbow spiral"),
    ];
    pub const REACTIVE: &'static [(Kind, &'static str)] = &[
        (Kind::KeyFade, "Pressed key"),
        (Kind::Glow, "Glow around the key"),
        (Kind::Ripple, "Ripple"),
        (Kind::Cross, "Row and column"),
    ];

    pub fn name(self) -> &'static str {
        Self::BACKGROUND.iter().chain(Self::REACTIVE).find(|x| x.0 == self).map_or("", |x| x.1)
    }
    pub fn reactive(self) -> bool {
        Self::REACTIVE.iter().any(|x| x.0 == self)
    }
    pub fn uses_color(self) -> bool {
        self.reactive() || matches!(self, Kind::Solid | Kind::TwoColors)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    pub kind: Kind,
    /// Degrees.
    pub hue: u16,
    /// Percent.
    pub sat: u8,
    /// Second color of `TwoColors`.
    pub hue2: u16,
    /// 1..=100
    pub speed: u8,
    /// How much it covers the layers below, in percent.
    pub strength: u8,
}

impl Layer {
    pub fn new(kind: Kind) -> Self {
        let (hue, sat) = if kind.reactive() { (0, 0) } else { (200, 100) };
        Self { kind, hue, sat, hue2: 300, speed: 50, strength: 100 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stack {
    pub enabled: bool,
    /// From bottom to top.
    pub layers: Vec<Layer>,
    /// Caps Lock indicator color (degrees, percent); None keeps the keyboard's own.
    pub caps: Option<(u16, u8)>,
}

impl Default for Stack {
    fn default() -> Self {
        Self { enabled: false, layers: vec![Layer::new(Kind::Wave), Layer::new(Kind::Ripple)], caps: None }
    }
}

struct Hit {
    key: (u8, u8),
    at: f32,
    /// None while the key is down.
    released: Option<f32>,
}

/// A light: its key and its center, in key units.
pub struct Led {
    pub key: (u8, u8),
    pub x: f32,
    pub y: f32,
}

#[derive(Default)]
pub struct Renderer {
    hits: Vec<Hit>,
    down: [u16; ROWS],
}

type Rgb = [f32; 3];

fn rgb(hue: f32, sat: f32) -> Rgb {
    let f = |n: f32| {
        let k = (n + hue.rem_euclid(360.0) / 60.0) % 6.0;
        1.0 - sat * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    [f(5.0), f(3.0), f(1.0)]
}

/// Brightness is dropped: the keyboard applies its own.
fn to_hs(c: Rgb) -> Hs {
    let max = c[0].max(c[1]).max(c[2]);
    let d = max - c[0].min(c[1]).min(c[2]);
    if max <= 0.0 || d / max < 0.004 {
        return (0, 0);
    }
    let h = if max == c[0] {
        (c[1] - c[2]) / d
    } else if max == c[1] {
        2.0 + (c[2] - c[0]) / d
    } else {
        4.0 + (c[0] - c[1]) / d
    };
    ((h.rem_euclid(6.0) / 6.0 * 255.0).round() as u8, (d / max * 255.0).round() as u8)
}

pub fn hs(hue: u16, sat: u8) -> Hs {
    ((hue as f32 / 360.0 * 255.0).round() as u8, (sat as f32 * 2.55).round() as u8)
}

/// How different two colors look, squared: a key press far outweighs a drifting background.
pub fn gap(a: Hs, b: Hs) -> f32 {
    let f = |c: Hs| rgb(c.0 as f32 / 255.0 * 360.0, c.1 as f32 / 255.0);
    let (a, b) = (f(a), f(b));
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum()
}

const LONGEST: f32 = 4.0;

impl Renderer {
    /// Feed the keys held down at time `t`, in seconds.
    pub fn keys(&mut self, now: [u16; ROWS], t: f32) {
        for r in 0..ROWS {
            for c in 0..16u8 {
                let (was, is) = (self.down[r] >> c & 1 != 0, now[r] >> c & 1 != 0);
                let key = (r as u8, c);
                if is && !was {
                    self.hits.push(Hit { key, at: t, released: None });
                } else if was && !is {
                    for h in self.hits.iter_mut().filter(|h| h.key == key && h.released.is_none()) {
                        h.released = Some(t);
                    }
                }
            }
        }
        self.down = now;
        self.hits.retain(|h| h.released.is_none_or(|r| t - r < LONGEST));
        let extra = self.hits.len().saturating_sub(24);
        self.hits.drain(..extra);
    }

    pub fn render(&self, layers: &[Layer], leds: &[Led], t: f32) -> Vec<Hs> {
        let place = |k: (u8, u8)| leds.iter().find(|l| l.key == k).map(|l| (l.x, l.y));
        let hits: Vec<_> = self.hits.iter().filter_map(|h| place(h.key).map(|p| (h, p))).collect();
        leds.iter()
            .map(|led| {
                let mut c = [1.0; 3];
                for l in layers {
                    let (color, alpha) = self.layer(l, led, &hits, t);
                    let a = alpha.clamp(0.0, 1.0) * l.strength as f32 / 100.0;
                    for i in 0..3 {
                        c[i] += (color[i] - c[i]) * a;
                    }
                }
                to_hs(c)
            })
            .collect()
    }

    fn layer(&self, l: &Layer, led: &Led, hits: &[(&Hit, (f32, f32))], t: f32) -> (Rgb, f32) {
        let own = rgb(l.hue as f32, l.sat as f32 / 100.0);
        let v = l.speed as f32 / 50.0;
        let (dx, dy) = (led.x - 8.0, led.y - 3.0);
        let rainbow = |deg: f32| (rgb(deg, 1.0), 1.0);
        match l.kind {
            Kind::Solid => (own, 1.0),
            Kind::TwoColors => {
                let m = 0.5 + 0.5 * (led.x * 0.4 - t * v * 1.5).sin();
                let other = rgb(l.hue2 as f32, l.sat as f32 / 100.0);
                (std::array::from_fn(|i| own[i] + (other[i] - own[i]) * m), 1.0)
            }
            Kind::ColorCycle => rainbow(t * v * 40.0),
            Kind::Wave => rainbow(led.x * 22.0 - t * v * 90.0),
            Kind::WaveDown => rainbow(led.y * 45.0 - t * v * 90.0),
            Kind::Pinwheel => rainbow(dy.atan2(dx).to_degrees() + t * v * 90.0),
            Kind::Spiral => rainbow(dy.atan2(dx).to_degrees() + dx.hypot(dy) * 25.0 - t * v * 90.0),
            _ => {
                let strongest = hits
                    .iter()
                    .map(|(h, p)| {
                        // Held keys stay lit; the fade starts when they are let go.
                        let fade = h.released.map_or(1.0, |r| 1.0 - (t - r) * v / 0.6).max(0.0);
                        let dist = (led.x - p.0).hypot(led.y - p.1);
                        match l.kind {
                            Kind::KeyFade => if h.key == led.key { fade } else { 0.0 },
                            Kind::Glow => fade * (1.0 - dist / 3.5).max(0.0),
                            Kind::Cross => {
                                let line = (led.y - p.1).abs() < 0.5 || (led.x - p.0).abs() < 0.6;
                                if line { fade * (1.0 - dist / 8.0).max(0.0) } else { 0.0 }
                            }
                            _ => {
                                let radius = (t - h.at) * v * 12.0;
                                (1.0 - (dist - radius).abs() / 1.3).max(0.0) * (1.0 - radius / 14.0).max(0.0)
                            }
                        }
                    })
                    .fold(0.0, f32::max);
                (own, strongest)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leds() -> Vec<Led> {
        (0..16).map(|c| Led { key: (2, c), x: c as f32 + 0.5, y: 2.5 }).collect()
    }

    #[test]
    fn reactive_layer_sits_on_the_background_and_fades() {
        let l = leds();
        let blue = Layer { hue: 240, ..Layer::new(Kind::Solid) };
        let white = Layer::new(Kind::KeyFade);
        let mut r = Renderer::default();
        assert!(r.render(&[blue, white], &l, 0.0).iter().all(|&c| c == hs(240, 100)));
        r.keys([0, 0, 1 << 5, 0, 0, 0], 1.0);
        let f = r.render(&[blue, white], &l, 3.0);
        assert_eq!((f[5], f[4]), ((0, 0), hs(240, 100)));
        r.keys([0; 6], 3.0);
        let mid = r.render(&[blue, white], &l, 3.3)[5];
        assert!(mid.0 == 170 && (100..160).contains(&mid.1), "{mid:?}");
        assert_eq!(r.render(&[blue, white], &l, 4.0)[5], hs(240, 100));
        // A half-strength layer never hides the background completely.
        r.keys([0, 0, 1, 0, 0, 0], 5.0);
        assert!(r.render(&[blue, Layer { strength: 50, ..white }], &l, 5.0)[0].1 > 100);
    }

    #[test]
    fn ripple_moves_outwards() {
        let l = leds();
        let mut r = Renderer::default();
        r.keys([0, 0, 1, 0, 0, 0], 0.0);
        let layers = [Layer { hue: 0, ..Layer::new(Kind::Solid) }, Layer::new(Kind::Ripple)];
        let palest = |t: f32| r.render(&layers, &l, t).iter().enumerate().min_by_key(|(_, c)| c.1).unwrap().0;
        assert_eq!(palest(0.0), 0);
        assert!(palest(0.5) > palest(0.2));
    }

    #[test]
    fn colors_survive_conversion() {
        for h in (0..360).step_by(30) {
            let got = to_hs(rgb(h as f32, 1.0));
            assert!((got.0 as i32 - hs(h, 100).0 as i32).abs() <= 1 && got.1 == 255, "{h}");
        }
    }
}
