//! Engine state machine: device cache, pre-effect snapshots, per-bulb effect
//! contexts and publish scheduling. All MQTT traffic goes through the
//! [`Publisher`] trait so tests run without a broker (or, in the binary,
//! through a dry-run logger while the Python daemon is still active).

use std::collections::HashMap;

use serde_json::{json, Map, Value};

use crate::commands::{self, Command, Decision, Fx, StopKind, BULBS};
use crate::effects::{self, FxCtx, Rng};

pub const TOPIC_STATUS: &str = "lightsfx/status";
pub const TOPIC_COMMAND: &str = "lightsfx/command";
/// Published retained (and as the LWT) so a dead engine never leaves stale
/// effect status behind.
pub const NULL_STATUS: &str = r#"{"bulb_1":null,"bulb_2":null,"bulb_3":null}"#;

/// Anything that can push an MQTT publish. Implementations must never block
/// the engine; the real one logs and drops when the broker is down.
pub trait Publisher {
    fn publish(
        &mut self,
        topic: &str,
        payload: &str,
        retain: bool,
    ) -> impl std::future::Future<Output = ()> + Send;
}

/// Pre-effect bulb state, kept across effect replacements and restored on stop.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub state: Value,
    pub brightness: Option<i64>,
    pub color_temp: Option<i64>,
    pub xy: Option<(f64, f64)>,
}

/// Build a snapshot from the device cache entry — Python `snapshot()`.
pub fn snapshot_from(d: Option<&Map<String, Value>>) -> Snapshot {
    let empty = Map::new();
    let d = d.unwrap_or(&empty);
    let state = d.get("state").cloned().unwrap_or(json!("ON"));
    let brightness = d.get("brightness").and_then(|v| v.as_i64());
    let color_temp = if d.get("color_mode") == Some(&json!("color_temp")) || d.contains_key("color_temp")
    {
        d.get("color_temp").and_then(|v| v.as_i64())
    } else {
        None
    };
    let xy = if d.get("color_mode") != Some(&json!("color_temp")) {
        match d.get("color") {
            Some(Value::Object(c)) => match (c.get("x"), c.get("y")) {
                (Some(x), Some(y)) => x.as_f64().zip(y.as_f64()),
                _ => None,
            },
            _ => None,
        }
    } else {
        None
    };
    Snapshot { state, brightness, color_temp, xy }
}

/// The single restore command for a snapshot — Python `restore()` payload.
pub fn restore_payload(s: &Snapshot) -> Value {
    let mut pl = Map::new();
    pl.insert("state".into(), s.state.clone());
    pl.insert("transition".into(), json!(1));
    if s.state == json!("OFF") {
        // color/brightness irrelevant while off
        return Value::Object(pl);
    }
    if let Some(b) = s.brightness {
        pl.insert("brightness".into(), json!(b));
    }
    if let Some((x, y)) = s.xy {
        pl.insert("color".into(), json!({"x": x, "y": y}));
    } else if let Some(ct) = s.color_temp {
        pl.insert("color_temp".into(), json!(ct));
    }
    Value::Object(pl)
}

/// A start whose snapshot reports may still be in flight; the caller sleeps
/// ~350 ms when `needs_wait` and then hands this back to `commit_start`.
#[derive(Debug, Clone)]
pub struct PendingStart {
    pub fx: Fx,
    pub bulbs: Vec<String>,
    pub speed: f64,
    pub needs_wait: bool,
}

pub struct Engine {
    dev: HashMap<String, Map<String, Value>>, // last seen device state
    snap: HashMap<String, Snapshot>,          // pre-effect snapshot per bulb
    fx: HashMap<String, FxCtx>,               // active effects
    rng: Rng,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Engine {
        Engine {
            dev: HashMap::new(),
            snap: HashMap::new(),
            fx: HashMap::new(),
            rng: Rng::new(0x5EED_C0DE_1234_5678),
        }
    }

