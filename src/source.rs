//! Where the game data comes from: LMU's shared memory on Windows, or a fake car for tests and demos.

use crate::lmu::layout::LMUObjectOut;

pub trait Source: Send {
    /// A copy of the whole LMU_Data block, or None when the game isn't running / not on track.
    fn read(&mut self) -> Option<Box<LMUObjectOut>>;
}

pub fn zeroed() -> Box<LMUObjectOut> {
    // Safety: LMUObjectOut is plain numbers and byte arrays; all-zero is a valid value.
    unsafe { Box::<LMUObjectOut>::new_zeroed().assume_init() }
}

fn put(dst: &mut [u8], s: &str) {
    let b = s.as_bytes();
    let n = b.len().min(dst.len() - 1);
    dst[..n].copy_from_slice(&b[..n]);
}

/// A car lapping an oval (about 1.6 km, ~45 s), braking into both ends, with 7 other cars. No game needed.
pub struct FakeSource {
    last: std::time::Instant,
    clock: f64,
    speed: std::sync::Arc<std::sync::atomic::AtomicU32>,
    /// demo mode: now and then a penalty, a knock, a pit stop — so alerts and key moments can be seen
    events: bool,
    /// v0.1.26: penalties with their type in the results stream (tests: --fake-penalties; on in demo mode)
    pub pens: bool,
    /// v0.1.27: the driver changes TC1/TC2/TC3/ABS/bias/map now and then (tests: --fake-settings; on in demo mode)
    pub sets: bool,
    cars: Vec<FakeCar>,
}

/// One fake car driving the test track: it slows for two corners, so it brakes, turns and accelerates.
#[derive(Clone, Default)]
struct FakeCar {
    d: f64,        // distance into the lap (m)
    v: f64,        // speed (m/s)
    brake: f64,
    throttle: f64,
    laps: i16,
    lap_start: f64,
    last: f64,
    best: f64,
    s1: f64,
    s2: f64,
    last_s1: f64,
    last_s2: f64,
}

pub const FAKE_LAP: f64 = 1600.0;
/// Top speed and corner sharpness per car. Car 6 (GT3) is the class's fastest: it brakes later for sharper corners.
fn fake_car_spec(i: usize) -> (f64, f64) {
    match i {
        0..=2 => (60.0 - i as f64, 0.034),  // Hypercars
        5 => (51.0, 0.026),                 // fastest GT3: later braking
        3 => (50.0, 0.030),                 // the player
        _ => (49.5 - (i as f64 - 4.0) * 0.4, 0.031),
    }
}
/// Speed target along the lap (fraction 0..1): corners at 25 % and 75 %.
fn fake_profile(f: f64, w: f64) -> f64 {
    let bump = |c: f64| (-((f - c) / w).powi(2)).exp();
    1.0 - 0.55 * bump(0.25) - 0.45 * bump(0.75)
}
/// v0.1.36: car 8 stands still from 3:20 to 3:35 of every 6 minutes (with --fake-penalties and in demo mode)
pub fn fake_stopped(t: f64) -> bool {
    (200.0..215.0).contains(&(t % 360.0))
}

/// Track shape: an oval whose two ends are the two corners.
pub fn fake_pos(d: f64) -> (f64, f64) {
    let a = d / FAKE_LAP * std::f64::consts::TAU - std::f64::consts::FRAC_PI_2;
    (400.0 * a.cos(), 150.0 * a.sin())
}

