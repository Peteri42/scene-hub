# Scene Hub — REST API (M2a)

Base URL: `http://<host>:8000/api` (LAN dev server: `php artisan serve --port 8000`).
No authentication — LAN trust model (same as the Zigbee2MQTT dashboard).
All request/response bodies are JSON. Errors use Laravel's standard JSON shapes
(`{"message":...,"errors":{...}}` for 422 validation, `{"error":"mqtt_unreachable"}` for 502).

## Endpoints

| Method | Path | Purpose | Success |
| --- | --- | --- | --- |
| GET | `/api/health` | Liveness probe for the native GUI | 200 `{"status":"ok"}` |
| GET | `/api/scenes` | List all scenes | 200 `[scene, ...]` |
| POST | `/api/scenes` | Create a scene (slug derived from `name`) | 201 `scene` |
| GET | `/api/scenes/{slug}` | Fetch one scene by slug | 200 `scene` / 404 |
| PUT | `/api/scenes/{slug}` | Full update (name, description, steps; slug is immutable) | 200 `scene` / 404 |
| DELETE | `/api/scenes/{slug}` | Delete a scene | 204 / 404 |
| POST | `/api/scenes/{slug}/play` | Publish play intent to MQTT | 200 `{"published":{...}}` / 404 / 502 |
| POST | `/api/stop` | Publish stop intent to MQTT | 200 `{"published":{...}}` / 502 |

### Scene object

```json
{
  "id": 1,
  "name": "relax",
  "slug": "relax",
  "description": "Warm, dim glow for winding down in the evening.",
  "steps": [ { "target": "all", "state": "ON", "brightness": 60, "color_temp": 450, "transition": 6 } ],
  "updated_at": "2026-12-15T20:51:54.000000Z"
}
```

- `name` — required, unique, max 255 chars.
- `slug` — auto-derived from `name` with `Str::slug` on create; if the slug is
  taken, `-2`, `-3`, ... is appended (e.g. `movie-night-2`). The slug never
  changes afterwards, so it is a stable identifier (PUT keeps the slug even
  when the name changes).
- `description` — optional string, max 2000 chars.

## Steps schema (strict)

`steps` is an array of **1..20** step objects. **Unknown keys are rejected** —
a step may only contain the fields below.

| Field | Required | Type / allowed values | Notes |
| --- | --- | --- | --- |
| `target` | yes | `"all"` \| `"bulb_1"` \| `"bulb_2"` \| `"bulb_3"` | |
| `state` | no | `"ON"` \| `"OFF"` | case-sensitive |
| `brightness` | no | int `1..254` | |
| `color_temp` | no | int `153..500` (mireds) | **mutually exclusive with `color`** |
| `color` | no | `{"r":0-255,"g":0-255,"b":0-255}` each int | **mutually exclusive with `color_temp`**; exactly the `r`/`g`/`b` keys |
| `transition` | no | number `0..60` | seconds; the bulb interpolates |

At least one of `state`, `brightness`, `color_temp`, `color` is required per step
(a step that only sets `target`/`transition` is rejected).

Full example:

```json
[
  { "target": "bulb_1", "state": "OFF", "transition": 2 },
  { "target": "bulb_2", "state": "ON", "brightness": 180, "color_temp": 330, "transition": 3 },
  { "target": "bulb_3", "color": { "r": 120, "g": 40, "b": 60 }, "transition": 4 }
]
```

## Play / stop — MQTT contract

Per `docs/ARCHITECTURE.md`, Laravel only publishes intents; the Rust engine plays them.

| Action | Topic | Payload |
| --- | --- | --- |
| Play | `scenehub/play` | `{"scene":"<name>","preview":<bool>}` |
| Stop | `scenehub/stop` | `{"target":"all"}` |

- `POST /api/scenes/{slug}/play` body is optional: `{"preview": true|false}`
  (default `false`). `preview` is published verbatim for the engine's
  snapshot-and-restore behavior.
- If the broker is unreachable, the endpoint fails fast and returns
  **502** `{"error":"mqtt_unreachable"}` (the real reason is logged server-side).
- Broker comes from `MQTTHOST` / `MQTTPORT` env (defaults `127.0.0.1:1883`).

## Examples

```bash
# health
curl -s http://localhost:8000/api/health

# list
curl -s http://localhost:8000/api/scenes

# create
curl -s -X POST http://localhost:8000/api/scenes \
  -H 'Content-Type: application/json' -H 'Accept: application/json' \
  -d '{
    "name": "Movie Night",
    "description": "Dark room, warm accent.",
    "steps": [
      {"target": "bulb_1", "state": "OFF", "transition": 2},
      {"target": "bulb_3", "state": "ON", "brightness": 40, "color": {"r": 120, "g": 40, "b": 60}, "transition": 4}
    ]
  }'

# fetch / update / delete
curl -s http://localhost:8000/api/scenes/movie-night
curl -s -X PUT http://localhost:8000/api/scenes/movie-night \
  -H 'Content-Type: application/json' -H 'Accept: application/json' \
  -d '{"name": "Movie Night", "description": "Even darker.", "steps": [{"target": "all", "state": "OFF"}]}'
curl -s -X DELETE http://localhost:8000/api/scenes/movie-night

# play (preview defaults to false) — requires the MQTT broker
curl -s -X POST http://localhost:8000/api/scenes/movie-night/play
curl -s -X POST http://localhost:8000/api/scenes/movie-night/play \
  -H 'Content-Type: application/json' -H 'Accept: application/json' \
  -d '{"preview": true}'

# stop everything
curl -s -X POST http://localhost:8000/api/stop \
  -H 'Content-Type: application/json' -H 'Accept: application/json' \
  -d '{"target": "all"}'
```

## Response codes

| Code | When |
| --- | --- |
| 200 | read/update/play/stop OK |
| 201 | scene created |
| 204 | scene deleted |
| 404 | unknown `{slug}` |
| 422 | validation failure (`errors` object names the exact path, e.g. `steps.0.color`) |
| 502 | broker unreachable on play/stop (`{"error":"mqtt_unreachable"}`) |