    /// Merge a `zigbee2mqtt/bulb_N` report into the device cache; malformed
    /// payloads are ignored like Python's `except ValueError: pass`.
    pub fn device_report(&mut self, bulb: &str, payload: &str) {
        if !BULBS.contains(&bulb) {
            return;
        }
        let Ok(Value::Object(v)) = serde_json::from_str(payload) else {
            return;
        };
        let entry = self.dev.entry(bulb.to_string()).or_default();
        for (k, val) in v {
            entry.insert(k, val);
        }
    }

    pub fn fx_name(&self, bulb: &str) -> Option<&str> {
        self.fx.get(bulb).map(|c| c.fx.name())
    }

    /// Introspection hook (used by tests and future scene playback wiring).
    #[allow(dead_code)]
    pub fn snapshot_of(&self, bulb: &str) -> Option<&Snapshot> {
        self.snap.get(bulb)
    }

    /// Retained `lightsfx/status` payload: bulb -> active fx name or null.
    pub fn status_payload(&self) -> String {
        let mut m = Map::new();
        for b in BULBS {
            m.insert(b.to_string(), match self.fx_name(b) {
                Some(n) => Value::String(n.to_string()),
                None => Value::Null,
            });
        }
        Value::Object(m).to_string()
    }

    pub async fn publish_status<P: Publisher>(&self, pub_: &mut P) {
        pub_.publish(TOPIC_STATUS, &self.status_payload(), true).await;
    }

