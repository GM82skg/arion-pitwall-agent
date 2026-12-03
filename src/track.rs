//! v0.1.36 (TinyPedal as baseline): the track map from one clean lap of the driver's own car, saved per track.
//!
//! As TinyPedal does it: one lap, from the line to the line, with no pit visit, no jump (over 100 m between two
//! readings) and not invalidated by LMU, gives the track's outline (a point every 5 m: x, z, distance, height). It is
//! saved in the app's folder (`tracks`, one file per track and lap length) and from then on every page gets the whole
//! map as soon as it connects, before anyone has driven a metre.
//!
//! The sector lines: LMU gives the time into the lap at which the car finished sector 1 and 2 (`mCurSector1`,
//! `mCurSector2`, from the lap's start `mLapStartET`). The recorder finds where the car was at exactly those times, so the
//! lines sit where LMU measures them (and LMU's own numbering of sectors, `mSector` 0 = S3, doesn't matter).
//!
//! Also here: `FlagLog`, which notes in `flags.log` each local yellow with the cars that are slow (under 8 m/s, not in
//! the pits, TinyPedal's rule) and the sector they are in, so the order of LMU's three sector flags can be confirmed.

use std::io::Write;
use std::path::PathBuf;

use serde_json::{json, Value};

use crate::lmu::layout::LMUObjectOut;
use crate::protocol::{self, cstr};

fn cp<T: Copy>(x: T) -> T {
    x
}

/// Points sent to the dashboard: at most this many (Le Mans 13.6 km → one every ~9 m), so the message stays small.
const SEND_MAX: usize = 1500;
const STEP_M: f64 = 5.0;
const LOG_MAX: u64 = 1 << 20;

/// A recorded track: the outline (x, z, distance into the lap, height) and the two sector lines' distances.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackMap {
    pub track: String,
    pub len: f64,
    pub pts: Vec<[f64; 4]>,
    pub sectors: [f64; 2],
    pub recorded: i64,
}

impl TrackMap {
    pub fn to_file_json(&self) -> Value {
        json!({ "v": 1, "track": self.track, "len": self.len, "recorded": self.recorded, "sectors": self.sectors,
                "pts": self.pts.iter().map(|p| [r1(p[0]), r1(p[1]), r1(p[2]), r1(p[3])]).collect::<Vec<_>>() })
    }
    pub fn from_file_json(v: &Value) -> Option<Self> {
        if v["v"].as_i64() != Some(1) { return None }
        let pts: Vec<[f64; 4]> = v["pts"].as_array()?.iter().filter_map(|p| {
            let a = p.as_array()?;
            Some([a.first()?.as_f64()?, a.get(1)?.as_f64()?, a.get(2)?.as_f64()?, a.get(3)?.as_f64()?])
        }).collect();
        let s = v["sectors"].as_array()?;
        let m = TrackMap { track: v["track"].as_str()?.to_string(), len: v["len"].as_f64()?, pts,
            sectors: [s.first()?.as_f64()?, s.get(1)?.as_f64()?], recorded: v["recorded"].as_i64().unwrap_or(0) };
        m.ok().then_some(m)
    }
    /// sane: enough points, distances rising, sectors inside the lap and in order
    pub fn ok(&self) -> bool {
        self.len > 100.0 && self.pts.len() >= 20 && self.pts.windows(2).all(|w| w[1][2] >= w[0][2])
            && self.sectors[0] > 0.0 && self.sectors[1] > self.sectors[0] && self.sectors[1] < self.len
    }
    /// The message for the dashboards (`"t": "track"`): at most SEND_MAX points, in metres.
    pub fn message(&self) -> Value {
        let step = (self.len / SEND_MAX as f64).max(STEP_M);
        let mut out = vec![];
        let mut next = 0.0;
        for p in &self.pts {
            if p[2] + 1e-6 >= next {
                out.push([p[0].round(), p[1].round(), p[2].round(), r1(p[3])]);
                while next <= p[2] + 1e-6 { next += step }
            }
        }
        json!({ "t": "track", "v": 1, "track": self.track, "len": self.len.round(), "sectors": [self.sectors[0].round(), self.sectors[1].round()], "pts": out })
    }
}

fn r1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

/// File name: the track's name (letters and digits) and its lap length in metres, so two layouts never share a file.
pub fn file_name(track: &str, len: f64) -> String {
    format!("{}_{}.json", crate::journal::safe(track), len.round() as i64)
}

