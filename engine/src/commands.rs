//! Parsing/validation of `lightsfx/command` payloads — a faithful port of
//! `lights-fx.py::on_cmd` with MQTT I/O stripped out.

use serde_json::Value;

/// The three bulbs the engine knows about, in canonical order.
pub const BULBS: [&str; 3] = ["bulb_1", "bulb_2", "bulb_3"];

/// Continuous effects, matching Python's `FXES`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fx {
    Breathe,
    Candle,
    Rainbow,
    Wave,
}

impl Fx {
    pub fn parse(name: &str) -> Option<Fx> {
        match name {
            "breathe" => Some(Fx::Breathe),
            "candle" => Some(Fx::Candle),
            "rainbow" => Some(Fx::Rainbow),
            "wave" => Some(Fx::Wave),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Fx::Breathe => "breathe",
            Fx::Candle => "candle",
            Fx::Rainbow => "rainbow",
            Fx::Wave => "wave",
        }
    }
}

/// Which bulbs a stop applies to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopKind {
    /// Stop whatever is running on these bulbs (no fx name in the command).
    Any,
    /// Stop only bulbs whose active fx equals this name. Python compares the
    /// raw `fx` value against active names, so a non-string value can never
    /// match — encode it with its JSON rendering, which no fx name equals.
    Named(String),
}

/// A validated command ready for the engine state machine.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Start { fx: Fx, bulbs: Vec<String>, speed: f64 },
    Stop { bulbs: Vec<String>, kind: StopKind },
}

/// Result of parsing: either a command or a reason to ignore (logged, like the
/// Python daemon).
#[derive(Debug, Clone, PartialEq)]
pub enum Decision {
    Command(Command),
    Ignore(String),
}

/// Python truthiness (`bool(x)`) for a JSON value.
fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|f| f != 0.0).unwrap_or(true),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// Python `float(cmd.get('speed', 1.0))` followed by `min(3.0, max(0.2, x))`.
/// The comparison order reproduces Python's NaN handling (NaN -> 0.2);
/// anything that raises TypeError/ValueError falls back to 1.0.
fn parse_speed(v: Option<&Value>) -> f64 {
    let raw: f64 = match v.unwrap_or(&Value::Null) {
        Value::Number(n) => n.as_f64().unwrap_or(1.0),
        Value::Bool(b) => {
            if *b {
                1.0
            } else {
                0.0 // float(False) == 0.0, clamps up to 0.2
            }
        }
        Value::String(s) => match s.trim().parse::<f64>() {
            Ok(f) => f,
            Err(_) => return 1.0,
        },
        _ => return 1.0, // TypeError in Python
    };
    if raw > 0.2 {
        raw.min(3.0)
    } else {
        0.2
    }
}

/// Resolve `target` (default "all") to bulbs; wave forces all three later.
fn resolve_target(target: Option<&Value>) -> Result<Vec<String>, String> {
    match target.unwrap_or(&Value::String("all".into())) {
        Value::String(t) if t == "all" || t == "group" => {
            Ok(BULBS.iter().map(|b| b.to_string()).collect())
        }
        Value::String(t) if BULBS.contains(&t.as_str()) => Ok(vec![t.clone()]),
        Value::String(t) => Err(format!("'{t}'")), // Python logs %r of the target
        other => Err(format!("{other}")),
    }
}

fn all_bulbs() -> Vec<String> {
    BULBS.iter().map(|b| b.to_string()).collect()
}

