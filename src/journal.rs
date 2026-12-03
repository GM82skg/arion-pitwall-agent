//! v0.1.29: the session log on the driver's PC, and the catch-up a dashboard gets when it connects.
//!
//! One folder per session: `…/ARION Pit Wall/sessions/<start>_<track>_s<type>/` (the lap recordings use the same name).
//!  · `own.jsonl`: the full log of the driver's own car, only ever added to. Line 1 is the header; every other line is
//!    written when something the dashboard's history uses changed: the car's laps, stops, penalties or driver, the
//!    session's flags, rain and track temperature, the driver's settings or a contact.
//!  · `rivals.json`: every other car's latest 10 laps, plus the laps that hold its best lap and best sectors, and its
//!    pit stops, penalties and driver swaps. Rewritten every few seconds (a temporary file, then swapped in), so it
//!    never grows with the race. It also holds the sector boundaries learnt from LMU's lap distance.
//! A new session starts a new folder: another track, session type, server or own car, or the session clock going back
//! (a restart). If the app restarts during the same session, it reopens that session's folder and carries on.
//! Folders untouched for 30 days are deleted when the app starts.
//!
//! The catch-up (`"t":"hist"`, see PROTOCOL.md) is this log as a list of steps in time order, sent in parts of about
//! 16 KB before the live data, so a refreshed dashboard (or a coach joining late) rebuilds Events, laps and stints.
//!
//! A car's state in the log is a compact array (times in seconds exactly as LMU gives them, so sectors worked out from
//! them after a reload match the live ones to the last digit):
//!   [id, laps, last, s1, s2, countLap, best, stops, penalties, energy ×1000, extra?]
//! `extra` only when one of these changed (always in a car's first entry): n name, cl class, car, p player, pens,
//! ci tyreCI, tf tyreF, tr tyreR.

use std::collections::{HashMap, VecDeque};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Map, Value};

use crate::lmu::layout::LMUObjectOut;

pub type Shared = Arc<Mutex<Journal>>;

pub const KEEP_LAPS: usize = 10;
pub const KEEP_DAYS: u64 = 30;
pub const PART_BYTES: usize = 16_000;
const SEC_SAMPLES: usize = 60;
const RIVALS_EVERY: Duration = Duration::from_secs(5);
/// The session clock going back by more than this means a restart.
const BACK_SECS: f64 = 5.0;
/// An old folder is only reopened if it was written to within this time.
const REOPEN_SECS: u64 = 12 * 3600;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Key {
    pub track: String,
    pub kind: i64,
    pub server: String,
    pub vehicle: String,
}