#[derive(Default)]
struct LapBuf {
    start: f64,
    /// (time into the lap, x, z, height, LMU's distance into the lap)
    pts: Vec<(f64, f64, f64, f64, f64)>,
    bad: bool,
    s1: f64,
    s2: f64,
}

/// Watches the driver's own car; records the first clean lap of a track that has no map yet.
pub struct TrackRecorder {
    dir: Option<PathBuf>,
    track: String,
    len: f64,
    pub map: Option<TrackMap>,
    /// changes whenever `map` changes (the session sends the new map to every page)
    pub rev: u32,
    buf: Option<LapBuf>,
    last_et: f64,
}

impl TrackRecorder {
    /// `dir`: where the maps are kept (None: only in memory, for tests).
    pub fn new(dir: Option<PathBuf>) -> Self {
        TrackRecorder { dir, track: String::new(), len: 0.0, map: None, rev: 0, buf: None, last_et: f64::NAN }
    }

    fn path(&self) -> Option<PathBuf> {
        self.dir.as_ref().map(|d| d.join(file_name(&self.track, self.len)))
    }

    fn load(&mut self) {
        let m = self.path().and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|v| TrackMap::from_file_json(&v));
        self.map = m.filter(|m| m.track == self.track);
        self.rev = self.rev.wrapping_add(1);
    }

    fn save(&self, m: &TrackMap) {
        let Some(p) = self.path() else { return };
        if let Some(d) = p.parent() { let _ = std::fs::create_dir_all(d); }
        let tmp = p.with_extension("tmp");
        if std::fs::write(&tmp, m.to_file_json().to_string()).is_ok() { let _ = std::fs::rename(&tmp, &p); }
    }

    /// The newest data from LMU.
    pub fn observe(&mut self, o: &LMUObjectOut) {
        let si = cp(o.scoring.scoringInfo);
        let (track, len) = (cstr(&cp(si.mTrackName)), cp(si.mLapDist));
        if track.is_empty() || len < 100.0 { return }
        if track != self.track || (len - self.len).abs() > 1.0 {
            self.track = track;
            self.len = len;
            self.buf = None;
            self.load();
        }
        if self.map.is_some() { return }
        let Some((_, v)) = protocol::player(o) else { return };
        let n = (cp(si.mNumVehicles).max(0) as usize).min(o.scoring.vehScoringInfo.len());
        let Some(s) = o.scoring.vehScoringInfo[..n].iter().copied().find(|c| cp(c.mID) == cp(v.mID)) else { return };
        let et = cp(v.mElapsedTime);
        if et == self.last_et { return }
        self.last_et = et;
        let start = cp(v.mLapStartET);
        // a new lap: the previous one is finished (its end = this start)
        if self.buf.as_ref().map_or(true, |b| (b.start - start).abs() > 1e-6) {
            if let Some(b) = self.buf.take() {
                if start > b.start {
                    if let Some(m) = self.finish(b, start) {
                        self.save(&m);
                        self.map = Some(m);
                        self.rev = self.rev.wrapping_add(1);
                        return;
                    }
                }
            }
            // the first lap seen may have started before the app did: only laps whose start we saw count
            let seen_start = et - start < 1.0;
            self.buf = Some(LapBuf { start, bad: !seen_start, ..Default::default() });
        }
        let b = self.buf.as_mut().unwrap();
        if b.bad { return }
        let p = v.mPos;
        let (x, y, z) = (cp(p.x), cp(p.y), cp(p.z));
        if cp(s.mInPits) != 0 || cp(v.mLapInvalidated) != 0 { b.bad = true; return }
        if let Some(&(_, lx, lz, _, _)) = b.pts.last() {
            if ((x - lx).powi(2) + (z - lz).powi(2)).sqrt() > 100.0 { b.bad = true; return }
        }
        b.pts.push((et - start, x, z, y, cp(s.mLapDist)));
        let (c1, c2) = (cp(s.mCurSector1), cp(s.mCurSector2));
        if c1 > 0.0 { b.s1 = c1 }
        if c2 > 0.0 { b.s2 = c2 }
    }

    /// A finished lap → a map, if it was clean and covers the whole lap.
    ///
    /// Distances are LMU's own (`mLapDist`, the same scale as every car's position and the sector lines). LMU updates
    /// it ~5 times a second; between two updates the path driven (from the 50 Hz positions) fills in.
    fn finish(&self, b: LapBuf, end: f64) -> Option<TrackMap> {
        let lap = end - b.start;
        if b.bad || b.pts.len() < 50 || !(b.s1 > 0.0 && b.s2 > b.s1 && b.s2 < lap) { return None }
        let n = b.pts.len();
        let mut cum = vec![0.0f64; n];
        for i in 1..n {
            let (a, c) = (b.pts[i - 1], b.pts[i]);
            cum[i] = cum[i - 1] + ((c.1 - a.1).powi(2) + (c.2 - a.2).powi(2)).sqrt();
        }
        // anchors: each fresh LMU distance, rising (just after the line LMU may still show the previous lap's end)
        let mut anchors: Vec<(f64, f64)> = vec![];
        for i in 0..n {
            let d = b.pts[i].4;
            let fresh = i == 0 || d != b.pts[i - 1].4;
            if !fresh || d < 0.0 || d > self.len + 1.0 { continue }
            if anchors.last().map_or(true, |&(_, ld)| d > ld) {
                if anchors.is_empty() && d > self.len / 2.0 { continue }
                anchors.push((cum[i], d));
            }
        }
        // a whole lap: LMU's distance from near the line to near the line, and the path roughly as long as the lap
        let (Some(&(c0, d0)), Some(&(c1, d1))) = (anchors.first(), anchors.last()) else { return None };
        if anchors.len() < 20 || d0 > 200.0 || d1 < self.len - 200.0 { return None }
        let ratio = (c1 - c0) / (d1 - d0);
        if !(0.8..=1.25).contains(&ratio) { return None }
        let lmu_d = |c: f64| -> f64 {
            let d = if c <= c0 { d0 - (c0 - c) } else if c >= c1 { d1 + (c - c1) } else {
                let k = anchors.partition_point(|a| a.0 <= c);
                let (a, z) = (anchors[k - 1], anchors[k]);
                a.1 + (z.1 - a.1) * (c - a.0) / (z.0 - a.0)
            };
            d.clamp(0.0, self.len)
        };
        let sd: Vec<f64> = cum.iter().map(|&c| lmu_d(c)).collect();
        // where the car was at a given time into the lap
        let s_at = |t: f64| -> Option<f64> {
            let i = b.pts.iter().position(|p| p.0 >= t)?;
            if i == 0 { return Some(sd[0]) }
            let (a, c) = (b.pts[i - 1].0, b.pts[i].0);
            let w = if c > a { (t - a) / (c - a) } else { 0.0 };
            Some(sd[i - 1] + (sd[i] - sd[i - 1]) * w)
        };
        let sectors = [s_at(b.s1)?, s_at(b.s2)?];
        // one point every 5 m of LMU's distance
        let mut pts = vec![];
        let mut next = 0.0;
        for i in 0..n {
            if sd[i] + 1e-9 >= next {
                let p = b.pts[i];
                pts.push([p.1, p.2, sd[i], p.3]);
                while next <= sd[i] + 1e-9 { next += STEP_M }
            }
        }
        let recorded = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        let m = TrackMap { track: self.track.clone(), len: self.len, pts, sectors, recorded };
        m.ok().then_some(m)
    }

    /// The message for the dashboards, when there is a map for this track.
    pub fn message(&self) -> Option<String> {
        self.map.as_ref().map(|m| m.message().to_string())
    }
}

