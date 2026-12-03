# ARION Pit Wall — what the driver app sends (protocol version 1)

All numbers are little-endian. Two WebRTC data channels, both opened by the coach's browser:

| Channel | Settings | Carries |
|---|---|---|
| `fast` | `ordered: false, maxRetransmits: 0` | fast frames (kind 1, up to 30 Hz), cars frames (kind 2, 10 Hz) and comparison frames (kind 3, with kind 1), binary |
| `slow` | reliable, ordered | slow message (JSON text, 2 Hz), reference (`ref`), corner verdicts (`corner`) and, since v0.1.29, the session catch-up (`hist`) when the channel opens and when a new session starts; latency ping `p:<number>` → reply `q:<same number>` |

Every binary frame starts with `version (u8) = 1`, `kind (u8)`.

## Fast frame (kind 1), 88 bytes — the driver's car (76 before v0.1.28; readers take ≥ 76 and read 76–87 only when present)

| Offset | Type | Field |
|---|---|---|
| 0 | u8 | version = 1 |
| 1 | u8 | kind = 1 |
| 2 | u16 | flags: bit0 ABS active · bit1 TC active · bit2 in pits · bit3 lap invalid · bits4–7 wheel lock FL, FR, RL, RR |
| 4 | u32 | sequence (+1 per frame; a gap = a dropped frame) |
| 8 | f64 | game time of this sample (s) |
| 16 | f32 | lap distance (m) |
| 20 | i16 | lap number |
| 22 | i8 | gear (−1 reverse, 0 neutral) |
| 23 | u8 | reserved |
| 24 | f32 ×3 | world position x, y, z (m) |
| 36 | f32 | speed (m/s) |
| 40 | f32 | engine rpm |
| 44 | f32 | throttle 0–1 (pedal, unfiltered) |
| 48 | f32 | brake 0–1 (pedal, unfiltered) |
| 52 | f32 | steering −1…1 |
| 56 | f32 | clutch 0–1 |
| 60 | f32 ×4 | brake pressure FL, FR, RL, RR, 0–1 (LMU's value; not bar) |
| 76 | f32 ×3 | since v0.1.28: acceleration x, y, z in the car's own axes (LMU's `mLocalAccel`, m/s²): z > 0 under braking, x > 0 towards the car's left (as TinyPedal reads it) |

Wheel lock: speed > 5 m/s, brake pedal > 5 %, and the wheel turning under 30 % of road speed.

## Cars frame (kind 2) — every car, for the map

`version, kind=2, count (u16)`, then 16 bytes per car:
`slot id (u16), place (u8), bits (u8: bit0 in pits, bit1 the driver's car), x (f32), z (f32), lap distance (f32)`.
The slot id matches `grid[].id` in the slow message. Positions come from each car's telemetry slot (LMU updates
those ~50 times a second), falling back to timing positions (5–6 a second) for a car without one. Sent 10 times a second;
the dashboard moves cars smoothly between frames.

## Comparison frame (kind 3), 24 bytes — live delta and ghost (since v0.1.15)

Sent with each fast frame once there is a class-best reference lap and the car is on its line.

| Offset | Type | Field |
|---|---|---|
| 0 | u8 | version = 1 |
| 1 | u8 | kind = 3 |
| 2 | u16 | reference revision (matches `rev` in the `ref` message) |
| 4 | f32 | live delta to the class best (s; + = slower) |
| 8 | f32 ×2 | ghost (the class-best car at the same time into the lap): world x, z |
| 16 | f32 | distance along the reference line (m) |
| 20 | f32 | live delta to the driver's own best lap (s; NaN while there is none) |

The class best is the fastest valid lap of any car in the driver's class, recorded since the app started, from LMU's
telemetry. The driver's own best is the fastest valid lap of their own car, used from the start of the lap after it.

## Reference message (JSON, `"t": "ref"`)

Sent when the reference changes and every 20 s: `rev`, `car` (slot id), `name`, `own` (true when the class best is the
driver's own lap), `lap` (class-best lap time), `own_lap` (the driver's best lap time or null), `len` (m),
`line` ([x, z, distance, km/h] about every 5 m, at most ~1500 points), `corners` (n, brake/apex/end distances, minimum
km/h, `at_brake` and `at_apex` as [x, z]), `recent` (the last corner verdicts).

## Corner verdict (JSON, `"t": "corner"`)