impl Key {
    /// v0.1.32: the same session. An empty car name (in the garage, in the menus, spectating: LMU lists no own car) matches
    /// any car, so stepping out of the car is never a new session.
    pub fn matches(&self, o: &Key) -> bool {
        self.track == o.track && self.kind == o.kind && self.server == o.server
            && (self.vehicle == o.vehicle || self.vehicle.is_empty() || o.vehicle.is_empty())
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
struct Car {
    id: i64,
    laps: i64,
    last: f64,
    s1: f64,
    s2: f64,
    cl: i64,
    best: f64,
    stops: i64,
    pen: i64,
    e: i64,
    name: String,
    class: String,
    car: String,
    player: bool,
    pens: Value,
    ci: Value,
    tf: Value,
    tr: Value,
}

fn secs(v: &Value) -> f64 {
    v.as_f64().filter(|x| x.is_finite()).unwrap_or(0.0)
}
fn int(v: &Value) -> i64 {
    v.as_i64().or_else(|| v.as_f64().map(|x| x as i64)).unwrap_or(0)
}
fn text(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}
fn wall_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}
fn r1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

impl Car {
    fn of(g: &Value) -> Car {
        Car {
            id: int(&g["id"]),
            laps: int(&g["laps"]),
            last: secs(&g["last"]),
            s1: secs(&g["s1"]),
            s2: secs(&g["s2"]),
            cl: int(&g["countLap"]),
            best: secs(&g["best"]),
            stops: int(&g["stops"]),
            pen: int(&g["penalties"]),
            e: match g["energy"].as_f64() {
                Some(x) if (0.0..=1.0).contains(&x) => (x * 1000.0).round() as i64,
                _ => -1,
            },
            name: text(&g["name"]),
            class: text(&g["class"]),
            car: text(&g["car"]),
            player: g["player"].as_bool().unwrap_or(false),
            pens: g.get("pens").cloned().unwrap_or(Value::Null),
            ci: g.get("tyreCI").cloned().unwrap_or(Value::Null),
            tf: g.get("tyreF").cloned().unwrap_or(Value::Null),
            tr: g.get("tyreR").cloned().unwrap_or(Value::Null),
        }
    }
    fn extra_differs(&self, o: &Car) -> bool {
        self.name != o.name || self.class != o.class || self.car != o.car || self.player != o.player || self.pens != o.pens
            || self.ci != o.ci || self.tf != o.tf || self.tr != o.tr
    }
    /// Anything the dashboard's history reacts to (a lap, a stop, a penalty, a driver swap, other tyres).
    fn event_differs(&self, o: &Car) -> bool {
        self.laps != o.laps || self.stops != o.stops || self.pen != o.pen || self.extra_differs(o)
    }
    fn arr(&self, extra: bool) -> Value {
        let mut a = vec![json!(self.id), json!(self.laps), json!(self.last), json!(self.s1), json!(self.s2), json!(self.cl),
            json!(self.best), json!(self.stops), json!(self.pen), json!(self.e)];
        if extra {
            a.push(json!({ "n": self.name, "cl": self.class, "car": self.car, "p": self.player, "pens": self.pens,
                           "ci": self.ci, "tf": self.tf, "tr": self.tr }));
        }
        Value::Array(a)
    }
    /// The state after a log entry `a`, starting from the previous state (extra fields carry over when absent).
    fn merged(prev: Option<&Car>, a: &Value) -> Option<Car> {
        let a = a.as_array()?;
        if a.len() < 10 {
            return None;
        }
        let mut c = prev.cloned().unwrap_or_default();
        c.id = int(&a[0]);
        c.laps = int(&a[1]);
        c.last = secs(&a[2]);
        c.s1 = secs(&a[3]);
        c.s2 = secs(&a[4]);
        c.cl = int(&a[5]);
        c.best = secs(&a[6]);
        c.stops = int(&a[7]);
        c.pen = int(&a[8]);
        c.e = int(&a[9]);
        if let Some(x) = a.get(10).and_then(|x| x.as_object()) {
            if let Some(v) = x.get("n") { c.name = text(v) }
            if let Some(v) = x.get("cl") { c.class = text(v) }
            if let Some(v) = x.get("car") { c.car = text(v) }
            if let Some(v) = x.get("p") { c.player = v.as_bool().unwrap_or(false) }
            if let Some(v) = x.get("pens") { c.pens = v.clone() }
            if let Some(v) = x.get("ci") { c.ci = v.clone() }
            if let Some(v) = x.get("tf") { c.tf = v.clone() }
            if let Some(v) = x.get("tr") { c.tr = v.clone() }
        }
        Some(c)
    }
    /// Sector times of the lap just completed, when they are all there.
    fn sectors(&self) -> Option<[f64; 3]> {
        (self.s1 > 0.0 && self.s2 > self.s1 && self.last > self.s2).then(|| [self.s1, self.s2 - self.s1, self.last - self.s2])
    }
}

/// What is kept of one other car: its first entry, its events, its latest laps, and the laps with its bests.
#[derive(Default)]
struct Rival {
    base: Value,
    last: Car,
    ev: Vec<(u64, Value)>,
    laps: VecDeque<(u64, Value)>,
    best: Option<(f64, u64, Value)>,
    bsec: [Option<(f64, u64, Value)>; 3],
}

impl Rival {
    /// One entry after the first: sorts it into laps and/or events, and tracks the best lap and sectors.
    fn take(&mut self, q: u64, rec: Value, now: Car) {
        if now.laps != self.last.laps {
            if now.cl == 2 && now.last > 0.0 && self.best.as_ref().map_or(true, |b| now.last < b.0) {
                self.best = Some((now.last, q, rec.clone()));
            }
            if now.cl == 2 {
                if let Some(s) = now.sectors() {
                    for i in 0..3 {
                        if self.bsec[i].as_ref().map_or(true, |b| s[i] < b.0) {
                            self.bsec[i] = Some((s[i], q, rec.clone()));
                        }
                    }
                }
            }
            self.laps.push_back((q, rec.clone()));
            while self.laps.len() > KEEP_LAPS {
                self.laps.pop_front();
            }
        }
        if now.stops != self.last.stops || now.pen != self.last.pen || now.extra_differs(&self.last) {
            self.ev.push((q, rec));
        }
        self.last = now;
    }
    /// The kept entries in time order, each once.
    fn kept(&self) -> Vec<(u64, Value)> {
        let mut v: Vec<(u64, Value)> = self.ev.iter().cloned().chain(self.laps.iter().cloned()).collect();
        if let Some(b) = &self.best {
            v.push((b.1, b.2.clone()));
        }
        for b in self.bsec.iter().flatten() {
            v.push((b.1, b.2.clone()));
        }
        v.sort_by_key(|x| x.0);
        v.dedup_by_key(|x| x.0);
        v
    }
}

pub struct Journal {
    root: PathBuf,
    dir: Option<PathBuf>,
    stem: Option<String>,
    key: Option<Key>,
    start_wall: i64,
    track: String,
    kind: i64,
    last_now: f64,
    seq: u64,
    own: Vec<(u64, Value)>,
    own_last: Option<Car>,
    sess: Map<String, Value>,
    car: Map<String, Value>,
    pit_total: Option<f64>,
    rivals: HashMap<i64, Rival>,
    sec_b: [Vec<f64>; 2],
    cur_s: HashMap<i64, (f64, f64)>,
    dirty: bool,
    rivals_at: Instant,
    pub tried_reopen: bool,
    /// v0.1.36: the track's map message (`"t": "track"`), sent after the catch-up to every page that connects
    pub track_msg: Option<String>,
}

/// Folder name, as the lap recordings used before: `<unix seconds>_<track>_s<type>`.
pub fn safe(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect::<String>().trim_matches('-').chars().take(40).collect()
}

impl Journal {
    pub fn new(root: PathBuf) -> Self {
        cleanup(&root, KEEP_DAYS);
        Journal {
            root, dir: None, stem: None, key: None, start_wall: 0, track: String::new(), kind: -1, last_now: 0.0, seq: 0,
            own: Vec::new(), own_last: None, sess: Map::new(), car: Map::new(), pit_total: None, rivals: HashMap::new(),
            sec_b: [Vec::new(), Vec::new()], cur_s: HashMap::new(), dirty: false, rivals_at: Instant::now(), tried_reopen: false, track_msg: None,
        }
    }