impl FakeSource {
    pub fn new() -> Self {
        Self::with_speed(1.0)
    }
    /// A faster clock, so tests see laps, stints and energy use within seconds.
    pub fn with_speed(speed: f64) -> Self {
        Self::make(std::sync::Arc::new(std::sync::atomic::AtomicU32::new((speed * 100.0) as u32)), false)
    }
    /// Demo mode: the speed can be changed while it runs (1× or 10×), and race events happen now and then.
    pub fn demo(speed: std::sync::Arc<std::sync::atomic::AtomicU32>) -> Self {
        Self::make(speed, true)
    }
    fn make(speed: std::sync::Arc<std::sync::atomic::AtomicU32>, events: bool) -> Self {
        let cars = (0..8).map(|i| {
            let (vmax, w) = fake_car_spec(i);
            let d = (8 - i) as f64 * 140.0;
            FakeCar { d, v: vmax * fake_profile(d / FAKE_LAP, w), ..Default::default() }
        }).collect();
        FakeSource { last: std::time::Instant::now(), clock: 0.0, speed, events, pens: events, sets: events, cars }
    }
    /// Moves every car forward by dt seconds of race time (small steps, so 10× stays smooth).
    fn advance(&mut self, et0: f64, dt: f64) {
        let steps = (dt / 0.02).ceil().max(1.0) as usize;
        let h = dt / steps as f64;
        let pens = self.pens;
        for (i, c) in self.cars.iter_mut().enumerate() {
            let (vmax, w) = fake_car_spec(i);
            for k in 0..steps {
                let t = et0 + h * (k as f64 + 1.0);
                // v0.1.36: with penalties on (tests, demo), car 8 stops on track for 15 s every 6 minutes (from 3:20)
                if pens && i == 7 && fake_stopped(t) { c.v = 0.0; c.brake = 1.0; c.throttle = 0.0; continue }
                // look 40 m ahead: brake if the target there is lower, otherwise accelerate
                let ahead = vmax * fake_profile(((c.d + 40.0) % FAKE_LAP) / FAKE_LAP, w);
                let target = ahead.min(vmax * fake_profile(c.d / FAKE_LAP, w));
                let acc = if target < c.v - 0.3 { -14.0 } else if target > c.v + 0.3 { 7.0 } else { 0.0 };
                c.brake = if acc < 0.0 { 0.85 } else { 0.0 };
                c.throttle = if acc > 0.0 { 1.0 } else if acc == 0.0 { 0.75 } else { 0.0 };
                c.v = (c.v + acc * h).clamp(15.0, vmax);
                let before = c.d;
                c.d += c.v * h;
                if before < FAKE_LAP / 3.0 && c.d >= FAKE_LAP / 3.0 { c.s1 = t - c.lap_start }
                if before < FAKE_LAP * 2.0 / 3.0 && c.d >= FAKE_LAP * 2.0 / 3.0 { c.s2 = t - c.lap_start }
                if c.d >= FAKE_LAP {
                    c.d -= FAKE_LAP;
                    if c.lap_start > 0.0 || c.laps > 0 {
                        c.last = t - c.lap_start;
                        c.last_s1 = c.s1;
                        c.last_s2 = c.s2;
                        if c.best == 0.0 || c.last < c.best { c.best = c.last }
                    }
                    c.laps += 1;
                    c.lap_start = t;
                }
            }
        }
    }
}
impl Default for FakeSource {
    fn default() -> Self {
        Self::new()
    }
}

impl Source for FakeSource {
    fn read(&mut self) -> Option<Box<LMUObjectOut>> {
        let now = std::time::Instant::now();
        let k = self.speed.load(std::sync::atomic::Ordering::Relaxed) as f64 / 100.0;
        let dt = now.duration_since(self.last).as_secs_f64() * k;
        self.last = now;
        Some(self.step(dt))
    }
}

