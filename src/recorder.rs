//! Lap recording on the driver's PC, at LMU's own rate (~50–65 Hz), for lap comparisons.
//!  · every lap of the driver's own car
//!  · the best lap so far of every other car in the same class (overwritten when it improves)
//! Files stay on this PC (…/ARION Pit Wall/laps/<session>/). Nothing is uploaded here.
//! v0.1.29: <session> is the session log's folder name (see journal.rs), so laps and log pair up; a new session there
//! (other track, session type, server or own car, or a restart) starts a new lap folder here too.
//!
//! v0.1.30: cleanup (George, 30 Nov). At start, at each new session and every 100 saved laps, a background thread
//! deletes lap folders whose newest file is older than 30 days (any folder in laps\, also ones from before 0.1.29),
//! then, if laps\ is still over 2 GB, the oldest folders until it fits. The current session's folder is never
//! deleted (at start: the newest folder, which a restart in the same session reopens).
//!
//! File: "ARIONLAP1\n", one JSON line (track, session, car, class, lap, lap time, sample layout), then samples:
//! 44 bytes each, little-endian: et f64 · x,y,z f32 · speed f32 · throttle, brake, steering f32 · rpm f32 ·
//! gear i8 · flags u16 (bit0 ABS, bit1 TC, bits4–7 wheel lock) · pad u8.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::json;

use crate::lmu::layout::{LMUObjectOut, LMUVehicleTelemetry};
use crate::protocol;

pub const SAMPLE_LEN: usize = 44;
/// Lap folders not written to for this many days are deleted (same as the session log).
pub const KEEP_DAYS: u64 = crate::journal::KEEP_DAYS;
/// The laps folder is kept under this size; the oldest session folders go first.
pub const CAP_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// Also check every this many saved laps (a long session can pass the cap on its own).
const CHECK_EVERY: u64 = 100;

#[derive(Default)]
struct Car {
    lap: i16,
    last_et: f64,
    buf: Vec<u8>,
    best: f64,
}

pub struct Recorder {
    root: PathBuf,
    dir: Option<PathBuf>,
    stem: String,
    key: (String, i32),
    cars: HashMap<i32, Car>,
    pub saved: u64,
}

fn sample(t: &LMUVehicleTelemetry) -> [u8; SAMPLE_LEN] {
    let lv = t.mLocalVel;
    let p = t.mPos;
    let speed = (lv.x * lv.x + lv.y * lv.y + lv.z * lv.z).sqrt();
    let mut flags: u16 = 0;
    if t.mABSActive != 0 { flags |= 1 }
    if t.mTCActive != 0 { flags |= 2 }
    flags |= (protocol::wheel_locks(t) as u16) << 4;
    let mut b = [0u8; SAMPLE_LEN];
    let mut w = 0;
    let mut put = |x: &[u8]| { b[w..w + x.len()].copy_from_slice(x); w += x.len(); };
    put(&{ t.mElapsedTime }.to_le_bytes());
    for x in [p.x, p.y, p.z, speed, t.mUnfilteredThrottle, t.mUnfilteredBrake, t.mUnfilteredSteering, t.mEngineRPM] {
        put(&(x as f32).to_le_bytes());
    }
    put(&[(t.mGear.clamp(-1, 15) as i8) as u8]);
    put(&flags.to_le_bytes());
    put(&[0]);
    b
}

impl Recorder {
    pub fn new(root: PathBuf) -> Self {
        let r = Recorder { root, dir: None, stem: String::new(), key: (String::new(), -1), cars: HashMap::new(), saved: 0 };
        tidy(&r.root, None);
        r
    }