    pub fn stem(&self) -> Option<&str> {
        self.stem.as_deref()
    }

    fn key_of(j: &Value, o: &LMUObjectOut) -> Key {
        let me = j["grid"].as_array().and_then(|g| g.iter().find(|c| c["player"].as_bool() == Some(true)));
        Key {
            track: text(&j["session"]["track"]),
            kind: int(&j["session"]["type"]),
            server: crate::protocol::cstr(&{ o.scoring.scoringInfo.mServerName }),
            vehicle: me.map(|c| text(&c["car"])).unwrap_or_default(),
        }
    }

    /// One slow message (2 Hz), whether anyone watches or not. Returns true when a new session started
    /// (or an earlier one was reopened), so every dashboard watching gets a fresh catch-up.
    pub fn observe(&mut self, j: &Value, o: &LMUObjectOut) -> bool {
        self.observe_at(j, o, wall_ms())
    }

    pub fn observe_at(&mut self, j: &Value, o: &LMUObjectOut, wall: i64) -> bool {
        if j["t"] != "slow" {
            return false;
        }
        let mut key = Self::key_of(j, o);
        // v0.1.32 (George, 1 Dec): no own car listed (garage, menus, spectating) is not a session change: keep the last car
        if key.vehicle.is_empty() {
            if let Some(k) = &self.key {
                key.vehicle = k.vehicle.clone();
            }
        }
        let now = j["session"]["now"].as_f64().unwrap_or(0.0);
        let mut started = false;
        let same = self.key.as_ref().map_or(false, |k| k.matches(&key));
        let back = self.key.is_some() && now < self.last_now - BACK_SECS;
        if !same || back {
            // another key: an earlier log of that same session may be reopened (app restart, or a car changed and back).
            // The clock going back is a restarted session: always a new log.
            self.tried_reopen = true;
            if !back && self.reopen(&key, now, wall) {
                started = true;
            }
            if !started {
                self.start(&key, now, wall);
                started = true;
            }
        } else if let Some(k) = self.key.as_mut() {
            if k.vehicle.is_empty() && !key.vehicle.is_empty() {
                k.vehicle = key.vehicle.clone();   // the car became known after the log started
            }
        }
        self.last_now = now;
        self.record(j, o, wall);
        if self.dirty && self.rivals_at.elapsed() >= RIVALS_EVERY {
            self.write_rivals(wall);
        }
        started
    }

    fn reset(&mut self) {
        self.own.clear();
        self.own_last = None;
        self.sess.clear();
        self.car.clear();
        self.pit_total = None;
        self.rivals.clear();
        self.sec_b = [Vec::new(), Vec::new()];
        self.cur_s.clear();
        self.seq = 0;
        self.dirty = false;
    }

    fn start(&mut self, key: &Key, now: f64, wall: i64) {
        if self.dirty {
            self.write_rivals(wall);
        }
        self.reset();
        let stamp = wall / 1000;
        let stem = format!("{stamp}_{}_s{}", safe(&key.track), key.kind);
        let dir = self.root.join(&stem);
        let _ = fs::create_dir_all(&dir);
        let head = json!({ "h": 1, "v": 1, "sid": stem, "track": key.track, "type": key.kind, "server": key.server,
                           "vehicle": key.vehicle, "start": wall, "et": r1(now), "app": crate::config::VERSION });
        let _ = fs::write(dir.join("own.jsonl"), format!("{head}\n"));
        self.dir = Some(dir);
        self.stem = Some(stem);
        self.key = Some(key.clone());
        self.track = key.track.clone();
        self.kind = key.kind;
        self.start_wall = wall;
        self.rivals_at = Instant::now();
        self.dirty = true;
    }