/// `flags.log`: each time a sector flag turns yellow, the three flags as LMU sends them and every slow car (under 8 m/s,
/// not in the pits) with its distance into the lap and, when the track's map is known, the sector it is in. With one
/// slow car, the flag that is on tells which of LMU's three values belongs to which sector. No driver names.
pub struct FlagLog {
    path: Option<PathBuf>,
    last: [u8; 3],
    session: Option<(i32, f64)>,
    pub lines: Vec<String>,
}

impl FlagLog {
    pub fn new(path: Option<PathBuf>) -> Self {
        FlagLog { path, last: [11; 3], session: None, lines: vec![] }
    }

    pub fn observe(&mut self, o: &LMUObjectOut, map: Option<&TrackMap>) {
        let si = cp(o.scoring.scoringInfo);
        let (sess, et) = (cp(si.mSession), cp(si.mCurrentET));
        if let Some((s, t)) = self.session { if s != sess || et + 1.0 < t { self.last = [11; 3] } }
        self.session = Some((sess, et));
        let f = cp(si.mSectorFlag);
        let rose: Vec<usize> = (0..3).filter(|&i| f[i] == 1 && self.last[i] != 1).collect();
        self.last = f;
        if rose.is_empty() { return }
        let n = (cp(si.mNumVehicles).max(0) as usize).min(o.scoring.vehScoringInfo.len());
        let slots = protocol::telemetry_by_id(o);
        let mut slow = vec![];
        for c in &o.scoring.vehScoringInfo[..n] {
            if cp(c.mInPits) != 0 || cp(c.mInGarageStall) != 0 { continue }
            let speed = match slots.get(&cp(c.mID)) {
                Some(&i) => { let lv = o.telemetry.telemInfo[i].mLocalVel; (lv.x * lv.x + lv.y * lv.y + lv.z * lv.z).sqrt() }
                None => { let lv = c.mLocalVel; (lv.x * lv.x + lv.y * lv.y + lv.z * lv.z).sqrt() }
            };
            if speed < 8.0 {
                let d = cp(c.mLapDist);
                let sector = map.map(|m| if d < m.sectors[0] { 1 } else if d < m.sectors[1] { 2 } else { 3 });
                slow.push(json!({ "id": cp(c.mID), "dist": d.round(), "speed": r1(speed), "sector": sector }));
            }
        }
        let line = json!({ "et": r1(et), "session": sess, "flags": f, "new": rose, "slow": slow,
            "sectors": map.map(|m| json!([m.sectors[0].round(), m.sectors[1].round(), m.len.round()])) }).to_string();
        self.write(&line);
        self.lines.push(line);
        if self.lines.len() > 50 { self.lines.remove(0); }
    }

