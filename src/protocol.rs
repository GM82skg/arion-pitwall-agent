//! What the coaches receive. Documented in PROTOCOL.md; the dashboard reads exactly this.
//! Fast frame (kind 1, 30 Hz) and cars frame (kind 2, 10 Hz) are binary, little-endian, on the "fast" channel.
//! Slow messages are JSON text on the "slow" channel, 2 Hz.

use crate::lmu::layout::{LMUObjectOut, LMUVehicleScoring, LMUVehicleTelemetry};
use serde_json::{json, Value};

pub const PROTOCOL_VERSION: u8 = 1;
pub const FAST_LEN: usize = 88;

/// Text from a fixed-size, zero-terminated C string.
pub fn cstr(b: &[u8]) -> String {
    let n = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..n]).trim().to_string()
}

pub fn player(o: &LMUObjectOut) -> Option<(usize, LMUVehicleTelemetry)> {
    let t = &o.telemetry;
    if t.playerHasVehicle == 0 {
        return None;
    }
    let i = t.playerVehicleIdx as usize;
    if i >= t.telemInfo.len() {
        return None;
    }
    Some((i, t.telemInfo[i]))
}

fn scoring_of(o: &LMUObjectOut, id: i32) -> Option<LMUVehicleScoring> {
    let n = (o.scoring.scoringInfo.mNumVehicles.max(0) as usize).min(o.scoring.vehScoringInfo.len());
    o.scoring.vehScoringInfo[..n].iter().copied().find(|v| { let x = v.mID; x == id })
}

/// Bits per wheel (FL, FR, RL, RR): wheel turning far slower than the car moves while braking.
pub fn wheel_locks(v: &LMUVehicleTelemetry) -> u8 {
    let lv = v.mLocalVel;
    let speed = (lv.x * lv.x + lv.y * lv.y + lv.z * lv.z).sqrt();
    let brake = v.mUnfilteredBrake;
    if speed < 5.0 || brake < 0.05 {
        return 0;
    }
    let mut bits = 0u8;
    for (i, w) in v.mWheels.iter().enumerate() {
        let r = w.mStaticUndeflectedRadius as f64 / 100.0; // cm → m
        let rot = w.mRotation;
        if r > 0.1 && rot.abs() * r < 0.3 * speed {
            bits |= 1 << i;
        }
    }
    bits
}

/// Fast frame: everything the live trace and the live trail need.
pub fn fast_frame(o: &LMUObjectOut, seq: u32) -> Option<[u8; FAST_LEN]> {
    let (_, v) = player(o)?;
    let s = scoring_of(o, v.mID);
    let lv = v.mLocalVel;
    let speed = (lv.x * lv.x + lv.y * lv.y + lv.z * lv.z).sqrt();
    let pos = v.mPos;
    let mut flags: u16 = 0;
    if v.mABSActive != 0 { flags |= 1 }
    if v.mTCActive != 0 { flags |= 2 }
    if s.map(|s| s.mInPits != 0).unwrap_or(false) { flags |= 4 }
    if v.mLapInvalidated != 0 { flags |= 8 }
    flags |= (wheel_locks(&v) as u16) << 4;
    let mut b = [0u8; FAST_LEN];
    let mut w = 0usize;
    let mut put = |x: &[u8]| { b[w..w + x.len()].copy_from_slice(x); w += x.len(); };
    put(&[PROTOCOL_VERSION, 1]);
    put(&flags.to_le_bytes());
    put(&seq.to_le_bytes());
    put(&{ v.mElapsedTime }.to_le_bytes());
    put(&(s.map(|s| s.mLapDist).unwrap_or(0.0) as f32).to_le_bytes());
    put(&(v.mLapNumber.clamp(-32768, 32767) as i16).to_le_bytes());
    put(&[(v.mGear.clamp(-1, 15) as i8) as u8, 0]);
    for x in [pos.x, pos.y, pos.z, speed, v.mEngineRPM, v.mUnfilteredThrottle, v.mUnfilteredBrake, v.mUnfilteredSteering, v.mUnfilteredClutch] {
        put(&(x as f32).to_le_bytes());
    }
    for wh in v.mWheels.iter() {
        put(&(wh.mBrakePressure as f32).to_le_bytes());
    }
    // v0.1.28: LMU's mLocalAccel (m/s², the car's own axes) for the dashboard's g-circle. As TinyPedal reads it:
    // z > 0 under braking, x > 0 towards the car's left.
    let a = v.mLocalAccel;
    for x in [a.x, a.y, a.z] {
        put(&(x as f32).to_le_bytes());
    }
    debug_assert_eq!(w, FAST_LEN);
    Some(b)
}

