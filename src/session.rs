//! The app's main loop: say hello, ask for coaches every 2 s, answer them, and stream telemetry.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::config;
use crate::hub::Hub;
use crate::protocol;
use crate::report::Report;
use crate::rest;
use crate::signal::{self, Door, Team};
use crate::source::Source;

#[derive(Debug, Clone, Default)]
pub struct Status {
    /// "connecting", "online", "error"
    pub state: String,
    pub name: String,
    pub team: Option<Team>,
    pub viewers: usize,
    pub lmu: bool,
    pub error: Option<String>,
    pub frames: u64,
}

async fn call(door: &Arc<dyn Door>, action: &'static str, data: Value) -> Result<Value, String> {
    let d = door.clone();
    tokio::task::spawn_blocking(move || d.call(action, data)).await.map_err(|e| e.to_string())?
}

fn set(status: &Arc<Mutex<Status>>, f: impl FnOnce(&mut Status)) {
    f(&mut status.lock().unwrap());
}

/// Runs until `stop` is set. Never panics on network errors: it reports them and retries.
pub async fn run(door: Arc<dyn Door>, mut source: Box<dyn Source>, status: Arc<Mutex<Status>>, report: Arc<Mutex<Report>>, local: crate::local::Local, stop: Arc<AtomicBool>, demo: bool) {
    let hub = Hub::new();
    // v0.1.29: the session log (own car in full, rivals' latest 10 laps), also the catch-up for pages that connect
    let journal: crate::journal::Shared = Arc::new(Mutex::new(crate::journal::Journal::new(crate::keystore::dir().join("sessions"))));
    let _ = hub.journal.set(journal.clone());
    let _ = local.journal.set(journal.clone());

    // Telemetry: read the game at 100 Hz (so the report can see LMU's own update rate), send at most
    // FAST_HZ fast frames, only when the game produced new data. Cars 10 Hz, slow data SLOW_HZ.
    let (hub_t, status_t, stop_t, report_t, door_t, journal_t) = (hub.clone(), status.clone(), stop.clone(), report.clone(), door.clone(), journal.clone());
    tokio::spawn(crate::local::serve(local.clone()));
    // LMU's web data (forecast, pit stop estimate, wear and damage): only asked while someone watches
    let live = rest::Live::default();
    let live_on = Arc::new(AtomicBool::new(false));
    {
        let (l, st, on) = (live.clone(), stop.clone(), live_on.clone());
        if demo { l.demo() } else { std::thread::spawn(move || l.run(rest::BASE.to_string(), st, on)); }
    }
    let telemetry = tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_millis(10));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let fast_gap = Duration::from_secs_f64(1.0 / config::FAST_HZ as f64) - Duration::from_millis(3);
        let (mut seq, mut last_et) = (0u32, f64::NAN);
        let (mut last_fast, mut last_cars, mut last_slow) = (Instant::now(), Instant::now(), Instant::now());
        let mut last_rest = Instant::now() - Duration::from_secs(50);
        let mut recorder = crate::recorder::Recorder::new(crate::keystore::dir().join("laps"));
        let mut alerts = crate::alerts::Alerts::new();
        // v0.1.26: each car's penalties still to serve, with their type (always on, so none are missed)
        let mut pens = crate::penalties::Penalties::with_log(crate::keystore::dir().join("penalties.log"));
        // Phase 3a: live comparison against the class best (reference line, ghost, corner verdicts)
        let mut compare = crate::compare::Compare::new();
        // v0.1.35: the session's time scale, measured from LMU's time of day
        let mut tscale = protocol::TimeScale::default();
        // v0.1.36: the track's map from one clean own lap (saved per track), and the log of local yellows
        let mut trackrec = crate::track::TrackRecorder::new(Some(crate::keystore::dir().join("tracks")));
        let mut flaglog = crate::track::FlagLog::new(Some(crate::keystore::dir().join("flags.log")));
        let mut track_rev_sent = u32::MAX;
        let (mut ref_rev_sent, mut ref_sent_at) = (u16::MAX, Instant::now() - Duration::from_secs(60));
        let door_a = door_t.clone();
        while !stop_t.load(Ordering::Relaxed) {
            tick.tick().await;
            let snap = source.read();
            let on_track = snap.as_ref().map(|o| protocol::player(o).is_some()).unwrap_or(false);
            set(&status_t, |s| s.lmu = on_track);
            let Some(o) = snap else { continue };
            report_t.lock().unwrap().observe(&o);
            let stem = journal_t.lock().unwrap().stem().map(|x| x.to_string());
            recorder.observe(&o, stem.as_deref());
            pens.observe(&o);
            { let si = o.scoring.scoringInfo; tscale.update(si.mCurrentET, si.mTimeOfDay as f64); }
            trackrec.observe(&o);
            flaglog.observe(&o, trackrec.map.as_ref());
            // a new or newly loaded map: into the catch-up (pages that connect later) and to every page watching now
            let mut track_out: Option<String> = None;
            if trackrec.rev != track_rev_sent {
                track_rev_sent = trackrec.rev;
                let m = trackrec.message();
                journal_t.lock().unwrap().track_msg = m.clone();
                track_out = m;
            }
            let verdicts = compare.observe(&o);
            // car tab alerts (migration 59): one short message per event; errors are ignored (older database)
            if let Some((level, word)) = alerts.observe(&o) {
                let d = door_a.clone();
                tokio::task::spawn_blocking(move || { let _ = d.call("alert", json!({ "level": level, "text": word })); });
            }
            if on_track && last_rest.elapsed() > Duration::from_secs(60) {
                last_rest = Instant::now();
                let r = report_t.clone();
                tokio::task::spawn_blocking(move || { let p = rest::probe(rest::BASE); r.lock().unwrap().add_rest(p); });
            }
            // the slow message (2 Hz): built whether anyone watches or not, because the session log needs it
            let mut slow_out: Option<String> = None;
            let mut fresh: Vec<String> = Vec::new();
            if on_track && last_slow.elapsed() >= Duration::from_secs_f64(1.0 / config::SLOW_HZ as f64) {
                last_slow = Instant::now();
                if let Some(mut j) = protocol::slow_json_with(&o, &live.snapshot()) {
                    // v0.1.16: this app's version and a newer one if there is one, so coaches see «update available»
                    j["app"] = serde_json::json!({ "v": config::VERSION, "new": crate::update::available().map(|r| r.version) });
                    // v0.1.26: per car, the penalties still to serve in LMU's words (oldest first); «Penalty» = type unknown
                    if let Some(g) = j["grid"].as_array_mut() {
                        for c in g.iter_mut() {
                            let name = c["name"].as_str().unwrap_or("").to_string();
                            c["pens"] = serde_json::json!(pens.of(&name));
                            // v0.1.35: incidents [with a car, with something fixed] and track-limit points, from the stream
                            c["inc"] = serde_json::json!(pens.incidents(&name));
                            c["tlp"] = serde_json::json!(pens.cut_points(&name));
                        }
                    }
                    j["session"]["timeScale"] = serde_json::json!(tscale.scale);
                    // v0.1.29: the session log; a new session → every page watching gets a fresh catch-up first
                    let mut jr = journal_t.lock().unwrap();
                    if jr.observe(&j, &o) {
                        fresh = jr.parts();
                    }
                    drop(jr);
                    slow_out = Some(j.to_string());
                }
            }
            let viewers = hub_t.connected();
            report_t.lock().unwrap().viewers(viewers);
            let mine = local.watching();
            live_on.store(viewers + mine > 0 && on_track, Ordering::Relaxed);
            if viewers == 0 && mine == 0 {
                continue;
            }
            for t in &fresh {
                local.send(crate::local::Msg::Slow(t.clone()));
                hub_t.send_slow(t).await;
            }
            // v0.1.36: the track's map, when it is new (pages connecting later get it with the catch-up)
            if let Some(t) = &track_out {
                if fresh.is_empty() {
                    local.send(crate::local::Msg::Slow(t.clone()));
                    hub_t.send_slow(t).await;
                }
            }
            if let Some(t) = &slow_out {
                local.send(crate::local::Msg::Slow(t.clone()));
                hub_t.send_slow(t).await;
            }
            if let Some((_, v)) = protocol::player(&o) {
                let et = v.mElapsedTime;
                if et != last_et && last_fast.elapsed() >= fast_gap {
                    last_et = et;
                    last_fast = Instant::now();
                    seq = seq.wrapping_add(1);
                    if let Some(f) = protocol::fast_frame(&o, seq) {
                        local.send(crate::local::Msg::Fast(f.to_vec()));
                        hub_t.send_fast(&f).await;
                        set(&status_t, |s| s.frames += 1);
                        report_t.lock().unwrap().add_frame();
                    }
                }
            }
            if last_cars.elapsed() >= Duration::from_millis(100) {
                last_cars = Instant::now();
                let c = protocol::cars_frame(&o);
                local.send(crate::local::Msg::Fast(c.clone()));
                hub_t.send_fast(&c).await;
                if let Some(r) = compare.frame() {
                    local.send(crate::local::Msg::Fast(r.to_vec()));
                    hub_t.send_fast(&r).await;
                }
            }
            // the reference (line, corners, recent verdicts): when it changes, and every 20 s for coaches who join later
            if compare.reference.is_some() && (compare.rev != ref_rev_sent || ref_sent_at.elapsed() >= Duration::from_secs(20)) {
                if let Some(j) = compare.ref_json() {
                    let t = j.to_string();
                    local.send(crate::local::Msg::Slow(t.clone()));
                    hub_t.send_slow(&t).await;
                    ref_rev_sent = compare.rev;
                    ref_sent_at = Instant::now();
                }
            }
            for v in &verdicts {
                let t = v.to_string();
                local.send(crate::local::Msg::Slow(t.clone()));
                hub_t.send_slow(&t).await;
            }
        }
    });

    // Connection setup with coaches, through the database.
    'outer: while !stop.load(Ordering::Relaxed) {
        set(&status, |s| { s.state = "connecting".into(); s.error = None; });
        let version = if demo { format!("{}-demo", config::VERSION) } else { config::VERSION.to_string() };
        let hello = match call(&door, "hello", json!({ "version": version })).await.and_then(|v| signal::parse_hello(&v)) {
            Ok(h) => h,
            Err(e) => {
                set(&status, |s| { s.state = "error".into(); s.error = Some(e); });
                for _ in 0..10 {
                    if stop.load(Ordering::Relaxed) { break 'outer; }
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
                continue;
            }
        };
        set(&status, |s| { s.state = "online".into(); s.name = hello.name.clone(); s.team = hello.team.clone(); });
        let mut after: i64 = 0;
        while !stop.load(Ordering::Relaxed) {
            match call(&door, "poll", json!({ "after": after })).await {
                Ok(v) => {
                    let (team, sigs) = signal::parse_poll(&v);
                    set(&status, |s| { s.team = team; s.error = None; s.state = "online".into(); });
                    for sg in sigs {
                        after = after.max(sg.id);
                        match sg.kind.as_str() {
                            "offer" => {
                                let reply = match hub.answer(&sg.viewer, &sg.body).await {
                                    Ok(ans) => json!({ "viewer": sg.viewer, "kind": "answer", "body": ans }),
                                    Err(e) => json!({ "viewer": sg.viewer, "kind": "bye", "body": { "reason": e } }),
                                };
                                if let Err(e) = call(&door, "send", reply).await {
                                    set(&status, |s| s.error = Some(e));
                                }
                            }
                            "bye" => hub.remove(&sg.viewer).await,
                            _ => {}
                        }
                    }
                }
                Err(e) => {
                    let restart = e.contains("No session") || e.contains("Unknown key");
                    set(&status, |s| s.error = Some(e));
                    if restart {
                        hub.close_all().await;
                        continue 'outer;
                    }
                }
            }
            set(&status, |s| s.viewers = hub.connected());
            for _ in 0..(config::POLL_SECS * 4) {
                if stop.load(Ordering::Relaxed) { break; }
                tokio::time::sleep(Duration::from_millis(250)).await;
                set(&status, |s| s.viewers = hub.connected());
            }
        }
    }
    let _ = call(&door, "bye", json!({})).await;
    hub.close_all().await;
    let _ = telemetry.await;
}