    /// `stem`: the session log's folder name; nothing is recorded until there is one.
    pub fn observe(&mut self, o: &LMUObjectOut, stem: Option<&str>) {
        let Some((pi, me)) = protocol::player(o) else { return };
        let Some(stem) = stem else { return };
        let si = o.scoring.scoringInfo;
        let track = protocol::cstr(&{ si.mTrackName });
        let key = (track.clone(), si.mSession);
        if stem != self.stem {
            self.dir = Some(self.root.join(stem));
            self.stem = stem.to_string();
            self.key = key;
            self.cars.clear();
            tidy(&self.root, Some(stem));
        }
        let n = (si.mNumVehicles.max(0) as usize).min(o.scoring.vehScoringInfo.len());
        let slots = protocol::telemetry_by_id(o);
        let my_id = me.mID;
        let my_class = o.scoring.vehScoringInfo[..n].iter().find(|v| { let id = v.mID; id == my_id }).map(|v| protocol::cstr(&{ v.mVehicleClass }));
        for sv in &o.scoring.vehScoringInfo[..n] {
            let id = sv.mID;
            let own = id == my_id;
            let class = protocol::cstr(&{ sv.mVehicleClass });
            if !own && Some(&class) != my_class.as_ref() {
                continue; // only the driver's class
            }
            let Some(&i) = slots.get(&id) else { continue };
            let t = if i == pi { me } else { o.telemetry.telemInfo[i] };
            let laps = sv.mTotalLaps;
            let car = self.cars.entry(id).or_insert_with(|| Car { lap: laps, last_et: f64::NAN, buf: Vec::new(), best: f64::INFINITY });
            if laps != car.lap {
                // a lap was completed: keep it if it's ours, or if it's this car's best so far
                let lap_time = sv.mLastLapTime;
                // LMU: mCountLapFlag 2 = the lap and its time count (not an invalid or pit lap)
                let keep_best = !own && sv.mCountLapFlag == 2 && lap_time > 0.0 && lap_time < car.best;
                if car.buf.len() >= SAMPLE_LEN * 50 && lap_time > 0.0 && (own || keep_best) {
                    if let Some(dir) = &self.dir {
                        let name = if own { format!("own_lap{:03}.lap", car.lap + 1) } else { format!("best_car{id}.lap") };
                        let head = json!({ "track": self.key.0, "session": self.key.1, "car": id, "name": protocol::cstr(&{ sv.mDriverName }),
                            "vehicle": protocol::cstr(&{ sv.mVehicleName }), "class": class, "lap": car.lap + 1, "lapTime": lap_time,
                            "own": own, "sample": "et f64, x y z speed throttle brake steering rpm f32, gear i8, flags u16, pad u8" });
                        let mut f = b"ARIONLAP1\n".to_vec();
                        f.extend_from_slice(head.to_string().as_bytes());
                        f.push(b'\n');
                        f.extend_from_slice(&car.buf);
                        if std::fs::create_dir_all(dir).and_then(|_| std::fs::write(dir.join(&name), &f)).is_ok() {
                            self.saved += 1;
                            if self.saved % CHECK_EVERY == 0 {
                                tidy(&self.root, Some(&self.stem));
                            }
                        }
                    }
                }
                if keep_best {
                    car.best = lap_time;
                }
                car.lap = laps;
                car.buf.clear();
            }
            let et = t.mElapsedTime;
            if et != car.last_et {
                car.last_et = et;
                if car.buf.len() < SAMPLE_LEN * 60 * 600 {
                    car.buf.extend_from_slice(&sample(&t)); // cap: 10 minutes at 60 Hz per lap
                }
            }
        }
    }
}

/// Runs `cleanup` on a background thread, so recording never waits for the disk.
fn tidy(root: &Path, keep: Option<&str>) {
    let (root, keep) = (root.to_path_buf(), keep.map(str::to_string));
    std::thread::spawn(move || cleanup(&root, KEEP_DAYS, CAP_BYTES, keep.as_deref()));
}

/// One lap folder: its size and the time of its newest file (the folder's own time if it has no files).
fn folder_info(p: &Path) -> (u64, Option<SystemTime>) {
    let (mut size, mut newest) = (0u64, None::<SystemTime>);
    let mut stack = vec![p.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let Ok(m) = e.metadata() else { continue };
            if m.is_dir() {
                stack.push(e.path());
            } else {
                size += m.len();
                if let Ok(t) = m.modified() {
                    newest = Some(newest.map_or(t, |n| n.max(t)));
                }
            }
        }
    }
    (size, newest.or_else(|| std::fs::metadata(p).and_then(|m| m.modified()).ok()))
}