    /// After an app restart: the newest folder of this same session, if it was written to recently and its clock
    /// hasn't gone back. Its log is read back in, so the catch-up still covers the whole session.
    fn reopen(&mut self, key: &Key, now: f64, wall: i64) -> bool {
        let Ok(rd) = fs::read_dir(&self.root) else { return false };
        let mut dirs: Vec<(i64, PathBuf)> = rd.flatten().filter_map(|e| {
            let n = e.file_name().into_string().ok()?;
            let stamp: i64 = n.split('_').next()?.parse().ok()?;
            e.path().is_dir().then_some((stamp, e.path()))
        }).collect();
        dirs.sort_by_key(|d| std::cmp::Reverse(d.0));
        // v0.1.32: the newest folder of this session among the recent ones (was: only the newest folder, only at app start)
        let cur = self.dir.clone();
        let found = dirs.into_iter().take(30).filter(|(_, d)| Some(d) != cur.as_ref()).find_map(|(_, dir)| {
            let own = dir.join("own.jsonl");
            let fresh = fs::metadata(&own).and_then(|m| m.modified()).ok()
                .and_then(|t| SystemTime::now().duration_since(t).ok()).map_or(false, |d| d.as_secs() < REOPEN_SECS);
            if !fresh {
                return None;
            }
            let body = fs::read_to_string(&own).ok()?;
            let mut lines = body.lines();
            let head = lines.next().and_then(|l| serde_json::from_str::<Value>(l).ok())?;
            let hk = Key { track: text(&head["track"]), kind: int(&head["type"]), server: text(&head["server"]), vehicle: text(&head["vehicle"]) };
            if !hk.matches(key) {
                return None;
            }
            let entries: Vec<Value> = lines.filter_map(|l| serde_json::from_str::<Value>(l).ok()).collect();
            let last_e = entries.last().and_then(|x| x["e"].as_f64()).unwrap_or(head["et"].as_f64().unwrap_or(0.0));
            if now < last_e - BACK_SECS {
                return None;
            }
            let started_at = head["start"].as_i64();
            Some((dir, hk, entries, started_at))
        });
        let Some((dir, hk, entries, started_at)) = found else { return false };
        if self.dirty {
            self.write_rivals(wall);
        }
        let key = &Key { vehicle: if key.vehicle.is_empty() { hk.vehicle.clone() } else { key.vehicle.clone() }, ..key.clone() };
        self.reset();
        for x in entries {
            self.seq += 1;
            if let Some(g) = x["g"].as_array().and_then(|g| g.first()) {
                self.own_last = Car::merged(self.own_last.as_ref(), g);
            }
            if let Some(s) = x["s"].as_object() { for (k, v) in s { self.sess.insert(k.clone(), v.clone()); } }
            if let Some(c) = x["c"].as_object() { for (k, v) in c { self.car.insert(k.clone(), v.clone()); } }
            self.own.push((self.seq, x));
        }
        if let Some(r) = fs::read_to_string(dir.join("rivals.json")).ok().and_then(|b| serde_json::from_str::<Value>(&b).ok()) {
            for (i, sb) in self.sec_b.iter_mut().enumerate() {
                *sb = r["secB"][i].as_array().map(|a| a.iter().filter_map(|x| x.as_f64()).collect()).unwrap_or_default();
            }
            for c in r["cars"].as_array().cloned().unwrap_or_default() {
                let Some(base) = c["base"].as_array().and_then(|b| b.get(2)).and_then(|a| Car::merged(None, a)) else { continue };
                let mut rv = Rival { base: c["base"].clone(), last: base.clone(), ..Default::default() };
                self.seq += 1;
                for rec in c["recs"].as_array().cloned().unwrap_or_default() {
                    let Some(now_c) = rec.get(2).and_then(|a| Car::merged(Some(&rv.last), a)) else { continue };
                    self.seq += 1;
                    rv.take(self.seq, rec, now_c);
                }
                self.rivals.insert(base.id, rv);
            }
        }
        let stem = dir.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
        self.dir = Some(dir);
        self.stem = Some(stem);
        self.key = Some(key.clone());
        self.track = key.track.clone();
        self.kind = key.kind;
        self.start_wall = started_at.unwrap_or(wall);
        self.rivals_at = Instant::now();
        true
    }

