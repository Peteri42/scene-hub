//! Pure effect math — a faithful port of `lights-fx.py::publish_tick` and
//! `hsv_to_rgb`. No I/O, no clocks: the caller passes `now` and the effect
//! context, we return the Z2MQTT `set` payload.

use serde_json::{json, Map, Value};

use crate::commands::Fx;

/// Hue offsets (degrees) for the 3-bulb `wave` effect.
pub fn wave_offset(bulb: &str) -> f64 {
    match bulb {
        "bulb_1" => 0.0,
        "bulb_2" => 120.0,
        "bulb_3" => 240.0,
        _ => 0.0,
    }
}

/// Python's `round()`: half-to-even (banker's) rounding to an integer.
pub fn round_even(x: f64) -> f64 {
    x.round_ties_even()
}

/// Python's `round(x, 1)` — one decimal place. Python rounds correctly from
/// the exact binary value (ties-to-even); Rust's `{:.1}` formatting does the
/// same, so format and reparse instead of the lossy `round(x*10)/10` trick
/// (0.95 rounds to 0.9 in both languages, but 9.499999999999998 -> 9.0).
pub fn round1(x: f64) -> f64 {
    if !x.is_finite() {
        return x;
    }
    format!("{x:.1}").parse().unwrap_or(x)
}

/// Small seedable xorshift64* PRNG standing in for Python's `random` module.
/// Exact value sequences need not match Python (unseeded there anyway); the
/// distributions and clamps do.
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(if seed == 0 { 0x9E3779B97F4A7C15 } else { seed })
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545F4914F6CDD1D)
    }

    /// Uniform in [0, 1) like Python's `random.random()`.
    pub fn next_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Uniform in [a, b) like Python's `random.uniform(a, b)`.
    pub fn uniform(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.next_f64()
    }
}

/// Per-bulb effect context (Python's `fx[bulb]` dict).
#[derive(Debug, Clone)]
pub struct FxCtx {
    pub fx: Fx,
    pub speed: f64,
    pub start: f64,
    pub next: f64,
    pub first: bool,
    /// candle random-walk level
    pub level: f64,
    /// base brightness (snapshot brightness or 128)
    pub base: i64,
}

impl FxCtx {
    pub fn new(fx: Fx, speed: f64, now: f64, base: i64) -> FxCtx {
        FxCtx { fx, speed, start: now, next: 0.0, first: true, level: 1.0, base }
    }
}

/// Hue in degrees, s=v=1 -> 0-255 rgb (Python `hsv_to_rgb`).
pub fn hsv_to_rgb(h: f64) -> (u8, u8, u8) {
    let h = h.rem_euclid(360.0) / 60.0;
    let i = h.floor() as usize;
    let f = h - h.floor();
    let q = 1.0 - f;
    let t = f;
    let (r, g, b) = match i % 6 {
        0 => (1.0, t, q),
        1 => (q, 1.0, t),
        2 => (t, q, 1.0),
        3 => (1.0, q, t),
        4 => (t, 1.0, q),
        _ => (q, t, 1.0),
    };
    (
        round_even(255.0 * r) as u8,
        round_even(255.0 * g) as u8,
        round_even(255.0 * b) as u8,
    )
}