/// Deletes lap folders older than `days`, then the oldest ones while the total is over `cap` bytes. `keep` (the current
/// session's folder name) is never deleted; with `keep` = None the newest folder is spared the cap (not the age rule). Loose files in the
/// root are left alone. Returns (folders deleted, bytes freed).
pub fn cleanup(root: &Path, days: u64, cap: u64, keep: Option<&str>) -> (usize, u64) {
    let Ok(rd) = std::fs::read_dir(root) else { return (0, 0) };
    let now = SystemTime::now();
    let mut dirs: Vec<(PathBuf, String, u64, SystemTime)> = rd
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| {
            let p = e.path();
            let (size, t) = folder_info(&p);
            (p, e.file_name().to_string_lossy().to_string(), size, t.unwrap_or(now))
        })
        .collect();
    dirs.sort_by(|a, b| a.3.cmp(&b.3).then_with(|| a.1.cmp(&b.1))); // oldest first
    // with no current session (at start) the newest folder is spared the size cap, but not the age rule:
    // a restart only reopens a session written to within 12 h
    let keep_age = keep.map(str::to_string);
    let keep = keep_age.clone().or_else(|| dirs.last().map(|d| d.1.clone()));
    let (mut gone, mut freed) = (0usize, 0u64);
    let mut left = Vec::new();
    for d in dirs {
        let old = now.duration_since(d.3).is_ok_and(|a| a.as_secs() > days * 86400);
        if old && Some(&d.1) != keep_age.as_ref() && std::fs::remove_dir_all(&d.0).is_ok() {
            gone += 1;
            freed += d.2;
        } else {
            left.push(d);
        }
    }
    let mut total: u64 = left.iter().map(|d| d.2).sum();
    for d in &left {
        if total <= cap {
            break;
        }
        if Some(&d.1) == keep.as_ref() {
            continue;
        }
        if std::fs::remove_dir_all(&d.0).is_ok() {
            gone += 1;
            freed += d.2;
            total -= d.2;
        }
    }
    (gone, freed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::{FakeSource, Source};
    #[test]
    fn records_own_laps_and_class_bests() {
        let dir = std::env::temp_dir().join(format!("arion-rec-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut r = Recorder::new(dir.clone());
        let mut f = FakeSource::new();
        let mut et = 0.0;
        // drive 3 simulated laps: bump laps every 300 samples
        for k in 0..900 {
            let mut o = f.read().unwrap();
            et += 0.02;
            let lap = (k / 300) as i16;
            for i in 0..8 {
                o.scoring.vehScoringInfo[i].mTotalLaps = lap;
                o.scoring.vehScoringInfo[i].mLastLapTime = 100.0 - lap as f64 - i as f64 * 0.1;
                o.telemetry.telemInfo[i].mElapsedTime = et;
            }
            r.observe(&o, Some("1000_Test_s10"));
        }
        let sess: Vec<_> = std::fs::read_dir(&dir).unwrap().collect();
        assert_eq!(sess.len(), 1);
        let files: Vec<String> = std::fs::read_dir(sess[0].as_ref().unwrap().path()).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        assert!(files.contains(&"own_lap001.lap".to_string()) && files.contains(&"own_lap002.lap".to_string()), "{files:?}");
        // GT3 cars besides us (ids 5..8); Hypercars (ids 1..3) are another class and not recorded
        assert!(files.iter().any(|f| f == "best_car5.lap") && !files.iter().any(|f| f == "best_car1.lap"), "{files:?}");
        let b = std::fs::read(sess[0].as_ref().unwrap().path().join("own_lap001.lap")).unwrap();
        assert!(b.starts_with(b"ARIONLAP1\n"));
        let nl = b[10..].iter().position(|&c| c == b'\n').unwrap() + 11;
        assert_eq!((b.len() - nl) % SAMPLE_LEN, 0);
        assert!((b.len() - nl) / SAMPLE_LEN >= 290, "about 300 samples per lap");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn mk(root: &Path, name: &str, bytes: usize, days_old: u64) {
        let d = root.join(name);
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("own_lap001.lap");
        std::fs::write(&f, vec![7u8; bytes]).unwrap();
        let t = SystemTime::now() - std::time::Duration::from_secs(days_old * 86400 + 60);
        std::fs::File::options().write(true).open(&f).unwrap().set_modified(t).unwrap();
    }
    fn names(root: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(root).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).collect();
        v.sort();
        v
    }
    fn tmp(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("arion-clean-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn cleanup_deletes_folders_older_than_30_days_any_name() {
        let root = tmp("age");
        mk(&root, "100_Silverstone_s10", 1000, 31); // old, 0.1.29 name
        mk(&root, "Monza_s5", 1000, 45); // old, name from before 0.1.29
        mk(&root, "200_Spa_s10", 1000, 29); // 29 days: stays
        mk(&root, "300_Fuji_s10", 1000, 0);
        std::fs::write(root.join("note.txt"), b"loose files are left alone").unwrap();
        let (gone, freed) = cleanup(&root, 30, CAP_BYTES, Some("300_Fuji_s10"));
        assert_eq!((gone, freed), (2, 2000));
        assert_eq!(names(&root), ["200_Spa_s10", "300_Fuji_s10", "note.txt"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn cleanup_keeps_under_the_cap_oldest_first_never_the_current() {
        let root = tmp("cap");
        mk(&root, "100_A_s10", 400, 5);
        mk(&root, "200_B_s10", 400, 4);
        mk(&root, "300_C_s10", 400, 3);
        mk(&root, "400_D_s10", 400, 2);
        // cap 900: 1600 → delete A and B (oldest) → 800
        assert_eq!(cleanup(&root, 30, 900, Some("400_D_s10")), (2, 800));
        assert_eq!(names(&root), ["300_C_s10", "400_D_s10"]);
        // the current folder alone over the cap: everything else goes, the current stays
        mk(&root, "500_E_s10", 5000, 0);
        assert_eq!(cleanup(&root, 30, 900, Some("300_C_s10")), (2, 5400));
        assert_eq!(names(&root), ["300_C_s10"]);
        // an old current folder (a session left open for weeks) is kept too
        mk(&root, "050_Old_s10", 100, 60);
        assert_eq!(cleanup(&root, 30, 900, Some("050_Old_s10")), (0, 0));
        assert_eq!(names(&root), ["050_Old_s10", "300_C_s10"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn cleanup_at_start_keeps_the_newest_folder() {
        let root = tmp("start");
        mk(&root, "100_A_s10", 600, 40); // old
        mk(&root, "200_B_s10", 600, 2);
        mk(&root, "300_C_s10", 600, 1); // newest: a restart in this session reopens it
        assert_eq!(cleanup(&root, 30, 700, None), (2, 1200));
        assert_eq!(names(&root), ["300_C_s10"]);
        // nothing to do, and a missing root is no error
        assert_eq!(cleanup(&root, 30, 700, None), (0, 0));
        assert_eq!(cleanup(&root.join("missing"), 30, 700, None), (0, 0));
        // at start an old newest folder is not spared: the age rule still applies
        mk(&root, "400_D_s10", 100, 50);
        std::fs::remove_dir_all(root.join("300_C_s10")).unwrap();
        assert_eq!(cleanup(&root, 30, 700, None), (1, 100));
        assert!(names(&root).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn recorder_cleans_at_start_and_on_a_new_session() {
        let root = tmp("rec");
        mk(&root, "100_Old_s10", 100, 40);
        let mut r = Recorder::new(root.clone());
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(!root.join("100_Old_s10").exists(), "old folder deleted at start");
        mk(&root, "150_Old2_s10", 100, 40);
        let mut f = FakeSource::new();
        let o = f.read().unwrap();
        r.observe(&o, Some("2000_New_s10"));
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(!root.join("150_Old2_s10").exists(), "old folder deleted when a new session starts");
        let _ = std::fs::remove_dir_all(&root);
    }
}
