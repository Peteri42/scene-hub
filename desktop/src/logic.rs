//! Plain-Rust view logic for the Scene Hub desktop GUI.
//!
//! This module has ZERO slint imports: parsing backend/MQTT payloads,
//! color conversions, request building, and HTTP calls all live here so
//! they can be unit-tested without a windowing system.

use serde::Deserialize;

/// Shown when the backend cannot be reached at all (transport error).
pub const BACKEND_UNREACHABLE: &str = "backend unreachable — is php artisan serve running?";

/// bulb topics we listen on, in display order (bulb_1, bulb_2, bulb_3).
pub const BULB_TOPICS: [&str; 3] = [
    "zigbee2mqtt/bulb_1",
    "zigbee2mqtt/bulb_2",
    "zigbee2mqtt/bulb_3",
];

/// API base URL, overridable with SCENEHUB_API (no trailing slash).
pub fn api_base() -> String {
    std::env::var("SCENEHUB_API")
        .unwrap_or_else(|_| "http://127.0.0.1:8080".to_string())
        .trim_end_matches('/')
        .to_string()
}

/// Broker host/port from SCENE_BROKER_HOST / SCENE_BROKER_PORT.
pub fn broker_host() -> String {
    std::env::var("SCENE_BROKER_HOST").unwrap_or_else(|_| "127.0.0.1".to_string())
}

pub fn broker_port() -> u16 {
    std::env::var("SCENE_BROKER_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(1883)
}

// ---------------------------------------------------------------- HTTP ----

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(std::time::Duration::from_secs(2))
        .timeout_read(std::time::Duration::from_secs(3))
        .build()
}

/// Map a non-2xx HTTP status (with body) to a banner message.
pub fn msg_for_status(status: u16, body: &str) -> String {
    let short: String = body.chars().take(140).collect();
    match status {
        502 => format!("mqtt broker unreachable (502) — is mosquitto running? [{short}]"),
        404 => "scene not found (404)".to_string(),
        _ => format!("backend error ({status}): {short}"),
    }
}

/// GET /api/scenes -> parsed rows. Err(human-readable banner text).
pub fn fetch_scenes() -> Result<Vec<SceneDto>, String> {
    let url = format!("{}/api/scenes", api_base());
    let resp = agent()
        .get(&url)
        .set("Accept", "application/json")
        .call()
        .map_err(|_| BACKEND_UNREACHABLE.to_string())?;
    let status = resp.status();
    let body = resp
        .into_string()
        .map_err(|_| "backend returned invalid utf-8".to_string())?;
    if status != 200 {
        return Err(msg_for_status(status, &body));
    }
    parse_scenes(&body)
}

/// POST /api/scenes/{slug}/play with {"preview":bool}.
pub fn play_scene(slug: &str, preview: bool) -> Result<(), String> {
    let url = format!("{}/api/scenes/{}/play", api_base(), slug);
    let body = build_play_body(preview);
    let resp = agent()
        .post(&url)
        .set("Content-Type", "application/json")
        .set("Accept", "application/json")
        .send_string(&body)
        .map_err(|_| BACKEND_UNREACHABLE.to_string())?;
    let status = resp.status();
    if status != 200 {
        let text = resp.into_string().unwrap_or_default();
        return Err(msg_for_status(status, &text));
    }
    Ok(())
}

