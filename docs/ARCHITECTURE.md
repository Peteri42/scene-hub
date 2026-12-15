# Architecture

    phone / desktop                    PC (MilleniumFalcon)
    ┌──────────────┐   HTTP   ┌─────────────────────────────────────┐
    │ GUIs: Slint  │ ───────► │ Laravel = BACKEND (serve :8080)     │
    │ native app,  │  REST    │  scene store (SQLite), scheduler,   │
    │ web views    │          │  triggers, REST API /api/scenes     │
    └──────────────┘          └───────────┬─────────────────────────┘
                                          │ publish "play scene X"
                                          ▼
    ┌──────────────┐  MQTT   ┌─────────────────────────┐   MQTT    ┌────────────┐
    │ lights-panel │ ◄─────► │ Mosquitto 1883 (LAN)    │ ◄───────► │ Zigbee2MQTT│
    │ waybar, voice│          │ scenehub/* lightsfx/*  │  (on Deck)│ → 3 bulbs  │
    │ Android app  │          └───────────▲─────────────┘           └────────────┘
    └──────────────┘                      │
                              ┌───────────┴────────────┐
                              │ scene-engine (Rust)    │
                              │ effect loops ~1 Hz/bulb│
                              │ snapshot + restore     │
                              └────────────────────────┘

## Decisions

- **Topic compatibility first.** The engine consumes `lightsfx/command` and
  publishes retained `lightsfx/status` exactly like `lights-fx.py`, so every
  existing client (GTK panel, Android app, voice control, waybar pill) is
  unaffected. New scene-level topics live under `scenehub/*`.
- **One backend, two UIs.** Laravel owns the scene definitions (steps:
  bulbs, color/kelvin/brightness, fade times) in SQLite — the single source
  of truth — and exposes a REST API (`GET/POST /api/scenes`, play intent →
  MQTT publish). Two clients: the **Slint native desktop app** (primary
  authoring UI) and optional Laravel web views. Clients never write the DB
  directly; all changes go through the API. The engine fetches scenes from
  the API, caches them, and plays them on `scenehub/play`. Laravel never
  touches effects directly — it only publishes play/stop intents.
- **Phone stays MQTT-only.** The engine republishes the scene registry
  (fetched from the API) as retained `scenehub/scenes`, so the Android app
  browses and plays scenes without reaching the web server.
- **Engine = only continuous publisher.** Effect loops publish ≤1 cmd/s/bulb
  with a `transition` value so bulbs interpolate — proven by the Python
  daemon and kept as the design point.
- **Python fallback.** `lights-fx.py` stays installed and runnable until the
  Rust engine passes the parity checklist below; only one of the two may run
  (systemd user unit `scene-engine.service` replaces `lights-fx.service`).
  The LWT is enabled at switchover only.
- **SQLite + LAN-trust.** No MySQL daemon, no web auth — same trust model as
  the Zigbee2MQTT dashboard on this network.

## MQTT topic contract

| Topic | Direction | Payload |
| --- | --- | --- |
| `lightsfx/command` | clients → engine | `{"fx":"breathe","target":"bulb_1","on":true,"speed":1.0}` |
| `lightsfx/status` | engine → everyone (retained + LWT) | `{"bulb_1":"wave",...}` — null when idle |
| `scenehub/play` | Laravel → engine | `{"scene":"relax","preview":false}` |
| `scenehub/stop` | Laravel → engine | `{"target":"all"}` |
| `scenehub/scenes` | engine → everyone (retained) | scene registry mirror for MQTT-only clients (phone) |
| `zigbee2mqtt/<bulb>/set` `/get`, `zigbee2mqtt/<bulb>` | engine ↔ Z2MQTT | standard Z2MQTT |

## Parity checklist before retiring lights-fx.py

- [ ] breathe / candle / rainbow / wave match Python timing & bands
- [ ] pre-effect snapshot taken from a fresh `get` (not cache), restored on stop
- [ ] `wave` forces all three bulbs with 120° offsets
- [ ] ≤1 publish/s/bulb, `transition` interpolation
- [ ] LWT clears `lightsfx/status` on unclean death; broker outage → auto-reconnect, no burst
- [ ] speed clamp 0.2–3.0; malformed commands logged, ignored