impl FakeSource {
    /// Advance the race by dt seconds and return LMU's data at that moment (tests call this directly: exact, repeatable).
    pub fn step(&mut self, dt: f64) -> Box<LMUObjectOut> {
        let et0 = self.clock;
        self.clock += dt;
        let et = self.clock;
        self.advance(et0, dt);
        let mut o = zeroed();
        let si = &mut o.scoring.scoringInfo;
        put(&mut si.mTrackName, "Test Ring");
        si.mSession = 10;
        si.mCurrentET = et;
        si.mEndET = 6.0 * 3600.0;
        si.mSessionTimeRemaining = (6.0 * 3600.0 - et) as f32;
        si.mGamePhase = 5;
        // LMU sends 11 for a sector with no local yellow and 1 for a local yellow (seen in LMU on 24 Nov)
        si.mSectorFlag = [11, 11, 11];
        si.mAmbientTemp = 22.8;
        si.mTrackTemp = 31.4;
        si.mLapDist = FAKE_LAP;
        si.mNumVehicles = 8;
        si.mTrackGripLevel = 3;
        si.mGameMode = 2;
        // v0.1.35: track limits: 2 steps make a point, 8 steps (4 points) a penalty; LMU's clock at 14:00, 4× time
        si.mTrackLimitsStepsPerPoint = 2;
        si.mTrackLimitsStepsPerPenalty = 8;
        si.mTimeOfDay = (14.0 * 3600.0 + et * 4.0) as f32;
        // places: by laps and distance
        let mut order: Vec<usize> = (0..8).collect();
        order.sort_by(|&a, &b| {
            let ta = self.cars[a].laps as f64 * FAKE_LAP + self.cars[a].d;
            let tb = self.cars[b].laps as f64 * FAKE_LAP + self.cars[b].d;
            tb.partial_cmp(&ta).unwrap()
        });
        let lead = self.cars[order[0]].laps as f64 * FAKE_LAP + self.cars[order[0]].d;
        for i in 0..8usize {
            let c = self.cars[i].clone();
            let (x, z) = fake_pos(c.d);
            let v = &mut o.scoring.vehScoringInfo[i];
            v.mID = i as i32 + 1;
            put(&mut v.mDriverName, &format!("Driver {}", i + 1));
            put(&mut v.mVehicleName, &format!("Car #{}", 10 + i));
            put(&mut v.mVehicleClass, if i < 3 { "Hypercar" } else { "GT3" });
            v.mPlace = order.iter().position(|&o| o == i).unwrap_or(i) as u8 + 1;
            v.mLapDist = c.d;
            v.mPos.x = x;
            v.mPos.z = z;
            v.mTotalLaps = c.laps;
            v.mBestLapTime = c.best;
            v.mLastLapTime = c.last;
            v.mLastSector1 = c.last_s1;
            v.mLastSector2 = c.last_s2;
            v.mCurSector1 = c.s1;
            v.mCurSector2 = c.s2;
            v.mBestSector1 = if c.best > 0.0 { c.best * 0.31 } else { 0.0 };
            v.mBestSector2 = if c.best > 0.0 { c.best * 0.66 } else { 0.0 };
            v.mIsPlayer = (i == 3) as u8;
            v.mCountLapFlag = 2;
            v.mControl = if i == 3 { 0 } else if i % 2 == 0 { 2 } else { 1 }; // you, remote players, AI
            v.mTimeBehindLeader = (lead - (c.laps as f64 * FAKE_LAP + c.d)) / 45.0;
            v.mFuelFraction = (230.0 - (c.laps as f64 * 9.0) % 200.0) as u8;
            // v0.1.35: qualifying position (the reverse of the car order) and finish status (none yet)
            v.mQualification = 8 - i as i32;
            // v0.1.36: LMU's sector number, with its numbering: 1 = S1, 2 = S2, 0 = S3 (lines at a third and two thirds)
            v.mSector = if c.d < FAKE_LAP / 3.0 { 1 } else if c.d < FAKE_LAP * 2.0 / 3.0 { 2 } else { 0 };
            // every car also has a telemetry slot (positions there are fresher; offset 0.5 m so tests can tell)
            let t = &mut o.telemetry.telemInfo[i];
            t.mID = i as i32 + 1;
            t.mElapsedTime = et;
            t.mLapStartET = c.lap_start;
            t.mLapNumber = c.laps as i32;
            t.mPos.x = x + if i == 3 { 0.0 } else { 0.5 };
            t.mPos.z = z;
            // v0.1.36: a gentle hill (up to 4 m) for the map's height
            t.mPos.y = 4.0 * (c.d / FAKE_LAP * std::f64::consts::TAU).sin();
            t.mLocalVel.z = -c.v;
            t.mUnfilteredThrottle = c.throttle as f32 as f64;
            t.mUnfilteredBrake = c.brake;
            t.mVirtualEnergy = (0.95 - ((c.laps as f64 + c.d / FAKE_LAP) * (0.035 + i as f64 * 0.002)) % 0.8) as f32;
            // tyres (v0.1.24): this fake car model's list is 0 Soft, 1 Medium, 2 Hard. Car 1 runs soft all round, car 2 a soft
            // left front with mediums elsewhere, car 3 hards, the rest mediums; life drops with laps and differs per wheel
            let (names, idx): ([&str; 2], [u8; 4]) = match i { 0 => (["Soft", "Soft"], [0; 4]), 1 => (["Medium", "Medium"], [0, 1, 1, 1]), 2 => (["Hard", "Hard"], [2; 4]), _ => (["Medium", "Medium"], [1; 4]) };
            for (k, b) in names[0].bytes().enumerate() { t.mFrontTireCompoundName[k] = b }
            for (k, b) in names[1].bytes().enumerate() { t.mRearTireCompoundName[k] = b }
            for (k, w) in t.mWheels.iter_mut().enumerate() {
                w.mCompoundIndex = idx[k];
                w.mWear = (0.98 - ((c.laps as f64 + c.d / FAKE_LAP) * (0.012 + k as f64 * 0.002 + i as f64 * 0.001)) % 0.6).max(0.3);
            }
        }
        if self.events {
            // every ~6 minutes of game time: a penalty at 2 min, a knock at 3 min, a pit stop at 5 min
            let cyc = et % 360.0;
            let sv = &mut o.scoring.vehScoringInfo[3];
            sv.mNumPitstops = ((et / 360.0) as i16) + (cyc > 300.0) as i16;
            sv.mInPits = (300.0..318.0).contains(&cyc) as u8;
            if cyc > 180.0 { o.telemetry.telemInfo[3].mDentSeverity[1] = 1 }
            o.scoring.scoringInfo.mYellowFlagState = (240.0..255.0).contains(&cyc) as u8;
        }
        if self.pens {
            // every 6 minutes of game time (in step with the demo events): car 6 a Stop/Go at 1:00, served at 3:20; you
            // (car 4) a drive-through at 2:00, served at the pit stop (5:18); car 1 a drive-through at 2:30, served at 5:30.
            // The stream holds the lines of the last 3 s, in the format TinyPedal reads (LMU's real format: to be checked)
            let cyc = et % 360.0;
            let c0 = et - cyc;
            const P: [(usize, &str, f64, f64); 3] = [(5, "Stop/Go", 60.0, 200.0), (3, "Drive Thru", 120.0, 318.0), (0, "Drive Thru", 150.0, 330.0)];
            let mut lines = String::new();
            for &(i, kind, on, off) in &P {
                let name = format!("Driver {}", i + 1);
                o.scoring.vehScoringInfo[i].mNumPenalties = (on..off).contains(&cyc) as i16;
                if (on..on + 3.0).contains(&cyc) {
                    lines += &format!("<Penalty Driver=\"{name}\" ID=\"{}\" Penalty=\"{kind}\" Reason=\"Test\" et=\"{:.1}\">{name} received a {kind} penalty</Penalty>\n", i + 1, c0 + on);
                }
                if (off..off + 3.0).contains(&cyc) {
                    lines += &format!("<Penalty et=\"{:.1}\">{name} served a {kind} penalty</Penalty>\n", c0 + off);
                }
            }
            // v0.1.35: incidents and track limits in the same stream (the format TinyPedal reads): car 2 touches car 5 at
            // 0:40 and the wall at 1:40; car 7 gets a track-limits warning at 2:10 (1.5 points) and «No Further Action» at 2:40
            if (40.0..43.0).contains(&cyc) {
                lines += &format!("<Incident et=\"{:.1}\">Driver 2(Car #11) reported contact (0.30) with another vehicle Driver 5(Car #14)</Incident>\n", c0 + 40.0);
            }
            if (100.0..103.0).contains(&cyc) {
                lines += &format!("<Incident et=\"{:.1}\">Driver 2(Car #11) reported contact (0.71) with Immovable</Incident>\n", c0 + 100.0);
            }
            if (130.0..133.0).contains(&cyc) {
                lines += &format!("<TrackLimits et=\"{:.1}\" Driver=\"Driver 7\" ID=\"7\" CurrentPoints=\"1.5\" Resolution=\"Points Awarded\">Driver 7</TrackLimits>\n", c0 + 130.0);
            }
            if (160.0..163.0).contains(&cyc) {
                lines += &format!("<TrackLimits et=\"{:.1}\" Driver=\"Driver 7\" ID=\"7\" CurrentPoints=\"1.5\" Resolution=\"No Further Action\">Driver 7</TrackLimits>\n", c0 + 160.0);
            }
            put(&mut o.scoring.scoringStream, &lines);
            // v0.1.36: car 8 stopped → LMU's local yellow for its sector (value 0 = S1, as the dashboard reads it)
            if fake_stopped(et) {
                let d = self.cars[7].d;
                let k = if d < FAKE_LAP / 3.0 { 0 } else if d < FAKE_LAP * 2.0 / 3.0 { 1 } else { 2 };
                o.scoring.scoringInfo.mSectorFlag[k] = 1;
            }
        }
        // the player: car 4, with full telemetry
        let c = self.cars[3].clone();
        let braking = c.brake > 0.0;
        let t = &mut o.telemetry;
        t.activeVehicles = 8;
        t.playerHasVehicle = 1;
        t.playerVehicleIdx = 3;
        let v = &mut t.telemInfo[3];
        v.mGear = if c.v < 25.0 { 3 } else if c.v < 38.0 { 4 } else { 5 };
        v.mEngineRPM = 4500.0 + c.v * 60.0;
        v.mUnfilteredSteering = (-((c.d / FAKE_LAP - 0.25) / 0.04).powi(2)).exp() * 0.5 - (-((c.d / FAKE_LAP - 0.75) / 0.04).powi(2)).exp() * 0.5;
        v.mABSActive = (braking && (et * 10.0) as i64 % 3 == 0) as u8;
        v.mFuel = 60.0;
        v.mFuelCapacity = 100.0;
        v.mRearBrakeBias = 0.458;
        v.mTC = 3;
        v.mTCCut = 2;
        v.mTCSlip = 4;
        v.mABS = 4;
        v.mMotorMap = 2;
        // v0.1.35: brake migration 3 of 10, anti-roll bars 4 / 5 of 8, regen 200 kW, battery, motor drain on
        // throttle and regen under braking, lift and coast before the corners, limiter in the pits, engine temperatures
        v.mMigration = 3;
        v.mMigrationMax = 10;
        v.mFrontAntiSway = 4;
        v.mFrontAntiSwayMax = 8;
        v.mRearAntiSway = 5;
        v.mRearAntiSwayMax = 8;
        v.mRegen = 200.0;
        v.mBatteryChargeFraction = 0.55 + 0.2 * (c.d / FAKE_LAP * std::f64::consts::TAU).sin();
        v.mElectricBoostMotorState = if braking { 3 } else if c.throttle >= 1.0 { 2 } else { 1 };
        v.mElectricBoostMotorTemperature = 61.0;
        v.mElectricBoostWaterTemperature = 48.0;
        v.mLiftAndCoastProgress = if !braking && c.throttle < 1.0 { 160 } else { 0 };
        v.mEngineWaterTemp = 88.5;
        v.mEngineOilTemp = 101.2;
        v.mTrackLimitsSteps = 3;
        // v0.1.28: acceleration in the car's axes, as LMU sends it (TinyPedal's reading): z > 0 braking, x > 0 to the
        // car's left. Along the track: the same −14 / +7 m/s² the fake car drives with. Across: v² × the oval's
        // curvature; the car laps the oval anticlockwise on the map, so every corner is a left-hander (x > 0).
        {
            let acc = if braking { -14.0 } else if c.throttle >= 1.0 { 7.0 } else { 0.0 };
            let (ra, rb) = (400.0f64, 150.0f64);
            let a = c.d / FAKE_LAP * std::f64::consts::TAU - std::f64::consts::FRAC_PI_2;
            let k = ra * rb / (ra * ra * a.sin().powi(2) + rb * rb * a.cos().powi(2)).powf(1.5);
            v.mLocalAccel.x = c.v * c.v * k;
            v.mLocalAccel.y = 0.0;
            v.mLocalAccel.z = -acc;
        }
        if self.sets {
            // every 6 minutes of game time: TC1 3 → 4 at 0:30 and → 5 at 0:32 (two quick clicks), TC2 2 → 3 at 1:00,
            // bias 54.2 → 54.6 at 1:15, TC3 4 → 3 at 1:30, ABS 4 → 5 at 2:00, all back at 3:00; map 2 → 1 from 3:30 to 5:00.
            // Each change is at least 60 s of game time before its way back (6 s at 10×), so the dashboard's 5 s merge
            // keeps them as separate Events lines.
            let cyc = et % 360.0;
            let on = |a: f64| (a..180.0).contains(&cyc);
            if on(30.0) { v.mTC = 4 }
            if on(32.0) { v.mTC = 5 }
            if on(60.0) { v.mTCCut = 3 }
            if on(90.0) { v.mTCSlip = 3 }
            if on(120.0) { v.mABS = 5 }
            if on(75.0) { v.mRearBrakeBias = 0.454 }
            if (210.0..300.0).contains(&cyc) { v.mMotorMap = 1 }
            // v0.1.35: migration 3 → 4 at 2:15, front anti-roll bar 4 → 5 at 2:45, regen 200 → 180 kW at 1:45; back at 3:00
            if on(135.0) { v.mMigration = 4 }
            if on(165.0) { v.mFrontAntiSway = 5 }
            if on(105.0) { v.mRegen = 180.0 }
        }
        for (k, w) in v.mWheels.iter_mut().enumerate() {
            w.mStaticUndeflectedRadius = 34;
            w.mRotation = -c.v / 0.34;
            w.mBrakePressure = if braking { if k < 2 { 0.9 * 0.542 } else { 0.9 * 0.458 } } else { 0.0 };
            w.mTemperature = [361.0, 363.0, 362.0];
            w.mTireCarcassTemperature = 360.0;
            w.mTireInnerLayerTemperature = [358.0, 360.0, 359.0];
            w.mPressure = 171.0;
            w.mWear = 0.82;
            w.mBrakeTemp = 700.0;
        }
        o
    }
}