/// Telemetry slot of each car id (positions there update ~50 Hz; timing positions only 5–6 Hz).
pub fn telemetry_by_id(o: &LMUObjectOut) -> std::collections::HashMap<i32, usize> {
    let n = (o.telemetry.activeVehicles as usize).min(o.telemetry.telemInfo.len());
    (0..n).map(|i| (o.telemetry.telemInfo[i].mID, i)).collect()
}

/// Cars frame: every car's track position for the map (16 bytes per car), from telemetry when available.
pub fn cars_frame(o: &LMUObjectOut) -> Vec<u8> {
    let n = (o.scoring.scoringInfo.mNumVehicles.max(0) as usize).min(o.scoring.vehScoringInfo.len());
    let slots = telemetry_by_id(o);
    let mut b = Vec::with_capacity(4 + n * 16);
    b.extend_from_slice(&[PROTOCOL_VERSION, 2]);
    b.extend_from_slice(&(n as u16).to_le_bytes());
    for v in &o.scoring.vehScoringInfo[..n] {
        let mut p = v.mPos;
        if let Some(&i) = slots.get(&{ v.mID }) {
            let tp = o.telemetry.telemInfo[i].mPos;
            if tp.x != 0.0 || tp.z != 0.0 {
                p = tp;
            }
        }
        b.extend_from_slice(&(v.mID as u16).to_le_bytes());
        b.push(v.mPlace);
        b.push((v.mInPits != 0) as u8 | ((v.mIsPlayer != 0) as u8) << 1);
        b.extend_from_slice(&(p.x as f32).to_le_bytes());
        b.extend_from_slice(&(p.z as f32).to_le_bytes());
        b.extend_from_slice(&(v.mLapDist as f32).to_le_bytes());
    }
    b
}

/// Copy a value out of a packed struct (a reference to it would be unaligned).
#[inline]
fn cp<T: Copy>(x: T) -> T {
    x
}
const K: f64 = 273.15;

fn wheel_json(v: &LMUVehicleTelemetry) -> Value {
    let wheels = cp(v.mWheels);
    Value::Array(wheels.iter().map(|w| {
        let t = cp(w.mTemperature);
        // v0.1.35: "inner" = the tyre's inner layer (LMU's mTireInnerLayerTemperature), inside / middle / outside like "t"
        let il = cp(w.mTireInnerLayerTemperature);
        json!({ "t": [t[0] - K, t[1] - K, t[2] - K], "inner": [il[0] - K, il[1] - K, il[2] - K], "carcass": cp(w.mTireCarcassTemperature) - K, "p": cp(w.mPressure),
                "wear": cp(w.mWear), "brake": cp(w.mBrakeTemp) - K, "flat": cp(w.mFlat) != 0, "compound": cp(w.mCompoundType) })
    }).collect())
}

/// v0.1.35: track limits in points, as TinyPedal reads them: LMU counts steps; mTrackLimitsStepsPerPoint steps make one
/// point. Your car's points now (None when the session has no track limits).
pub fn tl_points(si: &crate::lmu::layout::LMUScoringInfo, v: &LMUVehicleTelemetry) -> Option<f64> {
    let per = cp(si.mTrackLimitsStepsPerPoint);
    if per == 0 { return None }
    Some(cp(v.mTrackLimitsSteps) as f64 / per as f64)
}
/// The points that bring a penalty (None when the session has no track limits).
pub fn tl_max(si: &crate::lmu::layout::LMUScoringInfo) -> Option<f64> {
    let per = cp(si.mTrackLimitsStepsPerPoint);
    if per == 0 { return None }
    Some(cp(si.mTrackLimitsStepsPerPenalty) as f64 / per as f64)
}