    fn write(&self, line: &str) {
        let Some(p) = &self.path else { return };
        if std::fs::metadata(p).map(|m| m.len()).unwrap_or(0) > LOG_MAX { return }
        if let Some(d) = p.parent() { let _ = std::fs::create_dir_all(d); }
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) { let _ = writeln!(f, "{line}"); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::{FakeSource, FAKE_LAP};

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("arion-track-test-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn records_one_clean_lap_with_exact_sector_lines_and_keeps_it() {
        let dir = tmp("rec");
        let mut f = FakeSource::new();
        let mut r = TrackRecorder::new(Some(dir.clone()));
        let rev0 = r.rev;
        // LMU's rate: 50 readings a second, for 3 minutes (the fake car laps in ~45 s)
        for _ in 0..(180 * 50) { let o = f.step(0.02); r.observe(&o); if r.map.is_some() { break } }
        let m = r.map.clone().expect("a map after a clean lap");
        assert_ne!(r.rev, rev0);
        assert_eq!(m.track, "Test Ring");
        assert_eq!(m.len, FAKE_LAP);
        // the fake track's sector lines are at a third and two thirds of the lap; LMU's times put them within ~3 m
        assert!((m.sectors[0] - FAKE_LAP / 3.0).abs() < 4.0, "S1 line at {}", m.sectors[0]);
        assert!((m.sectors[1] - FAKE_LAP * 2.0 / 3.0).abs() < 4.0, "S2 line at {}", m.sectors[1]);
        // a point every 5 m, on the fake oval
        assert!(m.pts.len() > 300 && m.pts.len() < 330, "{} points", m.pts.len());
        for p in &m.pts {
            let (x, z) = crate::source::fake_pos(p[2]);
            assert!(((p[0] - x).powi(2) + (p[1] - z).powi(2)).sqrt() < 6.0, "point at {} m is off the track", p[2]);
        }
        // saved; a new recorder (the app restarted) loads it straight away
        let file = dir.join(file_name("Test Ring", FAKE_LAP));
        assert!(file.exists());
        let mut r2 = TrackRecorder::new(Some(dir.clone()));
        let o = FakeSource::new().step(0.02);
        r2.observe(&o);
        assert_eq!(r2.map.as_ref().map(|m| m.sectors), Some(m.sectors), "loaded from the file");
        // the message: small, with the sector lines
        let msg: Value = serde_json::from_str(&r2.message().unwrap()).unwrap();
        assert_eq!(msg["t"], "track");
        assert_eq!(msg["sectors"][0].as_f64(), Some(m.sectors[0].round()));
        assert!(r2.message().unwrap().len() < 16000);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_pit_lap_a_jump_or_an_invalid_lap_is_not_used() {
        // the first lap the app sees started before it: not used; the next laps here are each spoiled once
        for spoil in ["none", "pits", "jump", "invalid"] {
            let mut f = FakeSource::new();
            let mut r = TrackRecorder::new(None);
            let mut first_lap_done = false;
            let mut spoiled = false;
            for i in 0..(70 * 50) {
                let mut o = f.step(0.02);
                let (k, _) = protocol::player(&o).unwrap();
                let lap = { o.telemetry.telemInfo[k].mLapNumber };
                if lap >= 1 { first_lap_done = true }
                if spoil != "none" && first_lap_done && !spoiled && i % 97 == 0 {
                    match spoil {
                        "pits" => { let id = { o.telemetry.telemInfo[k].mID }; let s = o.scoring.vehScoringInfo.iter_mut().find(|c| { c.mID } == id).unwrap(); s.mInPits = 1 }
                        "jump" => { o.telemetry.telemInfo[k].mPos.x += 500.0 }
                        _ => { o.telemetry.telemInfo[k].mLapInvalidated = 1 }
                    }
                    spoiled = true;
                }
                r.observe(&o);
            }
            // ~70 s: lap 1 (the first whole lap) is done; spoiled once → no map, untouched → a map (the control)
            if spoil == "none" { assert!(r.map.is_some(), "control: the same lap unspoiled gives a map") }
            else { assert!(r.map.is_none(), "{spoil}: a spoiled lap must not become the map") }
        }
    }

    #[test]
    fn file_round_trip_and_bad_files() {
        let m = TrackMap { track: "X".into(), len: 1000.0, pts: (0..200).map(|i| [i as f64, 0.0, i as f64 * 5.0, 1.0]).collect(), sectors: [300.0, 600.0], recorded: 1 };
        assert_eq!(TrackMap::from_file_json(&m.to_file_json()), Some(m.clone()));
        let mut bad = m.to_file_json();
        bad["sectors"] = json!([600.0, 300.0]);
        assert_eq!(TrackMap::from_file_json(&bad), None, "sectors out of order");
        assert_eq!(TrackMap::from_file_json(&json!({"v": 2})), None);
        assert_eq!(file_name("Circuit de la Sarthe", 13626.4), "Circuit-de-la-Sarthe_13626.json");
    }

    #[test]
    fn fake_race_stopped_car_raises_its_sector_flag_and_is_logged() {
        let mut f = FakeSource::new();
        f.pens = true;
        let mut r = TrackRecorder::new(None);
        let mut log = FlagLog::new(None);
        for _ in 0..(210 * 10) { let o = f.step(0.1); r.observe(&o); log.observe(&o, r.map.as_ref()) }
        let m = r.map.as_ref().expect("map recorded in 3.5 minutes");
        assert_eq!(log.lines.len(), 1, "one local yellow so far: {:?}", log.lines);
        let l: Value = serde_json::from_str(&log.lines[0]).unwrap();
        let slow = l["slow"].as_array().unwrap();
        assert_eq!(slow.len(), 1, "only car 8 is slow: {slow:?}");
        assert_eq!(slow[0]["id"], 8);
        // the fake raises flag value k for sector k+1, so the log's sector and the raised value agree
        let k = l["new"][0].as_u64().unwrap();
        assert_eq!(slow[0]["sector"].as_u64(), Some(k + 1), "flag value {k}, car in sector {}", slow[0]["sector"]);
        assert!(m.sectors[0] > 500.0);
    }
    #[test]
    fn flag_log_names_the_slow_cars_sector() {
        let mut f = FakeSource::new();
        let mut o = f.step(0.5);
        let map = TrackMap { track: "Test Ring".into(), len: FAKE_LAP, pts: (0..320).map(|i| [0.0, 0.0, i as f64 * 5.0, 0.0]).collect(), sectors: [533.0, 1067.0], recorded: 0 };
        let mut log = FlagLog::new(None);
        log.observe(&o, Some(&map));
        assert!(log.lines.is_empty(), "no yellow, no line");
        // car 2 stops at 700 m (sector 2); LMU raises the second flag value
        let k = o.telemetry.telemInfo.iter().position(|t| { t.mID } == 2).unwrap();
        o.telemetry.telemInfo[k].mLocalVel.z = -1.0;
        let s = o.scoring.vehScoringInfo.iter_mut().find(|c| { c.mID } == 2).unwrap();
        s.mLapDist = 700.0;
        o.scoring.scoringInfo.mSectorFlag = [11, 1, 11];
        log.observe(&o, Some(&map));
        assert_eq!(log.lines.len(), 1);
        let l: Value = serde_json::from_str(&log.lines[0]).unwrap();
        assert_eq!(l["new"], json!([1]));
        assert_eq!(l["slow"][0]["id"], 2);
        assert_eq!(l["slow"][0]["sector"], 2);
        log.observe(&o, Some(&map));
        assert_eq!(log.lines.len(), 1, "the same yellow is noted once");
    }
}