    fn record(&mut self, j: &Value, o: &LMUObjectOut, wall: i64) {
        let w = wall - self.start_wall;
        let e = r1(j["session"]["now"].as_f64().unwrap_or(0.0));
        if let Some(t) = j["rest"]["pit"]["total"].as_f64() {
            if t > 0.0 { self.pit_total = Some(r1(t)) }
        }
        let mut line = Map::new();
        // the session: flags, rain, track temperature, start time
        let se = &j["session"];
        let mut s = Map::new();
        let put = |s: &mut Map<String, Value>, old: &Map<String, Value>, k: &str, v: Value, same: &dyn Fn(&Value, &Value) -> bool| {
            if !old.get(k).map_or(false, |o| same(o, &v)) { s.insert(k.to_string(), v); }
        };
        let eq = |a: &Value, b: &Value| a == b;
        put(&mut s, &self.sess, "yellow", se["yellow"].clone(), &eq);
        put(&mut s, &self.sess, "sectorFlags", se["sectorFlags"].clone(), &eq);
        put(&mut s, &self.sess, "start", json!(r1(se["start"].as_f64().unwrap_or(0.0))), &eq);
        let rain = se["rain"].as_f64().unwrap_or(0.0);
        put(&mut s, &self.sess, "rain", json!(rain), &|a, b| {
            let (a, b) = (a.as_f64().unwrap_or(0.0), b.as_f64().unwrap_or(0.0));
            (a > 0.05) == (b > 0.05) && (a - b).abs() < 0.01
        });
        put(&mut s, &self.sess, "track_temp", json!(r1(se["track_temp"].as_f64().unwrap_or(0.0))), &eq);
        if !s.is_empty() {
            for (k, v) in &s { self.sess.insert(k.clone(), v.clone()); }
            line.insert("s".into(), Value::Object(s));
        }
        // the driver's car: contact and settings (bias compared at 0.001, as float noise isn't a change)
        let ca = &j["car"];
        let mut c = Map::new();
        // v0.1.35: brake migration, anti-roll bars (with their max: 0 = not on this car) and regen too, so a reload's
        // Events have them (regen compared at 0.5 kW: the dashboard shows whole kW)
        for k in ["impactET", "impact", "tc", "tcCut", "tcSlip", "abs", "map", "mig", "migMax", "arbF", "arbFMax", "arbR", "arbRMax"] {
            put(&mut c, &self.car, k, ca[k].clone(), &eq);
        }
        put(&mut c, &self.car, "regen", ca["regen"].clone(), &|a, b| {
            (a.as_f64().unwrap_or(0.0) - b.as_f64().unwrap_or(0.0)).abs() < 0.5
        });
        put(&mut c, &self.car, "rearBias", ca["rearBias"].clone(), &|a, b| {
            (a.as_f64().unwrap_or(0.0) - b.as_f64().unwrap_or(0.0)).abs() < 0.001
        });
        if !c.is_empty() {
            for (k, v) in &c { self.car.insert(k.clone(), v.clone()); }
            line.insert("c".into(), Value::Object(c));
        }
        // the cars
        let dist: HashMap<i64, f64> = {
            let n = (o.scoring.scoringInfo.mNumVehicles.max(0) as usize).min(o.scoring.vehScoringInfo.len());
            o.scoring.vehScoringInfo[..n].iter().map(|v| (v.mID as i64, v.mLapDist)).collect()
        };
        for g in j["grid"].as_array().cloned().unwrap_or_default() {
            let now = Car::of(&g);
            // sector boundaries: where a car is when it completes sector 1 and 2 (not on the first sight of it)
            let (c1, c2) = (g["curS1"].as_f64().unwrap_or(0.0), g["curS2"].as_f64().unwrap_or(0.0));
            if let (Some(&(p1, p2)), Some(&d)) = (self.cur_s.get(&now.id), dist.get(&now.id)) {
                if c1 > 0.0 && p1 <= 0.0 && self.sec_b[0].len() < SEC_SAMPLES && d > 0.0 { self.sec_b[0].push(r1(d)); self.dirty = true; }
                if c2 > 0.0 && p2 <= 0.0 && self.sec_b[1].len() < SEC_SAMPLES && d > 0.0 { self.sec_b[1].push(r1(d)); self.dirty = true; }
            }
            self.cur_s.insert(now.id, (c1, c2));
            if now.player {
                let changed = self.own_last.as_ref().map_or(true, |p| now.event_differs(p) || p.id != now.id);
                if changed {
                    let extra = self.own_last.as_ref().map_or(true, |p| now.extra_differs(p) || p.id != now.id);
                    if self.own_last.as_ref().is_some_and(|p| p.stops != now.stops) {
                        if let Some(t) = self.pit_total { line.insert("pt".into(), json!(t)); }
                    }
                    line.insert("g".into(), json!([now.arr(extra)]));
                    self.own_last = Some(now);
                }
            } else if let Some(rv) = self.rivals.get_mut(&now.id) {
                if now.event_differs(&rv.last) {
                    let extra = now.extra_differs(&rv.last);
                    self.seq += 1;
                    rv.take(self.seq, json!([w, e, now.arr(extra)]), now);
                    self.dirty = true;
                }
            } else {
                self.seq += 1;
                self.rivals.insert(now.id, Rival { base: json!([w, e, now.arr(true)]), last: now, ..Default::default() });
                self.dirty = true;
            }
        }
        if !line.is_empty() {
            line.insert("w".into(), json!(w));
            line.insert("e".into(), json!(e));
            let v = Value::Object(line);
            if let Some(dir) = &self.dir {
                if let Ok(mut f) = fs::OpenOptions::new().append(true).create(true).open(dir.join("own.jsonl")) {
                    let _ = writeln!(f, "{v}");
                }
            }
            self.seq += 1;
            self.own.push((self.seq, v));
        }
    }

