//! Scene Hub engine — walking skeleton (M1 in progress).
//!
//! Connects to the local Mosquitto broker and subscribes to the existing
//! `lightsfx/*` contract so the GTK panel, Android app, voice control and
//! waybar pill keep working. Effect playback (breathe/candle/rainbow/wave,
//! snapshot/restore, scene playback) is implemented in subsequent commits;
//! until then the Python daemon (`~/.config/hypr/scripts/lights-fx.py`)
//! remains the active engine (fallback policy: keep both until parity).

use anyhow::Result;
use rumqttc::{AsyncClient, Event, EventLoop, MqttOptions, QoS};

const BROKER_HOST: &str = "127.0.0.1";
const BROKER_PORT: u16 = 1883;
const TOPIC_COMMAND: &str = "lightsfx/command";

#[tokio::main]
async fn main() -> Result<()> {
    env_logger_init();
    let mut opts = MqttOptions::new("scene-engine", BROKER_HOST, BROKER_PORT);
    opts.set_keep_alive(std::time::Duration::from_secs(20));
    // LWT parity with lights-fx.py: a dead engine must not leave stale
    // effect status behind. Disabled while the Python daemon is active.
    // opts.set_last_will(...) — re-enable at switchover (see docs/ARCHITECTURE.md).

    let (client, event_loop) = AsyncClient::new(opts, 16);
    tokio::spawn(handle_events(event_loop));
    client.subscribe(TOPIC_COMMAND, QoS::AtLeastOnce).await?;
    eprintln!("scene-engine skeleton connected, subscribed to {TOPIC_COMMAND}");
    Ok(())
}

async fn handle_events(mut event_loop: EventLoop) {
    loop {
        match event_loop.poll().await {
            Ok(Event::Incoming(rumqttc::Packet::Publish(p))) => {
                let payload = String::from_utf8_lossy(&p.payload);
                eprintln!("[cmd] {}: {payload}", p.topic);
            }
            Ok(Event::Outgoing(rumqttc::Outgoing::PingReq)) => {}
            Ok(_) => {}
            Err(e) => {
                eprintln!("connection error: {e} (broker will be retried)");
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            }
        }
    }
}

fn env_logger_init() {
    // Minimal: journald captures stderr under the systemd unit.
    eprintln!("scene-engine starting");
}