/// Parse one `lightsfx/command` payload. Mirrors `on_cmd` exactly.
pub fn parse(payload: &str) -> Decision {
    let cmd: Value = match serde_json::from_str(payload) {
        Ok(v @ Value::Object(_)) => v,
        _ => {
            let mut preview: String = payload.chars().take(200).collect();
            preview = format!("{preview:?}");
            return Decision::Ignore(format!("ignoring malformed command: {preview}"));
        }
    };
    let fx_val = cmd.get("fx");
    let on = cmd.get("on").map(truthy).unwrap_or(true);
    let speed = parse_speed(cmd.get("speed"));
    let fx_str = fx_val.and_then(|v| v.as_str());

    let mut tgts = match resolve_target(cmd.get("target")) {
        Ok(t) => t,
        Err(r) => return Decision::Ignore(format!("ignoring bad target: {r}")),
    };
    if fx_str == Some("wave") {
        // wave is inherently a 3-bulb effect
        tgts = all_bulbs();
    }

    if !on {
        if fx_str == Some("wave") {
            return Decision::Command(Command::Stop { bulbs: all_bulbs(), kind: StopKind::Any });
        }
        let bulbs = tgts.clone();
        let kind = match fx_val {
            Some(v) if truthy(v) => StopKind::Named(match fx_str {
                Some(s) => s.to_string(),
                None => format!("{v}"), // can never match an active fx name
            }),
            _ => StopKind::Any,
        };
        return Decision::Command(Command::Stop { bulbs, kind });
    }

    match fx_str.and_then(Fx::parse) {
        Some(fx) => Decision::Command(Command::Start { fx, bulbs: tgts, speed }),
        None => {
            // Python logs %r of the name: strings in single quotes, others as-is
            let shown = match fx_val {
                Some(Value::String(s)) => format!("'{s}'"),
                Some(v) => format!("{v}"),
                None => "None".into(),
            };
            Decision::Ignore(format!("ignoring unknown fx: {shown}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(p: &str) -> Decision {
        parse(p)
    }

    #[test]
    fn start_defaults() {
        assert_eq!(
            cmd(r#"{"fx":"breathe"}"#),
            Decision::Command(Command::Start {
                fx: Fx::Breathe,
                bulbs: vec!["bulb_1".into(), "bulb_2".into(), "bulb_3".into()],
                speed: 1.0,
            })
        );
    }

    #[test]
    fn speed_clamp_and_coercion() {
        let speed_of = |p: &str| match cmd(p) {
            Decision::Command(Command::Start { speed, .. }) => speed,
            other => panic!("not a start: {other:?}"),
        };
        assert_eq!(speed_of(r#"{"fx":"breathe","speed":0.05}"#), 0.2);
        assert_eq!(speed_of(r#"{"fx":"breathe","speed":99}"#), 3.0);
        assert_eq!(speed_of(r#"{"fx":"breathe","speed":1.5}"#), 1.5);
        assert_eq!(speed_of(r#"{"fx":"breathe","speed":"2.5"}"#), 2.5);
        assert_eq!(speed_of(r#"{"fx":"breathe","speed":"nope"}"#), 1.0);
        assert_eq!(speed_of(r#"{"fx":"breathe","speed":null}"#), 1.0);
        assert_eq!(speed_of(r#"{"fx":"breathe","speed":true}"#), 1.0);
        // float(False) == 0.0 -> clamps up to 0.2
        assert_eq!(speed_of(r#"{"fx":"breathe","speed":false}"#), 0.2);
        // NaN comparisons are false -> Python's max(0.2, nan) yields 0.2
        assert_eq!(speed_of(r#"{"fx":"breathe","speed":"nan"}"#), 0.2);
    }

    #[test]
    fn targets() {
        let bulbs_of = |p: &str| match cmd(p) {
            Decision::Command(Command::Start { bulbs, .. }) => bulbs,
            other => panic!("not a start: {other:?}"),
        };
        assert_eq!(bulbs_of(r#"{"fx":"candle","target":"group"}"#).len(), 3);
        assert_eq!(bulbs_of(r#"{"fx":"candle","target":"bulb_2"}"#), vec!["bulb_2".to_string()]);
        assert_eq!(
            cmd(r#"{"fx":"candle","target":"bulb_9"}"#),
            Decision::Ignore("ignoring bad target: 'bulb_9'".into())
        );
    }

    #[test]
    fn wave_forces_all_bulbs() {
        match cmd(r#"{"fx":"wave","target":"bulb_2"}"#) {
            Decision::Command(Command::Start { fx, bulbs, .. }) => {
                assert_eq!(fx, Fx::Wave);
                assert_eq!(bulbs.len(), 3);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn malformed_ignored() {
        match cmd("not json") {
            Decision::Ignore(r) => assert!(r.starts_with("ignoring malformed command:"), "{r}"),
            other => panic!("{other:?}"),
        }
        // valid JSON but not an object -> "not an object" path in Python
        match cmd("[1,2]") {
            Decision::Ignore(r) => assert!(r.starts_with("ignoring malformed command:"), "{r}"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn unknown_fx_ignored() {
        match cmd(r#"{"fx":"disco"}"#) {
            Decision::Ignore(r) => assert_eq!(r, "ignoring unknown fx: 'disco'"),
            other => panic!("{other:?}"),
        }
        // missing fx is unknown too
        match cmd("{}") {
            Decision::Ignore(r) => assert_eq!(r, "ignoring unknown fx: None"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn stop_without_name_targets_only() {
        assert_eq!(
            cmd(r#"{"on":false,"target":"bulb_1"}"#),
            Decision::Command(Command::Stop { bulbs: vec!["bulb_1".into()], kind: StopKind::Any })
        );
        // on: 0 is falsy like Python's bool(0)
        assert_eq!(
            cmd(r#"{"fx":"breathe","on":0,"target":"bulb_3"}"#),
            Decision::Command(Command::Stop {
                bulbs: vec!["bulb_3".into()],
                kind: StopKind::Named("breathe".into()),
            })
        );
    }

    #[test]
    fn stop_named_fx_vs_wave() {
        assert_eq!(
            cmd(r#"{"fx":"candle","on":false,"target":"bulb_1"}"#),
            Decision::Command(Command::Stop {
                bulbs: vec!["bulb_1".into()],
                kind: StopKind::Named("candle".into()),
            })
        );
        // wave off always stops everything on all bulbs regardless of what runs
        assert_eq!(
            cmd(r#"{"fx":"wave","on":false,"target":"bulb_1"}"#),
            Decision::Command(Command::Stop {
                bulbs: vec!["bulb_1".into(), "bulb_2".into(), "bulb_3".into()],
                kind: StopKind::Any,
            })
        );
    }
}