    fn rivals_json(&self, wall: i64) -> Value {
        let mut ids: Vec<&i64> = self.rivals.keys().collect();
        ids.sort();
        let cars: Vec<Value> = ids.iter().map(|id| {
            let r = &self.rivals[id];
            json!({ "base": r.base, "recs": r.kept().into_iter().map(|x| x.1).collect::<Vec<_>>() })
        }).collect();
        json!({ "v": 1, "sid": self.stem, "w": wall - self.start_wall, "secB": self.sec_b, "cars": cars })
    }

    /// Rewrites rivals.json: a temporary file first, then swapped in, so it's never half-written.
    pub fn write_rivals(&mut self, wall: i64) {
        self.rivals_at = Instant::now();
        self.dirty = false;
        let Some(dir) = &self.dir else { return };
        let tmp = dir.join("rivals.json.tmp");
        if fs::write(&tmp, self.rivals_json(wall).to_string()).is_ok() {
            let _ = fs::rename(&tmp, dir.join("rivals.json"));
        }
    }

    /// The catch-up for a dashboard that just connected: the session's log in time order, in parts of ~16 KB.
    pub fn parts(&self) -> Vec<String> {
        let Some(stem) = &self.stem else { return Vec::new() };
        let mut steps: Vec<(i64, u64, Value)> = self.own.iter().map(|(q, v)| (v["w"].as_i64().unwrap_or(0), *q, v.clone())).collect();
        for r in self.rivals.values() {
            steps.push((r.base[0].as_i64().unwrap_or(0), 0, r.base.clone()));
            for (q, v) in r.kept() {
                steps.push((v[0].as_i64().unwrap_or(0), q, v));
            }
        }
        steps.sort_by_key(|s| (s.0, s.1));
        let mut chunks: Vec<Vec<Value>> = vec![Vec::new()];
        let mut size = 0;
        for (_, _, v) in steps {
            let n = v.to_string().len() + 1;
            if size + n > PART_BYTES && !chunks.last().unwrap().is_empty() {
                chunks.push(Vec::new());
                size = 0;
            }
            size += n;
            chunks.last_mut().unwrap().push(v);
        }
        let of = chunks.len();
        chunks.into_iter().enumerate().map(|(i, steps)| {
            let mut m = json!({ "t": "hist", "v": 1, "sid": stem, "part": i, "of": of, "steps": steps });
            if i == 0 {
                m["track"] = json!(self.track);
                m["type"] = json!(self.kind);
                m["start"] = json!(self.start_wall);
                m["secB"] = json!(self.sec_b);
            }
            m.to_string()
        }).chain(self.track_msg.clone()).collect()
    }

