//! Scene Hub desktop GUI (M2b) — window + wiring only.
//!
//! All logic (HTTP calls, payload parsing, color math) lives in `logic.rs`
//! (slint-free, unit-tested). This file only connects the Slint window to
//! background workers:
//!
//! - HTTP: ureq (blocking) on short-lived std::thread workers; only plain
//!   Send data crosses back, applied via `Weak::upgrade_in_event_loop`.
//!   The UI thread never performs a request.
//! - MQTT: rumqttc async client on one dedicated thread with a current-thread
//!   tokio runtime; retained bulb reports are parsed and pushed to the UI
//!   through the same channel. A dead broker just means the bulb swatches
//!   stay "-" placeholders — no crash, no blocking.

mod logic;

use slint::Weak;

slint::include_modules!();

fn main() -> Result<(), slint::PlatformError> {
    let ui = MainWindow::new()?;
    let weak = ui.as_weak();

    // Start disconnected-friendly: fetch scenes once, open the MQTT
    // subscription loop; both survive their backend being down.
    spawn_refresh(weak.clone());
    spawn_mqtt(weak.clone());

    ui.on_refresh({
        let weak = weak.clone();
        move || spawn_refresh(weak.clone())
    });

    ui.on_play({
        let weak = weak.clone();
        move |slug| {
            let Some(ui) = weak.upgrade() else { return };
            let preview = ui.get_preview();
            spawn_play(weak.clone(), slug.to_string(), preview);
        }
    });

    ui.on_stop_all({
        let weak = weak.clone();
        move || spawn_stop(weak.clone())
    });

    ui.run()
}

// ------------------------------------------------------------ workers ----

fn set_banner(weak: &Weak<MainWindow>, msg: String) {
    let weak = weak.clone();
    let _ = weak.upgrade_in_event_loop(move |ui| ui.set_error_text(msg.into()));
}

fn spawn_refresh(weak: Weak<MainWindow>) {
    std::thread::spawn(move || {
        let result = logic::fetch_scenes().map(|dtos| {
            dtos.into_iter()
                .map(|d| SceneRow {
                    name: d.name.into(),
                    description: d.description.into(),
                    steps_label: d.steps_label.into(),
                    slug: d.slug.into(),
                })
                .collect::<Vec<_>>()
        });
        let _ = weak.upgrade_in_event_loop(move |ui| match result {
            Ok(rows) => {
                ui.set_error_text("".into());
                ui.set_scenes(slint::ModelRc::new(slint::VecModel::from(rows)));
            }
            Err(msg) => ui.set_error_text(msg.into()),
        });
    });
}

fn spawn_play(weak: Weak<MainWindow>, slug: String, preview: bool) {
    std::thread::spawn(move || {
        let msg = logic::play_scene(&slug, preview).map(|()| String::new()).unwrap_or_else(|e| e);
        set_banner(&weak, msg);
    });
}

fn spawn_stop(weak: Weak<MainWindow>) {
    std::thread::spawn(move || {
        let msg = logic::stop_all().map(|()| String::new()).unwrap_or_else(|e| e);
        set_banner(&weak, msg);
    });
}

fn spawn_mqtt(weak: Weak<MainWindow>) {
    std::thread::spawn(move || {
        let rt = match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(rt) => rt,
            Err(e) => {
                eprintln!("mqtt thread: cannot build tokio runtime: {e}");
                return;
            }
        };
        rt.block_on(run_mqtt(weak));
    });
}

async fn run_mqtt(weak: Weak<MainWindow>) {
    let mut opts = rumqttc::MqttOptions::new(
        "scenehub-desktop",
        logic::broker_host(),
        logic::broker_port(),
    );
    opts.set_keep_alive(std::time::Duration::from_secs(10));
    let (client, mut conn) = rumqttc::AsyncClient::new(opts, 16);

    loop {
        match conn.poll().await {
            Ok(rumqttc::Event::Incoming(rumqttc::Packet::ConnAck(_))) => {
                for topic in logic::BULB_TOPICS {
                    if let Err(e) = client.subscribe(topic, rumqttc::QoS::AtLeastOnce).await {
                        eprintln!("mqtt subscribe {topic}: {e}");
                    }
                }
            }
            Ok(rumqttc::Event::Incoming(rumqttc::Packet::Publish(p))) => {
                if let Some(idx) = logic::bulb_topic_index(&p.topic) {
                    let payload = String::from_utf8_lossy(&p.payload);
                    if let Some(view) = logic::parse_bulb_payload(&payload) {
                        let _ = weak.upgrade_in_event_loop(move |ui| {
                            apply_bulb(&ui, idx, &view);
                        });
                    }
                }
            }
            Ok(_) => {}
            Err(e) => {
                // Broker down / flaky: rumqttc backs off and retries on its
                // own; the swatches simply stay "-" until reports arrive.
                eprintln!("mqtt connection: {e}");
            }
        }
    }
}

/// Push one parsed bulb state into the matching fixed bulb slot.
fn apply_bulb(ui: &MainWindow, idx: usize, v: &logic::BulbView) {
    let (r, g, b) = (v.r as i32, v.g as i32, v.b as i32);
    match idx {
        0 => {
            ui.set_bulb1_known(v.known);
            ui.set_bulb1_on(v.on);
            ui.set_bulb1_red(r);
            ui.set_bulb1_green(g);
            ui.set_bulb1_blue(b);
        }
        1 => {
            ui.set_bulb2_known(v.known);
            ui.set_bulb2_on(v.on);
            ui.set_bulb2_red(r);
            ui.set_bulb2_green(g);
            ui.set_bulb2_blue(b);
        }
        2 => {
            ui.set_bulb3_known(v.known);
            ui.set_bulb3_on(v.on);
            ui.set_bulb3_red(r);
            ui.set_bulb3_green(g);
            ui.set_bulb3_blue(b);
        }
        _ => {}
    }
}