    /// Handle one `lightsfx/command` payload. Returns a [`PendingStart`] when
    /// an effect should start (the caller must then let the snapshot reports
    /// land and call `commit_start`); everything else is applied here.
    pub async fn on_command<P: Publisher>(
        &mut self,
        payload: &str,
        pub_: &mut P,
    ) -> Option<PendingStart> {
        match commands::parse(payload) {
            Decision::Ignore(reason) => {
                eprintln!("{reason}");
                None
            }
            Decision::Command(Command::Stop { bulbs, kind }) => {
                self.stop_fx(&bulbs, &kind, pub_).await;
                None
            }
            Decision::Command(Command::Start { fx, bulbs, speed }) => {
                // Snapshot pre-effect state from a FRESH read: the dev cache
                // can lag behind transition publishes, which would bake effect
                // values into it.
                let mut needs_wait = false;
                for b in &bulbs {
                    if !self.snap.contains_key(b.as_str()) {
                        pub_
                            .publish(&format!("zigbee2mqtt/{b}/get"), r#"{"state":"ALL"}"#, false)
                            .await;
                        needs_wait = true;
                    }
                }
                Some(PendingStart { fx, bulbs, speed, needs_wait })
            }
        }
    }

    /// Take snapshots (now that reports landed) and activate the effect.
    pub async fn commit_start<P: Publisher>(&mut self, p: PendingStart, now: f64, pub_: &mut P) {
        for b in &p.bulbs {
            let snap = self
                .snap
                .entry(b.clone())
                .or_insert_with(|| snapshot_from(self.dev.get(b.as_str())))
                .clone();
            // Python: base = snap.get('brightness') or 128  (so 0 -> 128)
            let base = snap.brightness.filter(|v| *v != 0).unwrap_or(128);
            self.fx.insert(b.clone(), FxCtx::new(p.fx, p.speed, now, base));
        }
        let joined = p.bulbs.join(",");
        eprintln!("start {} on {joined} speed={:.2}", p.fx.name(), p.speed);
        self.publish_status(pub_).await;
    }

    /// Stop effects on the given bulbs; `Named` only stops bulbs running that
    /// fx (and publishes status only if something actually stopped).
    pub async fn stop_fx<P: Publisher>(
        &mut self,
        bulbs: &[String],
        kind: &StopKind,
        pub_: &mut P,
    ) {
        let mut stopped = false;
        for b in bulbs {
            let active = match self.fx.get(b.as_str()) {
                Some(c) => c.fx.name(),
                None => continue,
            };
            if let StopKind::Named(name) = kind {
                if name != active {
                    continue;
                }
            }
            self.fx.remove(b.as_str());
            if let Some(s) = self.snap.remove(b.as_str()) {
                let pl = restore_payload(&s);
                pub_
                    .publish(&format!("zigbee2mqtt/{b}/set"), &pl.to_string(), false)
                    .await;
                eprintln!("stop {b} -> restored {pl}");
            }
            stopped = true;
        }
        if stopped {
            self.publish_status(pub_).await;
        }
    }

    /// 1 Hz per-bulb effect publishing, called from the 5 Hz main tick.
    pub async fn tick_all<P: Publisher>(&mut self, now: f64, pub_: &mut P) {
        for b in BULBS {
            let due = match self.fx.get(b) {
                Some(c) => now >= c.next,
                None => false,
            };
            if !due {
                continue;
            }
            let payload = {
                let c = self.fx.get_mut(b).expect("checked above");
                effects::tick_payload(b, c, now, &mut self.rng)
            };
            pub_
                .publish(&format!("zigbee2mqtt/{b}/set"), &payload.to_string(), false)
                .await;
            let c = self.fx.get_mut(b).expect("checked above");
            c.next += 1.0;
            if c.next < now {
                // fell behind (suspend?): skip, don't burst
                c.next = now + 1.0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    /// Records everything the engine tries to publish.
    #[derive(Default)]
    struct MockPub {
        calls: Vec<(String, String, bool)>,
    }

    impl MockPub {
        fn json(&self, topic_sub: &str) -> Vec<(String, Value, bool)> {
            self.calls
                .iter()
                .filter(|(t, _, _)| t.contains(topic_sub))
                .map(|(t, p, r)| {
                    (t.clone(), serde_json::from_str(p).expect("payload is json"), *r)
                })
                .collect()
        }
    }

    impl Publisher for MockPub {
        async fn publish(&mut self, topic: &str, payload: &str, retain: bool) {
            self.calls.push((topic.to_string(), payload.to_string(), retain));
        }
    }

    fn report(e: &mut Engine, bulb: &str, json: &str) {
        e.device_report(bulb, json);
    }

    async fn start(e: &mut Engine, cmd: &str, now: f64, p: &mut MockPub) {
        if let Some(pending) = e.on_command(cmd, p).await {
            e.commit_start(pending, now, p).await;
        }
    }

    fn map(pairs: &[(&str, Value)]) -> Map<String, Value> {
        let mut m = Map::new();
        for (k, v) in pairs {
            m.insert(k.to_string(), v.clone());
        }
        m
    }

    #[test]
    fn snapshot_from_device_cache() {
        // white-temp bulb: color_temp captured, xy never alongside it
        let d = map(&[
            ("state", json!("ON")),
            ("brightness", json!(120)),
            ("color_mode", json!("color_temp")),
            ("color_temp", json!(370)),
            ("color", json!({"x": 0.4, "y": 0.4})),
        ]);
        let s = snapshot_from(Some(&d));
        assert_eq!(s.state, json!("ON"));
        assert_eq!(s.brightness, Some(120));
        assert_eq!(s.color_temp, Some(370));
        assert_eq!(s.xy, None);

        // xy color mode: xy captured, no color_temp
        let d = map(&[
            ("state", json!("OFF")),
            ("color_mode", json!("xy")),
            ("color", json!({"x": 0.3, "y": 0.2})),
        ]);
        let s = snapshot_from(Some(&d));
        assert_eq!(s.state, json!("OFF"));
        assert_eq!(s.brightness, None);
        assert_eq!(s.color_temp, None);
        assert_eq!(s.xy, Some((0.3, 0.2)));

        // empty cache -> plain ON default
        let s = snapshot_from(None);
        assert_eq!(s.state, json!("ON"));
        assert_eq!(s.brightness, None);
    }

    #[test]
    fn restore_payload_variants() {
        // OFF: just state + transition
        let s = Snapshot {
            state: json!("OFF"),
            brightness: Some(100),
            color_temp: Some(350),
            xy: None,
        };
        assert_eq!(restore_payload(&s), json!({"state": "OFF", "transition": 1}));

        // white temp
        let s = Snapshot {
            state: json!("ON"),
            brightness: Some(180),
            color_temp: Some(370),
            xy: None,
        };
        assert_eq!(
            restore_payload(&s),
            json!({"state": "ON", "transition": 1, "brightness": 180, "color_temp": 370})
        );

        // xy preferred over color_temp
        let s = Snapshot {
            state: json!("ON"),
            brightness: Some(50),
            color_temp: Some(350),
            xy: Some((0.31, 0.32)),
        };
        assert_eq!(
            restore_payload(&s),
            json!({"state": "ON", "transition": 1, "brightness": 50, "color": {"x": 0.31, "y": 0.32}})
        );
    }

    #[tokio::test]
    async fn start_reads_fresh_state_then_snapshots() {
        let mut e = Engine::new();
        let mut p = MockPub::default();
        // no cached state: must publish a get and ask the caller to wait
        let pending = e
            .on_command(r#"{"fx":"breathe","target":"bulb_1"}"#, &mut p)
            .await
            .expect("start pending");
        assert!(pending.needs_wait);
        let gets = p.json("/get");
        assert_eq!(gets.len(), 1);
        assert_eq!(gets[0].0, "zigbee2mqtt/bulb_1/get");
        assert_eq!(gets[0].1, json!({"state": "ALL"}));
        assert!(!gets[0].2, "get must not be retained");

        // the report lands, then commit snapshots it
        report(&mut e, "bulb_1", r#"{"state":"ON","brightness":90,"color_temp":300}"#);
        e.commit_start(pending, 0.0, &mut p).await;
        let s = e.snapshot_of("bulb_1").expect("snapshot taken");
        assert_eq!(s.brightness, Some(90));
        assert_eq!(s.color_temp, Some(300));
        // status published retained with bulb_1 running breathe
        let st = p.json(TOPIC_STATUS);
        let v = &st.last().unwrap().1;
        assert_eq!(v["bulb_1"], "breathe");
        assert_eq!(v["bulb_2"], Value::Null);
        assert!(st.last().unwrap().2, "status is retained");
    }

    #[tokio::test]
    async fn effect_replacement_keeps_original_snapshot() {
        let mut e = Engine::new();
        let mut p = MockPub::default();
        report(&mut e, "bulb_2", r#"{"state":"ON","brightness":100,"color_temp":250}"#);
        start(&mut e, r#"{"fx":"breathe","target":"bulb_2"}"#, 0.0, &mut p).await;
        assert_eq!(p.json("/get").len(), 1);
        // replace with candle on the same bulb: NO new get, same snapshot
        start(&mut e, r#"{"fx":"candle","target":"bulb_2"}"#, 1.0, &mut p).await;
        assert_eq!(p.json("/get").len(), 1, "bulb already under an effect: no fresh read");
        assert_eq!(e.snapshot_of("bulb_2").unwrap().brightness, Some(100));
        // stopping now restores the ORIGINAL pre-effect state
        start(&mut e, r#"{"on":false,"target":"bulb_2"}"#, 2.0, &mut p).await;
        let sets = p.json("bulb_2/set");
        let restore = &sets.last().unwrap().1;
        assert_eq!(restore, &json!({"state": "ON", "transition": 1, "brightness": 100, "color_temp": 250}));
    }

    #[tokio::test]
    async fn stop_named_fx_only_stops_matching_bulbs() {
        let mut e = Engine::new();
        let mut p = MockPub::default();
        start(&mut e, r#"{"fx":"breathe","target":"all"}"#, 0.0, &mut p).await;
        start(&mut e, r#"{"fx":"candle","target":"bulb_2"}"#, 0.0, &mut p).await;
        p.calls.clear();
        // stop breathe on all: only bulbs 1 and 3 (2 runs candle)
        start(&mut e, r#"{"fx":"breathe","on":false,"target":"all"}"#, 1.0, &mut p).await;
        assert_eq!(e.fx_name("bulb_1"), None);
        assert_eq!(e.fx_name("bulb_2"), Some("candle"));
        assert_eq!(e.fx_name("bulb_3"), None);
        let st = p.json(TOPIC_STATUS);
        assert_eq!(st.last().unwrap().1["bulb_2"], "candle");
        p.calls.clear();
        // stopping a non-running fx changes nothing and publishes nothing
        start(&mut e, r#"{"fx":"rainbow","on":false,"target":"bulb_2"}"#, 2.0, &mut p).await;
        assert!(p.calls.is_empty());
        assert_eq!(e.fx_name("bulb_2"), Some("candle"));
    }

    #[tokio::test]
    async fn wave_stops_and_starts_on_all_bulbs() {
        let mut e = Engine::new();
        let mut p = MockPub::default();
        start(&mut e, r#"{"fx":"breathe","target":"bulb_1"}"#, 0.0, &mut p).await;
        start(&mut e, r#"{"fx":"candle","target":"bulb_2"}"#, 0.0, &mut p).await;
        // wave start forces all three bulbs
        start(&mut e, r#"{"fx":"wave","target":"bulb_3"}"#, 0.0, &mut p).await;
        assert_eq!(e.fx_name("bulb_1"), Some("wave"));
        assert_eq!(e.fx_name("bulb_3"), Some("wave"));
        // wave off (even targeted) stops everything
        start(&mut e, r#"{"fx":"wave","on":false,"target":"bulb_2"}"#, 1.0, &mut p).await;
        assert_eq!(e.fx_name("bulb_1"), None);
        assert_eq!(e.fx_name("bulb_2"), None);
        assert_eq!(e.fx_name("bulb_3"), None);
        let st = p.json(TOPIC_STATUS);
        assert_eq!(st.last().unwrap().1, json!({"bulb_1": null, "bulb_2": null, "bulb_3": null}));
    }

    #[tokio::test]
    async fn publishes_at_most_one_per_second_per_bulb() {
        let mut e = Engine::new();
        let mut p = MockPub::default();
        start(&mut e, r#"{"fx":"breathe","target":"bulb_1"}"#, 0.0, &mut p).await;
        p.calls.clear();
        // 5 Hz ticks at t=0..=0.8 -> only the t=0 publish happened
        for i in 0..5 {
            e.tick_all(i as f64 * 0.2, &mut p).await;
        }
        assert_eq!(p.json("bulb_1/set").len(), 1);
        let first = &p.json("bulb_1/set")[0].1;
        assert_eq!(first["state"], "ON"); // first publish turns the bulb on
        assert!(first.get("brightness").is_some());
        // t = 1.0 -> second publish, no state
        e.tick_all(1.0, &mut p).await;
        let sets = p.json("bulb_1/set");
        assert_eq!(sets.len(), 2);
        assert!(sets[1].1.get("state").is_none());
    }

    #[tokio::test]
    async fn late_tick_skips_forward_without_bursting() {
        let mut e = Engine::new();
        let mut p = MockPub::default();
        start(&mut e, r#"{"fx":"breathe","target":"bulb_1"}"#, 0.0, &mut p).await;
        p.calls.clear();
        // suspend: next=0 was scheduled long ago, now is 30s later
        e.tick_all(30.0, &mut p).await;
        assert_eq!(p.json("bulb_1/set").len(), 1, "one publish after resume, not a burst");
        // next must be now+1, not next+1 (which would still be in the past)
        p.calls.clear();
        e.tick_all(30.1, &mut p).await;
        assert!(p.json("bulb_1/set").is_empty());
        e.tick_all(31.0, &mut p).await;
        assert_eq!(p.json("bulb_1/set").len(), 1);
    }

    #[tokio::test]
    async fn device_reports_merge_and_bad_json_is_dropped() {
        let mut e = Engine::new();
        let mut p = MockPub::default();
        e.device_report("bulb_1", r#"{"state":"ON","brightness":60}"#);
        e.device_report("bulb_1", "not json");
        e.device_report("bulb_1", r#"{"color_temp":400}"#);
        start(&mut e, r#"{"fx":"breathe","target":"bulb_1"}"#, 0.0, &mut p).await;
        let s = e.snapshot_of("bulb_1").unwrap();
        assert_eq!(s.brightness, Some(60));
        assert_eq!(s.color_temp, Some(400));
        assert_eq!(s.state, json!("ON"));
    }

    #[test]
    fn status_payload_shape() {
        let e = Engine::new();
        assert_eq!(e.status_payload(), NULL_STATUS);
    }
}
