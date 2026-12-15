//! Scene Hub engine — Rust replacement for `lights-fx.py` (M1).
//!
//! Connects to the local Mosquitto broker, subscribes to the existing
//! `lightsfx/*` contract plus the raw `zigbee2mqtt/bulb_N` reports, and runs
//! the effect loops (breathe/candle/rainbow/wave) with snapshot + restore.
//! All behavior lives in `engine`/`effects`/`commands` (unit-tested without a
//! broker); this file is only MQTT wiring and the 5 Hz tick loop.
//!
//! Fallback policy: while the Python daemon is still active, set
//! `SCENE_ENGINE_ACTIVE=1` to enable *publishing* (and the LWT). Without it the
//! engine connects, subscribes, parses commands and runs the loops, but logs
//! `would-publish ...` instead of touching the bulbs.

mod commands;
mod effects;
mod engine;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use rumqttc::{
    AsyncClient, Event, EventLoop, LastWill, MqttOptions, Packet, QoS,
};
use tokio::sync::mpsc;

use crate::commands::BULBS;
use crate::engine::{Engine, Publisher, NULL_STATUS, TOPIC_COMMAND, TOPIC_STATUS};

/// Broker defaults to localhost; override with SCENE_BROKER_HOST (the LAN
/// broker has moved between the PC and the Steam Deck before — e.g.
/// SCENE_BROKER_HOST=192.168.0.102).
const DEFAULT_BROKER_HOST: &str = "127.0.0.1";
const DEFAULT_BROKER_PORT: u16 = 1883;
/// Main loop period, like Python's `time.sleep(0.2)`.
const TICK_PERIOD: Duration = Duration::from_millis(200);
/// How long to let snapshot `get` reports land before reading the cache.
const SNAPSHOT_WAIT: Duration = Duration::from_millis(350);
/// Reconnect pause after an event-loop error (Python respawns sub after 1s).
const RECONNECT_PAUSE: Duration = Duration::from_secs(1);

fn now_secs() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn active_flag() -> bool {
    std::env::var("SCENE_ENGINE_ACTIVE").map(|v| v == "1").unwrap_or(false)
}