/// The game's shared memory (Windows). Elsewhere: no game, nothing to read.
#[cfg(not(windows))]
pub fn game() -> Box<dyn Source> {
    struct NoGame;
    impl Source for NoGame {
        fn read(&mut self) -> Option<Box<LMUObjectOut>> {
            None
        }
    }
    Box::new(NoGame)
}
#[cfg(windows)]
pub fn game() -> Box<dyn Source> {
    Box::new(crate::lmu::shm::SharedMemory::new())
}

#[cfg(test)]
mod demo_tests {
    use super::*;
    use std::sync::atomic::AtomicU32;
    use std::sync::Arc;
    #[test]
    fn demo_runs_faster_and_has_race_events() {
        let sp = Arc::new(AtomicU32::new(100_000)); // 1000× so 0.15 s of real time = 150 s of race
        let mut f = FakeSource::demo(sp.clone());
        std::thread::sleep(std::time::Duration::from_millis(150));
        let o = f.read().unwrap();
        let et = o.scoring.scoringInfo.mCurrentET;
        assert!(et > 120.0 && et < 300.0, "game time {et}");
        assert_eq!({ o.scoring.vehScoringInfo[3].mNumPenalties }, 1, "a penalty after 2 minutes");
        sp.store(0, std::sync::atomic::Ordering::Relaxed); // paused
        let a = f.read().unwrap().scoring.scoringInfo.mCurrentET;
        std::thread::sleep(std::time::Duration::from_millis(30));
        let b = f.read().unwrap().scoring.scoringInfo.mCurrentET;
        assert_eq!(b, a, "speed changes while running");
    }
    #[test]
    fn fake_settings_change_on_schedule_and_reach_the_slow_json() {
        let mut f = FakeSource::with_speed(1.0);
        assert!(!f.sets, "off unless asked for");
        f.sets = true;
        // (game time, TC1, TC2, TC3, ABS, rear bias, map)
        let want = [(10.0, 3, 2, 4, 4, 0.458, 2), (31.0, 4, 2, 4, 4, 0.458, 2), (33.0, 5, 2, 4, 4, 0.458, 2),
            (61.0, 5, 3, 4, 4, 0.458, 2), (76.0, 5, 3, 4, 4, 0.454, 2), (91.0, 5, 3, 3, 4, 0.454, 2),
            (121.0, 5, 3, 3, 5, 0.454, 2), (181.0, 3, 2, 4, 4, 0.458, 2), (211.0, 3, 2, 4, 4, 0.458, 1),
            (301.0, 3, 2, 4, 4, 0.458, 2), (391.0, 4, 2, 4, 4, 0.458, 2)];
        for (t, tc, cut, slip, abs, rb, map) in want {
            let o = f.step(t - f.clock);
            let j = crate::protocol::slow_json(&o).unwrap();
            let c = &j["car"];
            assert_eq!((c["tc"].as_u64(), c["tcCut"].as_u64(), c["tcSlip"].as_u64(), c["abs"].as_u64(), c["map"].as_u64()),
                (Some(tc), Some(cut), Some(slip), Some(abs), Some(map)), "at {t} s");
            assert!((c["rearBias"].as_f64().unwrap() - rb).abs() < 1e-9, "bias at {t} s");
        }
        let mut g = FakeSource::with_speed(1.0);
        let o = g.step(100.0);
        // the fake car's acceleration: left-handers only (x > 0), more across at the oval's ends than on its sides
        let mut h = FakeSource::with_speed(1.0);
        let (mut xs, mut zs) = (vec![], vec![]);
        for _ in 0..600 { let o = h.step(0.1); let a = { o.telemetry.telemInfo[3].mLocalAccel }; xs.push(a.x); zs.push(a.z) }
        assert!(xs.iter().all(|&x| x > 0.0), "always turning left");
        assert!(xs.iter().cloned().fold(0.0, f64::max) > 15.0, "over 1.5 g across at the corners");
        assert!(zs.iter().any(|&z| z > 10.0) && zs.iter().any(|&z| z < -5.0), "braking (z > 0) and accelerating (z < 0)");
        assert_eq!(crate::protocol::slow_json(&o).unwrap()["car"]["tc"], 3, "without --fake-settings nothing changes");
    }
    #[test]
    fn v0135_new_settings_change_and_stream_lines() {
        let mut f = FakeSource::with_speed(1.0);
        f.sets = true;
        f.pens = true;
        // (game time, migration, front ARB, regen kW)
        for (t, mig, arbf, regen) in [(10.0, 3, 4, 200.0), (106.0, 3, 4, 180.0), (136.0, 4, 4, 180.0), (166.0, 4, 5, 180.0), (181.0, 3, 4, 200.0)] {
            let o = f.step(t - f.clock);
            let c = &crate::protocol::slow_json(&o).unwrap()["car"];
            assert_eq!((c["mig"].as_u64(), c["arbF"].as_u64(), c["regen"].as_f64()), (Some(mig), Some(arbf), Some(regen)), "at {t} s");
        }
        // the stream: an incident at 0:40 (next 6-minute cycle: 6:40), a track-limits warning at 2:10
        let mut p = crate::penalties::Penalties::new();
        let mut g = FakeSource::with_speed(1.0);
        g.pens = true;
        for _ in 0..1700 { let o = g.step(0.1); p.observe(&o) }
        assert_eq!(p.incidents("Driver 2"), [1, 1], "a car at 0:40, the wall at 1:40");
        assert_eq!(p.cut_points("Driver 7"), Some(1.5));
    }
}