After each corner of the reference: `n`, `lap`, `dt` (s lost (+) or gained (−) from 50 m before braking to the
corner's end), `brake_m` (− = braked earlier than the reference), `vmin` and `vexit` (km/h against the reference),
`abs`, `lock`, `rev`.

## Track map (JSON, `"t": "track"`, since v0.1.36)

The track's outline from one clean lap of the driver's own car (TinyPedal's method): from the line to the line, no pit
visit, no jump over 100 m between two readings, not invalidated by LMU. Saved on the driver's PC (`tracks\<track>_<lap
length m>.json` in the app's folder; a point every 5 m) and from then on sent at once. Sent after the session catch-up to every
page that connects, and to every page when it is first recorded:
`{"t":"track","v":1,"track":name as in the session,"len":lap length (m),"sectors":[S1 end, S2 end] (m into the lap),
"pts":[[x, z, distance into the lap, height], …]}` (metres, LMU's own axes and distance; at most 1500 points). The sector
lines are where LMU measures them: the car's position at the times LMU gives for sector 1 and 2 (`mCurSector1`,
`mCurSector2`, from `mLapStartET`), so LMU's own sector numbering (`mSector`: 1 = S1, 2 = S2, 0 = S3) plays no part.
Readers that don't know `track` ignore it.

## Slow message (JSON, `"t": "slow"`)

`session` (track, type, time, phase, flags, air/track temperature, rain, wetness min/avg/max, grip, clouds; `sectorFlags` is LMU's `mSectorFlag` as sent: 1 = local yellow in that sector,
11 = clear (seen in LMU), so readers must test `== 1`, not `> 0`),
`car` (fuel, capacity, virtual energy, battery, TC (`tc`, LMU's `mTC`, «TC1» traction control; since v0.1.27 also
`tcCut`, `mTCCut`, «TC2» power cut, and `tcSlip`, `mTCSlip`, «TC3» slip angle), ABS, map, brake bias front, delta, damage, four wheels with
tyre temperatures °C, carcass, pressure kPa, wear, brake temperature, flat, compound),
`grid` (per car: id, driver name as in the game, car, class, place, laps, best, last, sectors, gaps, pits, stops,
virtual energy, front and rear tyre compound names `tyreF`/`tyreR`; since v0.1.24 also per wheel, FL FR RL RR,
`tyreWear` (tyre life 0–1) and `tyreCI` (the compound's index in that car's tyre list); since v0.1.26 `pens`, the
penalties still to serve, oldest first, in LMU's words from its results stream ("Drive Thru", "Stop/Go", …; "Penalty" when
the type is unknown), always as many as LMU's count `penalties`).

Since v0.1.35 (TinyPedal as the baseline for LMU's data):
- `session`: `tlMax`, the track-limit points that bring a penalty (null when the session has no track limits);
  `timeScale`, the session's time scale (1 = real time), measured from how fast LMU's time of day moves against the
  session clock over at least 5 s (null until measured).
- `car`: `mig`/`migMax` brake migration level and its max, `arbF`/`arbFMax` and `arbR`/`arbRMax` front and rear
  anti-roll bar (a max of 0 = not on this car; migration as a % = (1 − mig ÷ migMax) × 2.5, TinyPedal's reading),
  `regen` (kW), `motor` (0 n/a, 1 off, 2 drain, 3 regen), `battery` (0–1, LMU's `mBatteryChargeFraction`), `motorT`
  and `motorWaterT` (°C), `lc` lift-and-coast progress (0–1), `limiter` and `lights` (true/false), `water` and `oil`
  engine temperatures (°C), `tl` your track-limit points now (null when the session has none); each wheel also has
  `inner`, the tyre's inner-layer temperature (inside / middle / outside, °C).
- `grid`, per car: `finish` (0 none, 1 finished, 2 DNF, 3 DQ), `qual` (qualifying position), `lapsNow` (laps done:
  the higher of timing's count and telemetry's, which updates sooner at the line; `laps` stays timing's count, used to
  record each lap with its time), `inc` ([incidents with a car, with something fixed]) and `tlp` (track-limit points,
  null until a warning), both from LMU's results stream. `pitState` (sent since v0.1.24): 0 none, 1 requested,
  2 entering, 3 stopped, 4 exiting.
SteamIDs are never sent.

## Session catch-up (JSON, `"t": "hist"`, since v0.1.29)

Sent first when a page connects (the coach's `slow` channel opens, or My dashboard opens `/events`), and again to every
page watching when a new session starts: another track, session type, server or own car, or the session clock going back
(a restart). It is the driver app's session log (see `src/journal.rs`), so a reloaded page or a coach joining late
rebuilds Events, the laps table, stints and class bests. Readers that don't know `hist` ignore it.

In parts of about 16 KB, in order: `{"t":"hist","v":1,"sid":<session folder name>,"part":0…of−1,"of":n,"steps":[…]}`.
Part 0 also has `track`, `type` (LMU's session type), `start` (wall clock ms when the log started) and `secB`
(two lists of lap distances, m, where cars completed sector 1 and 2; up to 60 each). A page collects the parts of one
`sid` and replays the steps in order, each at `start + w`; slow messages arriving meanwhile wait until it's done.
An empty `steps` list means the session has just started: the page starts its history over.
Since v0.1.36 the catch-up is followed by the track map message (`"t": "track"`) when there is one for this track.

A step is either an object (the driver's own car and the session) or an array (another car):
- `{"w": ms since start, "e": session clock (s), "g": [car], "s": {…}, "c": {…}, "pt": s}`; only what changed is there.
  `s` holds the session's `yellow`, `sectorFlags`, `rain`, `track_temp`, `start`; `c` the car's `impactET`, `impact`,
  `tc`, `tcCut`, `tcSlip`, `abs`, `rearBias`, `map` (since v0.1.35 also `mig`, `migMax`, `arbF`, `arbFMax`, `arbR`,
  `arbRMax`, `regen`); `pt` the pit stop estimate (s) when the driver's stop count changed.
- `[w, e, car]` for another car: its first entry, then its pit stops, penalties and driver swaps, its laps holding its best
  lap and best sectors, and its latest 10 laps.

`car` = `[id, laps, last, s1, s2, countLap, best, stops, penalties, energy × 1000 (−1 none), extra?]`, times in seconds
exactly as in the slow message. `extra` comes in a car's first entry and whenever one of its fields changed: `n` name,
`cl` class, `car`, `p` player, `pens`, `ci` tyreCI, `tf` tyreF, `tr` tyreR.

Data source: LMU's own shared memory `LMU_Data`; layout generated from pyLMUSharedMemory (see THIRD-PARTY.md)
and checked field by field in `cargo test`.