fn broker_addr() -> (String, u16) {
    let host = std::env::var("SCENE_BROKER_HOST").unwrap_or_else(|_| DEFAULT_BROKER_HOST.into());
    let port = std::env::var("SCENE_BROKER_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(DEFAULT_BROKER_PORT);
    (host, port)
}

/// Publishes over the rumqttc client. Publishes attempted while the broker is
/// down are dropped (logged) instead of queued, so a reconnect never bursts
/// stale effect frames — matching the Python daemon, whose `mosquitto_pub`
/// invocations simply fail while the broker is away.
struct MqttPublisher {
    client: AsyncClient,
    connected: Arc<AtomicBool>,
}

impl Publisher for MqttPublisher {
    async fn publish(&mut self, topic: &str, payload: &str, retain: bool) {
        if !self.connected.load(Ordering::Relaxed) {
            eprintln!("publish dropped (broker down): {topic} {payload}");
            return;
        }
        if let Err(e) = self
            .client
            .publish(topic, QoS::AtLeastOnce, retain, payload.as_bytes().to_vec())
            .await
        {
            eprintln!("publish error on {topic}: {e}");
        }
    }
}

/// Dry-run sink used while the Python daemon is still the active engine:
/// everything is logged with a `would-publish` prefix, nothing is sent.
struct DryRunPublisher;

impl Publisher for DryRunPublisher {
    async fn publish(&mut self, topic: &str, payload: &str, retain: bool) {
        let retain_tag = if retain { " [retain]" } else { "" };
        eprintln!("would-publish {topic} {payload}{retain_tag}");
    }
}

/// Selects the real client or the dry-run logger based on the active flag.
enum Out {
    Live(MqttPublisher),
    Dry,
}

impl Publisher for Out {
    async fn publish(&mut self, topic: &str, payload: &str, retain: bool) {
        match self {
            Out::Live(p) => p.publish(topic, payload, retain).await,
            Out::Dry => DryRunPublisher.publish(topic, payload, retain).await,
        }
    }
}

enum Ev {
    /// (Re)connected to the broker; subscriptions are in place.
    Connected,
    Message { topic: String, payload: String },
}

fn main() -> Result<()> {
    // rt-multi-thread so a blocked publish never stalls the tick loop.
    tokio::runtime::Runtime::new()?.block_on(run())
}

async fn run() -> Result<()> {
    let active = active_flag();
    let (host, port) = broker_addr();
    let broker = format!("{host}:{port}");
    eprintln!("scene-engine starting (active={active}, broker={broker})");

    let mut opts = MqttOptions::new("scene-engine", host, port);
    opts.set_keep_alive(Duration::from_secs(20));
    // LWT parity with lights-fx.py: a dead engine must not leave stale effect
    // status behind. Only enabled once this engine is THE engine.
    if active {
        opts.set_last_will(LastWill {
            topic: TOPIC_STATUS.to_string(),
            message: NULL_STATUS.as_bytes().to_vec().into(),
            qos: QoS::AtMostOnce,
            retain: true,
        });
    }

    let (client, event_loop) = AsyncClient::new(opts, 16);
    let connected = Arc::new(AtomicBool::new(false));
    let (tx, mut rx) = mpsc::unbounded_channel::<Ev>();
    tokio::spawn(handle_events(
        event_loop,
        client.clone(),
        connected.clone(),
        tx,
        broker,
    ));

    let mut out = if active {
        Out::Live(MqttPublisher { client, connected })
    } else {
        Out::Dry
    };

    let mut engine = Engine::new();
    let mut tick = tokio::time::interval(TICK_PERIOD);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut first_connect = true;

    loop {
        tokio::select! {
            Some(ev) = rx.recv() => match ev {
                Ev::Connected => {
                    if first_connect {
                        first_connect = false;
                        // crash recovery: nothing is running any more
                        out.publish(TOPIC_STATUS, NULL_STATUS, true).await;
                        // prime the device cache so first snapshots are accurate
                        for b in BULBS {
                            out
                                .publish(
                                    &format!("zigbee2mqtt/{b}/get"),
                                    r#"{"state":"ALL"}"#,
                                    false,
                                )
                                .await;
                        }
                    } else {
                        // refresh retained status after a broker outage
                        engine.publish_status(&mut out).await;
                    }
                }
                Ev::Message { topic, payload } => {
                    if topic == TOPIC_COMMAND {
                        if let Some(pending) = engine.on_command(&payload, &mut out).await {
                            if pending.needs_wait {
                                // let the get reports land in the cache
                                tokio::time::sleep(SNAPSHOT_WAIT).await;
                            }
                            engine.commit_start(pending, now_secs(), &mut out).await;
                        }
                    } else if let Some(bulb) = bulb_from_topic(&topic) {
                        engine.device_report(bulb, &payload);
                    }
                }
            },
            _ = tick.tick() => {
                engine.tick_all(now_secs(), &mut out).await;
            }
        }
    }
}

/// `zigbee2mqtt/bulb_N` -> Some("bulb_N") for the known bulbs.
fn bulb_from_topic(topic: &str) -> Option<&'static str> {
    let name = topic.strip_prefix("zigbee2mqtt/")?;
    BULBS.into_iter().find(|b| *b == name)
}

async fn handle_events(
    mut event_loop: EventLoop,
    client: AsyncClient,
    connected: Arc<AtomicBool>,
    tx: mpsc::UnboundedSender<Ev>,
    broker: String,
) {
    // Subscribe to the command topic plus the exact per-bulb report topics,
    // like Python's repeated `-t zigbee2mqtt/bulb_N`.
    let mut subs: Vec<String> = vec![TOPIC_COMMAND.to_string()];
    for b in BULBS {
        subs.push(format!("zigbee2mqtt/{b}"));
    }
    loop {
        match event_loop.poll().await {
            Ok(Event::Incoming(Packet::ConnAck(_))) => {
                connected.store(true, Ordering::Relaxed);
                eprintln!("connected to broker at {broker}");
                // (Re)subscribe on every connect: the broker forgets
                // subscriptions after a clean-session reconnect.
                for t in &subs {
                    if let Err(e) = client.subscribe(t, QoS::AtLeastOnce).await {
                        eprintln!("subscribe error on {t}: {e}");
                    }
                }
                let _ = tx.send(Ev::Connected);
            }
            Ok(Event::Incoming(Packet::Publish(p))) => {
                let payload = String::from_utf8_lossy(&p.payload).to_string();
                // channel closed only at shutdown; nothing to do then
                let _ = tx.send(Ev::Message { topic: p.topic.clone(), payload });
            }
            Ok(_) => {}
            Err(e) => {
                connected.store(false, Ordering::Relaxed);
                eprintln!("connection error: {e} (retrying in {RECONNECT_PAUSE:?})");
                tokio::time::sleep(RECONNECT_PAUSE).await;
            }
        }
    }
}
