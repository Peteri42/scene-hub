# Scene Hub

Programmable lighting scenes for the three Zigbee RGB+CCT bulbs on this
network: a Rust effects engine talking MQTT (Zigbee2MQTT + Mosquitto) and a
Laravel web app for authoring, previewing, scheduling and triggering scenes.

## Layout

| Path | What | Stack |
| --- | --- | --- |
| `engine/` | Light-effects daemon — plays effects and scenes, publishes to Zigbee2MQTT | Rust (rumqttc, tokio) |
| `web/` | Backend: scene store (SQLite), scheduler, triggers, REST API; optional web views | Laravel 13, PHP 8.4, SQLite |
| `desktop/` | Native scene editor GUI — talks to the backend REST API, live state via MQTT | Rust (Slint) |
| `docs/` | Architecture and the MQTT topic contract | md |

The engine deliberately keeps the existing topic contract
(`lightsfx/command`, `lightsfx/status`) so `lights-panel.py`, the Android
Lights app, voice control and the waybar pill keep working unchanged. See
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Toolchains (all userland, no system packages)

- PHP: `~/.local/share/php/php` (static 8.4.15), linked at `~/.local/bin/php`
- Composer: `~/.local/bin/composer` (composer.phar)
- Rust: rustup at `~/.cargo` (`source ~/.cargo/env`)

## Development

```bash
# Engine
cd engine && cargo run            # skeleton: connects and logs lightsfx/command

# Web app
cd web && php artisan serve --host 0.0.0.0 --port 8080
php artisan migrate               # SQLite at web/database/database.sqlite

# Desktop GUI (Slint) — starts fine with backend/broker down (shows
# disconnected states); scene list + play/stop over REST, live bulb
# swatches over MQTT (zigbee2mqtt/bulb_1..3 retained reports).
cd desktop && cargo run
# Env: SCENEHUB_API (default http://127.0.0.1:8080),
#      SCENE_BROKER_HOST / SCENE_BROKER_PORT (default 127.0.0.1:1883)
```

## Git flow

This repo follows git-flow: `main` holds releases, `develop` is the
integration branch, work happens on `feature/<name>` branches merged into
`develop` with `--no-ff`; releases merge `develop` → `main`, tagged
`v<semver>`, then back into `develop`. (`pacman -S gitflow` optional; the
branch conventions are documented here and enforced by hand.)

## Status

- [x] M0 scaffold: repo, Laravel skeleton (SQLite), engine skeleton
- [x] M1 Rust engine: effects (breathe, candle, rainbow, wave), snapshot/restore — verified 27 tests; live bulb parity run still pending
- [x] M2 backend API (scenes CRUD, play/stop intents, health) + Slint desktop app — scheduler not built yet
- [ ] M3: engine consumes `scenehub/play` (+ retained `scenehub/scenes` mirror), scheduler, Android scene list, voice "prehraj scenu", retire Python daemon