/// Compute and return the next `set` payload for this bulb. Mutates the
/// context exactly like `publish_tick` (clears `first`, advances candle
/// `level`).
pub fn tick_payload(bulb: &str, c: &mut FxCtx, now: f64, rng: &mut Rng) -> Value {
    let t = now - c.start;
    let first = c.first;
    c.first = false;
    // First publish of an effect turns the bulb on.
    let mut pl = Map::new();
    if first {
        pl.insert("state".into(), json!("ON"));
    }
    match c.fx {
        Fx::Breathe => {
            let iv = (0.8 / c.speed).clamp(0.4, 1.0);
            // sinusoid between 30% and 100% of base, period 5s/speed, starts dim
            let lv = 0.65 - 0.35 * (2.0 * std::f64::consts::PI * c.speed * t / 5.0).cos();
            let b = 1.0f64.max(round_even(c.base as f64 * lv)) as i64;
            pl.insert("brightness".into(), json!(b));
            pl.insert("transition".into(), json!(round1(iv + 0.15)));
        }
        Fx::Candle => {
            let iv = (0.8 / c.speed).clamp(0.4, 1.2);
            let mut lv = c.level + rng.uniform(-0.045, 0.045); // smooth-ish random walk
            if rng.next_f64() < 0.06 {
                lv = rng.uniform(0.55, 0.70); // occasional dip
            } else if lv < 0.75 {
                lv += rng.uniform(0.02, 0.06); // drift back into band
            }
            c.level = lv.clamp(0.5, 1.0);
            let b = 1.0f64.max(round_even(c.base as f64 * c.level)) as i64;
            pl.insert("brightness".into(), json!(b));
            pl.insert("transition".into(), json!(round1(iv)));
            if first {
                pl.insert("color_temp".into(), json!(350)); // lock warm white once
            }
        }
        Fx::Rainbow | Fx::Wave => {
            // 360 degrees per 20s/speed, wave offsets by bulb
            let offset = if c.fx == Fx::Wave { wave_offset(bulb) } else { 0.0 };
            let (r, g, b) = hsv_to_rgb(18.0 * c.speed * t + offset);
            pl.insert("brightness".into(), json!(254));
            let mut col = Map::new();
            col.insert("r".into(), json!(r));
            col.insert("g".into(), json!(g));
            col.insert("b".into(), json!(b));
            pl.insert("color".into(), Value::Object(col));
            pl.insert("transition".into(), json!(1.2));
        }
    }
    Value::Object(pl)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(fx: Fx, speed: f64) -> FxCtx {
        FxCtx::new(fx, speed, 0.0, 128)
    }

    fn brightness(pl: &Value) -> i64 {
        pl["brightness"].as_i64().unwrap()
    }

    #[test]
    fn hsv_matches_python_reference() {
        // Reference values are the actual output of the Python daemon's
        // hsv_to_rgb (its (1, t, q)-style tuples are nonstandard — hue 0 is
        // magenta; parity, not color theory, is the contract).
        assert_eq!(hsv_to_rgb(0.0), (255, 0, 255));
        assert_eq!(hsv_to_rgb(30.0), (255, 128, 128));
        assert_eq!(hsv_to_rgb(60.0), (255, 255, 0));
        assert_eq!(hsv_to_rgb(120.0), (0, 255, 255));
        assert_eq!(hsv_to_rgb(378.0), (255, 76, 178)); // == hsv(18)
        assert_eq!(hsv_to_rgb(360.0), hsv_to_rgb(0.0));
        assert_eq!(hsv_to_rgb(-90.0), hsv_to_rgb(270.0));
        assert_eq!(hsv_to_rgb(450.0), hsv_to_rgb(90.0));
    }

    #[test]
    fn python_rounding_semantics() {
        assert_eq!(round_even(0.5), 0.0); // banker's: ties to even
        assert_eq!(round_even(1.5), 2.0);
        assert_eq!(round_even(2.5), 2.0);
        assert_eq!(round_even(255.0 * 0.7), 178.0); // 255*0.7 is < .5 below
        // matches Python: round(0.95, 1) == 0.9, round(0.8+0.15, 1) == 1.0
        assert_eq!(round1(0.95), 0.9);
        assert_eq!(round1(0.8 + 0.15), 1.0);
        assert_eq!(round1(0.84), 0.8);
        assert_eq!(round1(0.86), 0.9);
    }

    #[test]
    fn breathe_waveform_stays_in_band_and_starts_dim() {
        let mut c = ctx(Fx::Breathe, 1.0);
        let mut rng = Rng::new(1);
        // t = 0 -> cos(0) = 1 -> lv = 0.3 (starts dim)
        let pl = tick_payload("bulb_1", &mut c, 0.0, &mut rng);
        assert_eq!(pl["state"], "ON"); // first publish
        assert_eq!(brightness(&pl), 38); // round(128 * 0.3)
        // transition = round(0.8 + 0.15, 1) = 1.0 in Python
        assert_eq!(pl["transition"].as_f64().unwrap(), 1.0);
        // full period sweep stays within [30%, 100%] of base and hits both ends
        let (mut lo, mut hi) = (i64::MAX, 0i64);
        for i in 0..500 {
            let mut c = ctx(Fx::Breathe, 1.0);
            let pl = tick_payload("bulb_1", &mut c, i as f64 * 0.01, &mut rng);
            let b = brightness(&pl);
            lo = lo.min(b);
            hi = hi.max(b);
        }
        assert!(lo >= 38 && hi <= 128, "lo={lo} hi={hi}");
        assert_eq!(lo, 38);
        assert_eq!(hi, 128);
    }

    #[test]
    fn breathe_never_publishes_zero_brightness() {
        let mut c = FxCtx::new(Fx::Breathe, 1.0, 0.0, 1);
        let mut rng = Rng::new(2);
        let pl = tick_payload("bulb_1", &mut c, 0.0, &mut rng);
        assert_eq!(brightness(&pl), 1);
    }

    #[test]
    fn candle_random_walk_stays_in_band() {
        let mut c = FxCtx::new(Fx::Candle, 1.0, 0.0, 254);
        let mut rng = Rng::new(42);
        let mut dips = 0;
        for _ in 0..5000 {
            let pl = tick_payload("bulb_1", &mut c, 0.0, &mut rng);
            let b = brightness(&pl);
            // level band 0.5..1.0 of base 254
            assert!((127..=254).contains(&b), "out of band: {b}");
            if (139..=178).contains(&b) {
                dips += 1; // values from the 0.55-0.70 dip region
            }
            assert_eq!(pl["transition"].as_f64().unwrap(), 0.8);
        }
        assert!(dips > 0, "expected occasional dips into 0.55-0.70 level");
    }

    #[test]
    fn candle_first_publish_locks_color_temp() {
        let mut c = FxCtx::new(Fx::Candle, 1.0, 0.0, 200);
        let mut rng = Rng::new(7);
        let pl = tick_payload("bulb_1", &mut c, 0.0, &mut rng);
        assert_eq!(pl["state"], "ON");
        assert_eq!(pl["color_temp"], 350);
        let pl2 = tick_payload("bulb_1", &mut c, 1.0, &mut rng);
        assert!(pl2.get("state").is_none());
        assert!(pl2.get("color_temp").is_none());
    }

    #[test]
    fn candle_interval_clamps() {
        for (speed, want) in [(3.0, 0.4), (0.2, 1.2), (1.0, 0.8)] {
            let mut c = FxCtx::new(Fx::Candle, speed, 0.0, 254);
            let pl = tick_payload("bulb_1", &mut c, 0.0, &mut Rng::new(9));
            assert_eq!(pl["transition"].as_f64().unwrap(), want, "speed {speed}");
        }
    }

    #[test]
    fn rainbow_and_wave_colors_and_offsets() {
        let mut rng = Rng::new(3);
        // rainbow: all bulbs same hue, advancing 18 deg/s at speed 1
        let mut c = ctx(Fx::Rainbow, 1.0);
        let pl = tick_payload("bulb_2", &mut c, 0.0, &mut rng);
        assert_eq!(pl["color"]["r"], 255);
        assert_eq!(pl["color"]["g"], 0);
        assert_eq!(pl["brightness"], 254);
        assert_eq!(pl["transition"], 1.2);
        // wave: fixed 0/120/240 hue offsets at t=0; colors are the Python
        // formula's own output (its tuples fold 120 and 240 to the same one)
        let want = [(255u8, 0u8, 255u8), (0, 255, 255), (0, 255, 255)];
        for (b, w) in ["bulb_1", "bulb_2", "bulb_3"].iter().zip(want) {
            let mut c = ctx(Fx::Wave, 1.0);
            let pl = tick_payload(b, &mut c, 0.0, &mut rng);
            let col = &pl["color"];
            assert_eq!((col["r"].as_u64().unwrap() as u8, col["g"].as_u64().unwrap() as u8, col["b"].as_u64().unwrap() as u8), w, "{b}");
        }
    }

    #[test]
    fn first_publish_includes_state_then_not() {
        let mut c = ctx(Fx::Breathe, 1.0);
        let mut rng = Rng::new(5);
        let pl = tick_payload("bulb_1", &mut c, 0.0, &mut rng);
        assert_eq!(pl["state"], "ON");
        let pl = tick_payload("bulb_1", &mut c, 1.0, &mut rng);
        assert!(pl.get("state").is_none());
    }
}