/// v0.1.35: the session's time scale (1 = real time, 4 = four times faster), from how fast LMU's time of day moves
/// against the session clock, measured over at least 5 s (TinyPedal's method). Time of day passing midnight is allowed for.
#[derive(Default)]
pub struct TimeScale {
    last: Option<(f64, f64)>,
    pub scale: Option<u32>,
}
impl TimeScale {
    pub fn update(&mut self, et: f64, tod: f64) -> Option<u32> {
        match self.last {
            None => self.last = Some((et, tod)),
            Some((e0, t0)) => {
                let de = et - e0;
                if de < 0.0 { self.last = Some((et, tod)); self.scale = None }
                else if de > 5.0 {
                    let mut dt = tod - t0;
                    if dt < 0.0 { dt += 86400.0 }
                    self.scale = Some((dt / de).round().max(0.0) as u32);
                    self.last = Some((et, tod));
                }
            }
        }
        self.scale
    }
}

/// Slow message: the selected car, the session and all cars (names as shown in the game). No SteamIDs.
pub fn slow_json(o: &LMUObjectOut) -> Option<Value> {
    slow_json_with(o, &Value::Null)
}

/// Slow message plus LMU's web data (forecast, pit stop estimate, wear and damage) when available.
pub fn slow_json_with(o: &LMUObjectOut, rest: &Value) -> Option<Value> {
    let (_, v) = player(o)?;
    let si = cp(o.scoring.scoringInfo);
    let n = (cp(si.mNumVehicles).max(0) as usize).min(o.scoring.vehScoringInfo.len());
    let slots = telemetry_by_id(o);
    let grid: Vec<Value> = o.scoring.vehScoringInfo[..n].iter().map(|c| json!({
        "id": cp(c.mID), "name": cstr(&cp(c.mDriverName)), "car": cstr(&cp(c.mVehicleName)), "class": cstr(&cp(c.mVehicleClass)),
        "place": cp(c.mPlace), "laps": cp(c.mTotalLaps), "best": cp(c.mBestLapTime), "last": cp(c.mLastLapTime),
        "s1": cp(c.mLastSector1), "s2": cp(c.mLastSector2), "behindNext": cp(c.mTimeBehindNext), "behindLeader": cp(c.mTimeBehindLeader),
        "pits": cp(c.mInPits) != 0, "stops": cp(c.mNumPitstops), "player": cp(c.mIsPlayer) != 0,
        "bestS1": cp(c.mBestSector1), "bestS2": cp(c.mBestSector2), "curS1": cp(c.mCurSector1), "curS2": cp(c.mCurSector2),
        "est": cp(c.mEstimatedLapTime), "intoLap": cp(c.mTimeIntoLap), "fuel": cp(c.mFuelFraction) as f64 / 255.0,
        "penalties": cp(c.mNumPenalties), "pitState": cp(c.mPitState), "countLap": cp(c.mCountLapFlag), "control": cp(c.mControl),
        // v0.1.35 (TinyPedal as baseline): finish 0 none, 1 finished, 2 DNF, 3 DQ; qual = qualifying position;
        // lapsNow = laps done, the higher of timing's count and telemetry's, which updates sooner at the line («laps» stays
        // timing's count: the dashboard records a lap when it changes, together with that lap's time)
        "finish": cp(c.mFinishStatus), "qual": cp(c.mQualification),
        "lapsNow": slots.get(&cp(c.mID)).map(|&i| cp(o.telemetry.telemInfo[i].mLapNumber).max(cp(c.mTotalLaps) as i32)).unwrap_or(cp(c.mTotalLaps) as i32),
        "energy": slots.get(&cp(c.mID)).map(|&i| cp(o.telemetry.telemInfo[i].mVirtualEnergy)),
        "tyreF": slots.get(&cp(c.mID)).map(|&i| cstr(&cp(o.telemetry.telemInfo[i].mFrontTireCompoundName))),
        "tyreR": slots.get(&cp(c.mID)).map(|&i| cstr(&cp(o.telemetry.telemInfo[i].mRearTireCompoundName))),
        // v0.1.24: per wheel (FL FR RL RR) for every car: tyre life 0–1 and the compound's index in that car's tyre list.
        // Whether LMU fills these for other cars in an online race is still to be checked; the dashboard copes if not.
        "tyreWear": slots.get(&cp(c.mID)).map(|&i| cp(o.telemetry.telemInfo[i].mWheels).iter().map(|w| cp(w.mWear)).collect::<Vec<f64>>()),
        "tyreCI": slots.get(&cp(c.mID)).map(|&i| cp(o.telemetry.telemInfo[i].mWheels).iter().map(|w| cp(w.mCompoundIndex)).collect::<Vec<u8>>()) })).collect();
    Some(json!({
        "t": "slow", "v": PROTOCOL_VERSION,
        "session": { "track": cstr(&cp(si.mTrackName)), "type": cp(si.mSession), "length": cp(si.mLapDist), "start": cp(si.mStartET), "maxLaps": cp(si.mMaxLaps), "now": cp(si.mCurrentET), "end": cp(si.mEndET),
                     "left": cp(si.mSessionTimeRemaining), "phase": cp(si.mGamePhase), "yellow": cp(si.mYellowFlagState),
                     "sectorFlags": cp(si.mSectorFlag), "air": cp(si.mAmbientTemp), "track_temp": cp(si.mTrackTemp), "rain": cp(si.mRaining),
                     "wet": [cp(si.mMinPathWetness), cp(si.mAvgPathWetness), cp(si.mMaxPathWetness)], "grip": cp(si.mTrackGripLevel),
                     "clouds": cp(si.mCloudCoverage), "tlMax": tl_max(&si) },
        "car": { "id": cp(v.mID), "fuel": cp(v.mFuel), "fuelCap": cp(v.mFuelCapacity), "energy": cp(v.mVirtualEnergy), "soc": cp(v.mStateOfCharge),
                 "tc": cp(v.mTC), "tcCut": cp(v.mTCCut), "tcSlip": cp(v.mTCSlip), "abs": cp(v.mABS), "map": cp(v.mMotorMap), "bias": 1.0 - cp(v.mRearBrakeBias), "rearBias": cp(v.mRearBrakeBias), "impact": cp(v.mLastImpactMagnitude), "impactET": cp(v.mLastImpactET), "delta": cp(v.mDeltaBest),
                 "damage": cp(v.mDentSeverity), "detached": cp(v.mDetached) != 0, "wheels": wheel_json(&v),
                 // v0.1.35 (TinyPedal as baseline): more settings, hybrid and engine values. A setting's max is 0 when this
                 // car hasn't got it. Brake migration as a % = (1 − mig ÷ migMax) × 2.5 (TinyPedal's reading).
                 "mig": cp(v.mMigration), "migMax": cp(v.mMigrationMax), "arbF": cp(v.mFrontAntiSway), "arbFMax": cp(v.mFrontAntiSwayMax),
                 "arbR": cp(v.mRearAntiSway), "arbRMax": cp(v.mRearAntiSwayMax), "regen": cp(v.mRegen),
                 "motor": cp(v.mElectricBoostMotorState), "battery": cp(v.mBatteryChargeFraction), "motorT": cp(v.mElectricBoostMotorTemperature),
                 "motorWaterT": cp(v.mElectricBoostWaterTemperature), "lc": cp(v.mLiftAndCoastProgress) as f64 / 255.0,
                 "limiter": cp(v.mSpeedLimiter) != 0, "lights": cp(v.mHeadlights) != 0, "water": cp(v.mEngineWaterTemp), "oil": cp(v.mEngineOilTemp),
                 "tl": tl_points(&si, &v) },
        "grid": grid,
        "rest": rest,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::{FakeSource, Source};
    #[test]
    fn frames_from_the_fake_car() {
        let mut f = FakeSource::new();
        let o = f.read().expect("fake data");
        let b = fast_frame(&o, 7).expect("player car");
        assert_eq!(b.len(), FAST_LEN);
        assert_eq!(b[0], 1);
        assert_eq!(b[1], 1);
        assert_eq!(u32::from_le_bytes(b[4..8].try_into().unwrap()), 7);
        let speed = f32::from_le_bytes(b[36..40].try_into().unwrap());
        assert!(speed > 10.0, "speed {speed}");
        // v0.1.28: acceleration x, y, z at 76, 80, 84 (the frame was 76 bytes before)
        let (ax, az) = (f32::from_le_bytes(b[76..80].try_into().unwrap()), f32::from_le_bytes(b[84..88].try_into().unwrap()));
        let (_, v) = player(&o).unwrap();
        assert_eq!((ax, az), ({ v.mLocalAccel }.x as f32, { v.mLocalAccel }.z as f32));
        let c = cars_frame(&o);
        assert_eq!(c[1], 2);
        let n = u16::from_le_bytes([c[2], c[3]]) as usize;
        assert_eq!(c.len(), 4 + 16 * n);
        // positions come from telemetry (fake telemetry is offset by +0.5 m from timing)
        let x0 = f32::from_le_bytes(c[8..12].try_into().unwrap()) as f64;
        let sx = o.scoring.vehScoringInfo[0].mPos.x;
        assert!((x0 - (sx + 0.5)).abs() < 1e-3, "cars frame should use telemetry position");
        let s = slow_json(&o).unwrap();
        assert_eq!(s["grid"].as_array().unwrap().len(), n);
        assert_eq!(s["session"]["track"], "Test Ring");
        assert!(s.to_string().len() < 16000);
    }
    #[test]
    fn v0135_fields() {
        let mut f = FakeSource::new();
        let o = f.read().unwrap();
        let s = slow_json(&o).unwrap();
        let c = &s["car"];
        assert_eq!((c["mig"].as_u64(), c["migMax"].as_u64(), c["arbF"].as_u64(), c["arbFMax"].as_u64(), c["arbR"].as_u64()), (Some(3), Some(10), Some(4), Some(8), Some(5)));
        assert_eq!(c["regen"].as_f64(), Some(200.0));
        assert!((c["water"].as_f64().unwrap() - 88.5).abs() < 1e-9 && (c["oil"].as_f64().unwrap() - 101.2).abs() < 1e-9);
        assert_eq!(c["tl"].as_f64(), Some(1.5), "3 steps, 2 steps a point");
        assert_eq!(s["session"]["tlMax"].as_f64(), Some(4.0), "8 steps a penalty");
        let inner = c["wheels"][0]["inner"].as_array().unwrap();
        assert!((inner[1].as_f64().unwrap() - (360.0 - K)).abs() < 1e-9, "inner layer, middle, °C");
        let g = &s["grid"][3];
        assert_eq!((g["qual"].as_i64(), g["finish"].as_i64()), (Some(5), Some(0)));
        assert_eq!(g["lapsNow"].as_i64(), g["laps"].as_i64(), "the fake car's two lap counts agree");
        // no track limits in the session → no points, no max
        let mut o2 = f.read().unwrap();
        o2.scoring.scoringInfo.mTrackLimitsStepsPerPoint = 0;
        let s2 = slow_json(&o2).unwrap();
        assert!(s2["car"]["tl"].is_null() && s2["session"]["tlMax"].is_null());
        // telemetry's lap count ahead of timing's: lapsNow takes the higher
        let mut o3 = f.read().unwrap();
        let k = o3.telemetry.telemInfo.iter().position(|t| { t.mID } == { o3.scoring.vehScoringInfo[2].mID }).unwrap();
        o3.telemetry.telemInfo[k].mLapNumber = { o3.scoring.vehScoringInfo[2].mTotalLaps } as i32 + 1;
        let s3 = slow_json(&o3).unwrap();
        assert_eq!(s3["grid"][2]["lapsNow"].as_i64().unwrap(), s3["grid"][2]["laps"].as_i64().unwrap() + 1);
    }
    #[test]
    fn time_scale_like_tinypedal() {
        let mut t = TimeScale::default();
        assert_eq!(t.update(100.0, 50000.0), None);
        assert_eq!(t.update(103.0, 50012.0), None, "under 5 s: not yet");
        assert_eq!(t.update(110.0, 50040.0), Some(4), "40 s of day in 10 s");
        assert_eq!(t.update(120.0, 50050.0), Some(1));
        let mut m = TimeScale::default();
        m.update(0.0, 86390.0);
        assert_eq!(m.update(10.0, 30.0), Some(4), "past midnight");
        assert_eq!(m.update(5.0, 40.0), None, "session restarted");
    }
    #[test]
    fn lock_detection() {
        let mut f = FakeSource::new();
        let o = f.read().unwrap();
        let (_, mut v) = player(&o).unwrap();
        v.mLocalVel.z = 50.0; v.mUnfilteredBrake = 1.0;
        for w in v.mWheels.iter_mut() { w.mStaticUndeflectedRadius = 34; w.mRotation = 50.0 / 0.34; }
        assert_eq!(wheel_locks(&v), 0);
        v.mWheels[0].mRotation = 5.0; // front left nearly stopped
        assert_eq!(wheel_locks(&v), 1);
        v.mUnfilteredBrake = 0.0;
        assert_eq!(wheel_locks(&v), 0, "no brake, no lock flag");
    }
}