    /// Bytes of the session's files so far (own log, rivals).
    pub fn sizes(&self) -> (u64, u64) {
        let Some(d) = &self.dir else { return (0, 0) };
        let s = |p: &Path| fs::metadata(p).map(|m| m.len()).unwrap_or(0);
        (s(&d.join("own.jsonl")), s(&d.join("rivals.json")))
    }
}

/// Deletes session folders not written to for `days` days.
pub fn cleanup(root: &Path, days: u64) {
    let Ok(rd) = fs::read_dir(root) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if !p.is_dir() || !name.split('_').next().is_some_and(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit())) {
            continue;
        }
        // the log files' own times (a folder's time isn't reliable everywhere); the folder's only if it has neither
        let files = [p.join("own.jsonl"), p.join("rivals.json")];
        let newest = files.iter().filter_map(|f| fs::metadata(f).and_then(|m| m.modified()).ok()).max()
            .or_else(|| fs::metadata(&p).and_then(|m| m.modified()).ok());
        if newest.and_then(|t| SystemTime::now().duration_since(t).ok()).is_some_and(|d| d.as_secs() > days * 86400) {
            let _ = fs::remove_dir_all(&p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::{FakeSource, Source};

    fn tmp(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("arion-jr-{n}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }
    fn slow(o: &LMUObjectOut) -> Value {
        crate::protocol::slow_json_with(o, &json!({})).unwrap()
    }
    /// Runs the fake source with laps forced: every car completes a lap every `per` steps of 0.5 s.
    fn drive(j: &mut Journal, f: &mut FakeSource, steps: usize, per: usize, et0: f64, wall0: i64) -> Vec<bool> {
        let mut out = Vec::new();
        for k in 0..steps {
            let mut o = f.read().unwrap();
            let lap = (k / per) as i32;
            o.scoring.scoringInfo.mCurrentET = et0 + k as f64 * 0.5;
            for i in 0..8 {
                o.scoring.vehScoringInfo[i].mTotalLaps = lap as i16;
                o.scoring.vehScoringInfo[i].mLastLapTime = 100.0 + (lap % 7) as f64 - i as f64 * 0.1;
                o.scoring.vehScoringInfo[i].mLastSector1 = 30.0 + (lap % 5) as f64 * 0.1;
                o.scoring.vehScoringInfo[i].mLastSector2 = 65.0 + (lap % 3) as f64 * 0.1;
                o.scoring.vehScoringInfo[i].mCountLapFlag = 2;
            }
            out.push(j.observe_at(&slow(&o), &o, wall0 + k as i64 * 500));
        }
        out
    }

    #[test]
    fn keeps_full_own_log_and_ten_rival_laps() {
        let root = tmp("keep");
        let mut j = Journal::new(root.clone());
        let mut f = FakeSource::new();
        let st = drive(&mut j, &mut f, 30 * 20, 20, 10.0, 1_000_000);
        assert!(st[0] && !st[1..].iter().any(|x| *x), "one session");
        j.write_rivals(1_000_000 + 600 * 500);
        let dir = root.join(j.stem().unwrap());
        let own = fs::read_to_string(dir.join("own.jsonl")).unwrap();
        let lines: Vec<Value> = own.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(lines[0]["h"], 1);
        let own_laps: Vec<i64> = lines.iter().filter_map(|l| l["g"][0][1].as_i64()).collect();
        assert_eq!(own_laps.first(), Some(&0), "the first own entry");
        assert!((1..30).all(|l| own_laps.contains(&l)), "every own lap is in the log: {own_laps:?}");
        let r: Value = serde_json::from_str(&fs::read_to_string(dir.join("rivals.json")).unwrap()).unwrap();
        let cars = r["cars"].as_array().unwrap();
        assert_eq!(cars.len(), 7, "the seven other cars");
        for c in cars {
            let laps: Vec<i64> = c["recs"].as_array().unwrap().iter().map(|x| x[2][1].as_i64().unwrap()).collect();
            assert!((20..30).all(|l| laps.contains(&l)), "latest 10 laps kept: {laps:?}");
            // best lap: last time 100 + (lap%7) - …, smallest at lap%7==0, first at lap 7
            assert!(laps.contains(&7), "the best lap kept: {laps:?}");
            assert!(laps.len() <= 14, "not every lap: {laps:?}");
            assert_eq!(c["base"][2].as_array().unwrap().len(), 11, "the first entry has the extra fields");
        }
        assert!(!dir.join("rivals.json.tmp").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn new_session_on_restart_clock_or_track_and_reopens_after_app_restart() {
        let root = tmp("sess");
        let mut j = Journal::new(root.clone());
        let mut f = FakeSource::new();
        drive(&mut j, &mut f, 40, 20, 100.0, 2_000_000_000);
        let a = j.stem().unwrap().to_string();
        // the app restarts during the same session: same folder, log read back
        let n_own = j.own.len();
        let mut k = Journal::new(root.clone());
        let st = drive(&mut k, &mut f, 10, 20, 125.0, 2_000_030_000);
        assert!(st[0], "reopening counts as a start (fresh catch-up)");
        assert_eq!(k.stem().unwrap(), a, "same session folder");
        assert!(k.own.len() >= n_own, "earlier own entries read back");
        assert_eq!(k.rivals.len(), 7);
        // the session clock goes back (a restart): new folder
        let st = drive(&mut k, &mut f, 2, 20, 10.0, 2_000_100_000);
        assert!(st[0]);
        let b = k.stem().unwrap().to_string();
        assert_ne!(a, b);
        // another track: new folder
        let mut o = f.read().unwrap();
        o.scoring.scoringInfo.mTrackName = [0; 64];
        o.scoring.scoringInfo.mTrackName[..4].copy_from_slice(b"Spa\0");
        o.scoring.scoringInfo.mCurrentET = 20.0;
        assert!(k.observe_at(&slow(&o), &o, 2_000_200_000));
        assert!(k.stem().unwrap().contains("Spa") && k.stem().unwrap() != b);
        let _ = fs::remove_dir_all(&root);
    }

    /// v0.1.32: drives with the own car hidden (garage, menus, spectating) or renamed, from step `from` on.
    fn drive_with(j: &mut Journal, f: &mut FakeSource, steps: usize, et0: f64, wall0: i64, player: bool, car: Option<&str>) -> Vec<bool> {
        let mut out = Vec::new();
        for k in 0..steps {
            let mut o = f.read().unwrap();
            o.scoring.scoringInfo.mCurrentET = et0 + k as f64 * 0.5;
            for i in 0..8 {
                o.scoring.vehScoringInfo[i].mTotalLaps = (k / 20) as i16;
                if !player { o.scoring.vehScoringInfo[i].mIsPlayer = 0; }
                if let (Some(c), 3) = (car, i) {
                    o.scoring.vehScoringInfo[i].mVehicleName = [0; 64];
                    o.scoring.vehScoringInfo[i].mVehicleName[..c.len()].copy_from_slice(c.as_bytes());
                }
            }
            out.push(j.observe_at(&slow(&o), &o, wall0 + k as i64 * 500));
        }
        out
    }

    #[test]
    fn garage_menus_and_spectating_are_not_a_new_session() {
        let root = tmp("garage");
        let mut j = Journal::new(root.clone());
        let mut f = FakeSource::new();
        let st = drive_with(&mut j, &mut f, 40, 100.0, 4_000_000_000, true, None);
        assert!(st[0] && !st[1..].iter().any(|x| *x), "one session while driving");
        let a = j.stem().unwrap().to_string();
        let n = j.own.len();
        // out of the car (no own car listed): same session, nothing restarts
        let st = drive_with(&mut j, &mut f, 30, 120.0, 4_000_020_000, false, None);
        assert!(!st.iter().any(|x| *x), "garage/menus: no restart");
        assert_eq!(j.stem().unwrap(), a);
        // back in the car: still the same session, log kept
        let st = drive_with(&mut j, &mut f, 30, 135.0, 4_000_035_000, true, None);
        assert!(!st.iter().any(|x| *x), "back in the car: no restart");
        assert_eq!(j.stem().unwrap(), a);
        assert!(j.own.len() >= n, "the own log was kept");
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1, "one folder only");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_log_started_without_a_car_takes_the_car_later() {
        let root = tmp("nocar");
        let mut j = Journal::new(root.clone());
        let mut f = FakeSource::new();
        let st = drive_with(&mut j, &mut f, 10, 100.0, 4_100_000_000, false, None);
        assert!(st[0], "the log starts while spectating");
        let a = j.stem().unwrap().to_string();
        let st = drive_with(&mut j, &mut f, 10, 105.0, 4_100_005_000, true, None);
        assert!(!st.iter().any(|x| *x), "getting into the car is no restart");
        assert_eq!(j.stem().unwrap(), a);
        assert_eq!(j.key.as_ref().unwrap().vehicle, "Car #13", "the car is now known");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_real_car_change_starts_over_and_coming_back_reopens() {
        let root = tmp("carchg");
        let mut j = Journal::new(root.clone());
        let mut f = FakeSource::new();
        drive_with(&mut j, &mut f, 20, 100.0, 4_200_000_000, true, None);
        let a = j.stem().unwrap().to_string();
        let st = drive_with(&mut j, &mut f, 10, 110.0, 4_200_010_000, true, Some("Ferrari 296 LMGT3 #55"));
        assert!(st[0], "another car: a new log");
        let b = j.stem().unwrap().to_string();
        assert_ne!(a, b);
        let st = drive_with(&mut j, &mut f, 10, 115.0, 4_200_015_000, true, None);
        assert!(st[0], "back to the first car: a fresh catch-up…");
        assert_eq!(j.stem().unwrap(), a, "…from the first car's log, reopened");
        // a restart (clock back) is always a new log, even for the same key
        let st = drive_with(&mut j, &mut f, 4, 10.0, 4_200_100_000, true, None);
        assert!(st[0]);
        assert!(j.stem().unwrap() != a && j.stem().unwrap() != b, "restart: a new folder");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn catch_up_parts_cover_everything_in_order() {
        let root = tmp("parts");
        let mut j = Journal::new(root.clone());
        let mut f = FakeSource::new();
        drive(&mut j, &mut f, 1600, 2, 0.0, 3_000_000);
        let p = j.parts();
        assert!(p.len() > 1, "split into parts");
        let mut n = 0;
        let mut last_w = i64::MIN;
        for (i, s) in p.iter().enumerate() {
            assert!(s.len() <= PART_BYTES + 400, "part {i} is {} bytes", s.len());
            let m: Value = serde_json::from_str(s).unwrap();
            assert_eq!((m["t"].as_str(), m["part"].as_u64(), m["of"].as_u64()), (Some("hist"), Some(i as u64), Some(p.len() as u64)));
            assert_eq!(i == 0, m.get("start").is_some());
            for st in m["steps"].as_array().unwrap() {
                let w = if st.is_array() { st[0].as_i64().unwrap() } else { st["w"].as_i64().unwrap() };
                assert!(w >= last_w, "time order");
                last_w = w;
                n += 1;
            }
        }
        assert!(n > 100);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn old_folders_are_deleted() {
        let root = tmp("clean");
        let old = root.join("1000_Old_s10");
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("own.jsonl"), "{}\n").unwrap();
        let t = SystemTime::now() - Duration::from_secs(31 * 86400);
        // only files are back-dated: Windows (where the release is built and tested) can't open a folder as a file
        fs::File::options().write(true).open(old.join("own.jsonl")).unwrap().set_modified(t).unwrap();
        let keep = root.join("2000_New_s10");
        fs::create_dir_all(&keep).unwrap();
        fs::write(keep.join("own.jsonl"), "{}\n").unwrap();
        let other = root.join("notes");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("own.jsonl"), "{}\n").unwrap();
        fs::File::options().write(true).open(other.join("own.jsonl")).unwrap().set_modified(t).unwrap();
        cleanup(&root, 30);
        assert!(!old.exists() && keep.exists() && other.exists(), "old session gone, new one and a non-session folder kept");
        let _ = fs::remove_dir_all(&root);
    }
}