/// POST /api/stop.
pub fn stop_all() -> Result<(), String> {
    let url = format!("{}/api/stop", api_base());
    let resp = agent()
        .post(&url)
        .set("Content-Type", "application/json")
        .set("Accept", "application/json")
        .send_string(r#"{"target":"all"}"#)
        .map_err(|_| BACKEND_UNREACHABLE.to_string())?;
    let status = resp.status();
    if status != 200 {
        let text = resp.into_string().unwrap_or_default();
        return Err(msg_for_status(status, &text));
    }
    Ok(())
}

/// Body for the play endpoint.
pub fn build_play_body(preview: bool) -> String {
    format!(r#"{{"preview":{preview}}}"#)
}

// --------------------------------------------------------- scene JSON ----

#[derive(Debug, Deserialize)]
struct RawScene {
    name: String,
    slug: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    steps: Vec<serde_json::Value>,
}

/// A parsed scene row, ready to be rendered (slint-free).
#[derive(Debug, Clone, PartialEq)]
pub struct SceneDto {
    pub name: String,
    pub description: String,
    pub steps_label: String,
    pub slug: String,
}

/// Parse the `GET /api/scenes` JSON array into rows.
pub fn parse_scenes(json: &str) -> Result<Vec<SceneDto>, String> {
    let raw: Vec<RawScene> =
        serde_json::from_str(json).map_err(|e| format!("bad scenes JSON from backend: {e}"))?;
    Ok(raw
        .into_iter()
        .map(|s| {
            let n = s.steps.len();
            SceneDto {
                name: s.name,
                description: s.description.unwrap_or_default(),
                steps_label: format!("{n} step{}", if n == 1 { "" } else { "s" }),
                slug: s.slug,
            }
        })
        .collect())
}

// ----------------------------------------------------------- bulbs -------

/// Parsed bulb display state for the live row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BulbView {
    pub known: bool,
    pub on: bool,
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

/// Map a zigbee2mqtt topic to its bulb index (0..=2), if one of ours.
pub fn bulb_topic_index(topic: &str) -> Option<usize> {
    let topic = topic.trim_start_matches('/');
    BULB_TOPICS.iter().position(|t| *t == topic)
}

/// Parse a retained zigbee2mqtt report (JSON) into a display state.
/// Returns None for payloads we cannot interpret (keep previous/unknown).
pub fn parse_bulb_payload(json: &str) -> Option<BulbView> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let obj = v.as_object()?;
    let state = obj.get("state").and_then(|s| s.as_str())?;
    let on = match state.to_ascii_uppercase().as_str() {
        "ON" => true,
        "OFF" => false,
        _ => return None,
    };
    if !on {
        return Some(BulbView {
            known: true,
            on: false,
            r: 0,
            g: 0,
            b: 0,
        });
    }
    let brightness = obj
        .get("brightness")
        .and_then(|b| b.as_u64())
        .map(|b| b.min(255) as u8)
        .unwrap_or(255);
    let (r, g, b) = match obj.get("color") {
        Some(c) => {
            let r = c.get("r")?.as_u64()?.min(255) as u8;
            let g = c.get("g")?.as_u64()?.min(255) as u8;
            let b = c.get("b")?.as_u64()?.min(255) as u8;
            (r, g, b)
        }
        None => match obj.get("color_temp").and_then(|t| t.as_u64()) {
            Some(mireds) => mired_to_rgb(mireds as u32),
            None => (255, 255, 255),
        },
    };
    // Dim by brightness so bright colors read brighter than dim ones.
    let dim = |c: u8| ((c as u16 * brightness as u16) / 255) as u8;
    Some(BulbView {
        known: true,
        on,
        r: dim(r),
        g: dim(g),
        b: dim(b),
    })
}

/// Approximate a color temperature in mireds (153 cool .. 500 warm) as RGB.
///
/// Simple two-anchor linear blend: cool white at 153, warm amber at 500.
/// Out-of-range values are clamped.
pub fn mired_to_rgb(mireds: u32) -> (u8, u8, u8) {
    let lo: f32 = 153.0;
    let hi: f32 = 500.0;
    let m = (mireds as f32).clamp(lo, hi);
    // t = 1.0 at 153 (cool), 0.0 at 500 (warm)
    let t = (hi - m) / (hi - lo);
    let warm = (255.0f32, 167.0f32, 89.0f32);
    let cool = (168.0f32, 210.0f32, 255.0f32);
    let lerp = |a: f32, b: f32| (a + (b - a) * t) as u8;
    (lerp(warm.0, cool.0), lerp(warm.1, cool.1), lerp(warm.2, cool.2))
}

// --------------------------------------------------------------- tests ----

#[cfg(test)]
mod tests {
    use super::*;

    // -- mired -> rgb sanity --

    #[test]
    fn mired_153_is_cool_blue_dominant() {
        let (r, _g, b) = mired_to_rgb(153);
        assert!(b > r, "153 mireds should be cool: r={r} b={b}");
    }

    #[test]
    fn mired_500_is_warm_red_dominant() {
        let (r, _g, b) = mired_to_rgb(500);
        assert!(r > b, "500 mireds should be warm: r={r} b={b}");
        assert!(b < 120, "warm end should have little blue: b={b}");
    }

    #[test]
    fn mired_blue_channel_decreases_with_mireds() {
        let (_, _, b153) = mired_to_rgb(153);
        let (_, _, b300) = mired_to_rgb(300);
        let (_, _, b500) = mired_to_rgb(500);
        assert!(b153 > b300 && b300 > b500);
    }

    #[test]
    fn mired_clamps_out_of_range() {
        assert_eq!(mired_to_rgb(0), mired_to_rgb(153));
        assert_eq!(mired_to_rgb(10000), mired_to_rgb(500));
    }

    // -- bulb payload parsing --

    #[test]
    fn bulb_payload_color_rgb_dimmed_by_brightness() {
        let v = parse_bulb_payload(r#"{"state":"ON","brightness":128,"color":{"r":200,"g":100,"b":50}}"#).unwrap();
        assert!(v.known && v.on);
        assert_eq!((v.r, v.g, v.b), (100, 50, 25)); // halved by 128/255
    }

    #[test]
    fn bulb_payload_color_temp_uses_warm_end() {
        let v = parse_bulb_payload(r#"{"state":"ON","brightness":255,"color_temp":450}"#).unwrap();
        assert!(v.known && v.on);
        assert!(v.r > v.b, "450 mireds should be warm: {:?}", (v.r, v.g, v.b));
    }

    #[test]
    fn bulb_payload_on_without_color_is_white_full() {
        let v = parse_bulb_payload(r#"{"state":"ON"}"#).unwrap();
        assert_eq!((v.r, v.g, v.b), (255, 255, 255));
    }

    #[test]
    fn bulb_payload_off_is_known_but_off() {
        let v = parse_bulb_payload(r#"{"state":"OFF"}"#).unwrap();
        assert!(v.known && !v.on);
    }

    #[test]
    fn bulb_payload_garbage_returns_none() {
        assert!(parse_bulb_payload("not json").is_none());
        assert!(parse_bulb_payload("[1,2,3]").is_none());
        assert!(parse_bulb_payload(r#"{"brightness":100}"#).is_none()); // no state
        assert!(parse_bulb_payload(r#"{"state":"FLASH"}"#).is_none());
    }

    #[test]
    fn bulb_topic_index_matches_our_three_topics() {
        assert_eq!(bulb_topic_index("zigbee2mqtt/bulb_1"), Some(0));
        assert_eq!(bulb_topic_index("zigbee2mqtt/bulb_3"), Some(2));
        assert_eq!(bulb_topic_index("/zigbee2mqtt/bulb_2"), Some(1));
        assert_eq!(bulb_topic_index("zigbee2mqtt/bulb_9"), None);
        assert_eq!(bulb_topic_index("scenehub/play"), None);
    }

    // -- scene list parsing --

    #[test]
    fn scenes_full_payload() {
        let json = r#"[
            {"id":1,"name":"relax","slug":"relax","description":"Warm dim.",
             "steps":[{"target":"all","state":"ON"}],"updated_at":"x"},
            {"id":2,"name":"movie","slug":"movie","description":null,
             "steps":[{"target":"bulb_1","state":"OFF"},{"target":"bulb_2","state":"ON"}]}
        ]"#;
        let rows = parse_scenes(json).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].slug, "relax");
        assert_eq!(rows[0].steps_label, "1 step");
        assert_eq!(rows[1].steps_label, "2 steps");
        assert_eq!(rows[1].description, "");
    }

    #[test]
    fn scenes_empty_array_is_ok() {
        assert_eq!(parse_scenes("[]").unwrap().len(), 0);
    }

    #[test]
    fn scenes_invalid_json_is_err() {
        assert!(parse_scenes("<html>500</html>").is_err());
        assert!(parse_scenes(r#"{"not":"an array"}"#).is_err());
    }

    // -- request bodies / status messages --

    #[test]
    fn play_body_exact_json() {
        assert_eq!(build_play_body(true), r#"{"preview":true}"#);
        assert_eq!(build_play_body(false), r#"{"preview":false}"#);
    }

    #[test]
    fn status_502_mentions_broker() {
        let m = msg_for_status(502, r#"{"error":"mqtt_unreachable"}"#);
        assert!(m.contains("502") && m.contains("mosquitto"), "{m}");
    }

    #[test]
    fn status_404_is_short() {
        assert_eq!(msg_for_status(404, "nope"), "scene not found (404)");
    }
}
