// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! Automation (oxiguitar-ai#26): three hidden tools other plugins and the
//! command line run with options, in no menu. Nothing runs unless asked.
//!
//! - `amp` sets what the Track tab's Amp Model section sets, on any guitar
//!   or bass track: on or off, the model, the cabinet, the levels. One
//!   change the user can undo per track (`Host::set_track_settings_of`).
//! - `amp-change` puts an amp change (#44) on a beat, changes one, or takes
//!   it off, as the palette's Amp Change does: the first beat `where` names
//!   on each track, one step the user can undo for the whole run.
//! - `amps` says what can be picked (the models and cabinet responses in
//!   the nam folder, the built-in cabinets) and what each track has, its
//!   changes included, as JSON.
//!
//! Tracks are named as the core's tools name them: by number from 1, by
//! name (letter case aside), or `"all"`; absent, the caret's track. A model
//! or cabinet is named by its path in the nam folder, its file name, or a
//! part of it that only one file has.

use oxiguitar_plugin::score::Score;
use oxiguitar_plugin::serde_json::{Map, Value, json};
use oxiguitar_plugin::{Error, ErrorKind, Host, Tool, automation};

use crate::changes;
use crate::files::{self, Found};
use crate::preferred::{self, Preferences};
use crate::settings::{Cabinet, LEVELS, Track};

/// The automation tool that sets amp changes.
pub(crate) const AMP_CHANGE: &str = "amp-change";

/// The tool `amp`.
#[derive(Debug)]
pub(crate) struct Amp {
    pub(crate) host: Host,
}

/// The tool `amps`.
#[derive(Debug)]
pub(crate) struct Amps {
    pub(crate) host: Host,
}

/// The tool `amp-change`.
#[derive(Debug)]
pub(crate) struct AmpChange {
    pub(crate) host: Host,
}

fn invalid(why: impl Into<String>) -> Error {
    Error::new(ErrorKind::Invalid, why)
}

/// What the nam folder holds.
fn found(host: &Host) -> Found {
    crate::folder(host)
        .as_deref()
        .map(files::find)
        .unwrap_or_default()
}

/// The preferred models (#39).
fn preferences(host: &Host) -> Result<Preferences, Error> {
    Ok(Preferences::from_settings(&host.settings()?))
}

/// The open score, or why there is none.
fn score(host: &Host) -> Result<Score, Error> {
    host.score()?
        .map(|(_, s)| s)
        .ok_or_else(|| invalid("no score is open"))
}

/// Whether NAM plays track `t` (the manifest's `plays`: fretted and
/// fretless instruments, never drums).
pub(crate) fn plays(t: &oxiguitar_plugin::score::Track) -> bool {
    !t.instrument.percussion && t.staves.first().is_some_and(|s| !s.tuning.is_empty())
}

/// The tracks `value` names (from 0), as the core's tools name them;
/// absent, the caret's.
fn tracks(host: &Host, score: &Score, value: Option<&Value>) -> Result<Vec<usize>, Error> {
    automation::tracks(score, value, host.selection()?).map_err(invalid)
}

/// The one of `paths` that `name` names: its path, its file name (with or
/// without the extension), or a part only it has, letter case aside.
fn pick<'a>(paths: &'a [String], name: &str, what: &str) -> Result<&'a str, Error> {
    let lower = name.trim().to_lowercase();
    let file = |p: &str| p.rsplit('/').next().unwrap_or(p).to_lowercase();
    let stem = |p: &str| {
        let f = file(p);
        f.rsplit_once('.').map_or(f.clone(), |(s, _)| s.to_owned())
    };
    let tiers: [&dyn Fn(&str) -> bool; 3] = [
        &|p| p.to_lowercase() == lower,
        &|p| file(p) == lower || stem(p) == lower,
        &|p| p.to_lowercase().contains(&lower),
    ];
    for matches in tiers {
        let hits: Vec<&String> = paths.iter().filter(|p| matches(p)).collect();
        match hits.as_slice() {
            [one] => return Ok(one),
            [] => continue,
            many => {
                let list: Vec<&str> = many.iter().map(|s| s.as_str()).collect();
                return Err(invalid(format!(
                    "{name:?} names several {what}s: {}; give more of the name",
                    list.join(", ")
                )));
            }
        }
    }
    Err(invalid(if paths.is_empty() {
        format!("the nam folder holds no {what}")
    } else {
        format!(
            "no {what} in the nam folder is named {name:?}; amps lists them ({} in all)",
            paths.len()
        )
    }))
}

/// The cabinet `name` names: "auto", "none", a built-in one by its name or
/// title, or a response in the nam folder.
fn cabinet(found: &Found, name: &str) -> Result<Cabinet, Error> {
    let lower = name.trim().to_lowercase();
    match lower.as_str() {
        "auto" | "" => return Ok(Cabinet::Auto),
        "none" => return Ok(Cabinet::None),
        _ => {}
    }
    let built_in = lower.strip_prefix("built-in:").unwrap_or(&lower);
    if let Some((n, _)) = crate::BUILT_IN
        .iter()
        .find(|(n, _)| *n == built_in || crate::built_in_title(n).to_lowercase() == built_in)
    {
        return Ok(Cabinet::BuiltIn((*n).into()));
    }
    pick(&found.responses, name, "cabinet response").map(|f| Cabinet::File(f.into()))
}

/// What the cabinet is called in the options and in `amps`.
fn cabinet_name(c: &Cabinet) -> String {
    match c {
        Cabinet::Auto => "auto".into(),
        Cabinet::None => "none".into(),
        Cabinet::BuiltIn(n) => format!("built-in:{n}"),
        Cabinet::File(f) => f.clone(),
    }
}

/// What `amp` and `amp-change` set: each option given, checked.
#[derive(Debug, Default)]
struct Edits {
    on: Option<bool>,
    model: Option<Option<String>>,
    cabinet: Option<Cabinet>,
    input: Option<f32>,
    output: Option<f32>,
}

impl Edits {
    /// The amp options of `o`, with the models and responses `found`.
    fn of(o: &Map<String, Value>, found: &Found) -> Result<Edits, Error> {
        let on = match o.get("on") {
            None => None,
            Some(Value::Bool(b)) => Some(*b),
            Some(_) => return Err(invalid("\"on\" is true or false")),
        };
        let model = match o.get("model") {
            None => None,
            Some(Value::Null) => Some(None),
            Some(Value::String(s))
                if s.trim().is_empty() || s.trim().eq_ignore_ascii_case("none") =>
            {
                Some(None)
            }
            Some(Value::String(s)) => Some(Some(pick(&found.models, s, "amp model")?.to_owned())),
            Some(_) => {
                return Err(invalid(
                    "\"model\" is a model's name or path, or null for none",
                ));
            }
        };
        let cab = match o.get("cabinet") {
            None => None,
            Some(Value::String(s)) => Some(cabinet(found, s)?),
            Some(_) => {
                return Err(invalid(
                    "\"cabinet\" is \"auto\", \"none\", a built-in cabinet or a response's name",
                ));
            }
        };
        let level = |key: &str| -> Result<Option<f32>, Error> {
            match o.get(key) {
                None => Ok(None),
                Some(v) => match v.as_f64() {
                    Some(db) if (f64::from(LEVELS.0)..=f64::from(LEVELS.1)).contains(&db) => {
                        Ok(Some(db as f32))
                    }
                    _ => Err(invalid(format!(
                        "{key:?} is a level in dB from {} to {}",
                        LEVELS.0, LEVELS.1
                    ))),
                },
            }
        };
        Ok(Edits {
            on,
            model,
            cabinet: cab,
            input: level("input")?,
            output: level("output")?,
        })
    }

    /// Whether it sets anything.
    fn any(&self) -> bool {
        self.on.is_some()
            || self.model.is_some()
            || self.cabinet.is_some()
            || self.input.is_some()
            || self.output.is_some()
    }

    /// Sets them on `s`.
    fn apply(&self, s: &mut Track) {
        if let Some(v) = self.on {
            s.on = v;
        }
        if let Some(v) = &self.model {
            s.model.clone_from(v);
            // Picking a model is asking to hear it.
            if v.is_some() && self.on.is_none() {
                s.on = true;
            }
        }
        if let Some(v) = &self.cabinet {
            s.cabinet = v.clone();
        }
        if let Some(v) = self.input {
            s.input = v;
        }
        if let Some(v) = self.output {
            s.output = v;
        }
    }
}

/// What a track's settings `s` say, for a report.
fn summary(s: &Track) -> String {
    format!(
        "{}, {}, cabinet {}, in {:+} dB, out {:+} dB",
        if s.on { "on" } else { "off" },
        s.model.as_deref().unwrap_or("no model"),
        cabinet_name(&s.cabinet),
        s.input,
        s.output
    )
}

/// `s` as `amps` lists it.
fn listed(s: &Track) -> Value {
    json!({
        "on": s.on,
        "model": s.model,
        "cabinet": cabinet_name(&s.cabinet),
        "input": s.input,
        "output": s.output,
    })
}

impl Tool for Amp {
    fn run(&self, options: Option<&Value>) -> Result<String, Error> {
        let Some(Value::Object(o)) = options else {
            return Err(invalid(
                "amp runs with options, such as {\"track\": \"Rhythm\", \"on\": true, \"model\": \"Marshall\"}",
            ));
        };
        const KEYS: [&str; 6] = ["track", "on", "model", "cabinet", "input", "output"];
        if let Some(k) = o.keys().find(|k| !KEYS.contains(&k.as_str())) {
            return Err(invalid(format!(
                "unknown option {k:?}; the options are {}",
                KEYS.join(", ")
            )));
        }
        if o.keys().all(|k| k == "track") {
            return Err(invalid(
                "amp needs something to set: on, model, cabinet, input, output",
            ));
        }
        let score = score(&self.host)?;
        let found = found(&self.host);
        let edits = Edits::of(o, &found)?;
        let all = o.get("track").is_some_and(|t| {
            t.as_str()
                .is_some_and(|s| s.trim().eq_ignore_ascii_case("all"))
        });
        let preferences = preferences(&self.host)?;
        let nam = crate::folder(&self.host);
        let mut done = Vec::new();
        for t in tracks(&self.host, &score, o.get("track"))? {
            let Some(track) = score.tracks.get(t) else {
                continue;
            };
            if !plays(track) {
                // "all" means every track NAM plays.
                if all {
                    continue;
                }
                return Err(invalid(format!(
                    "track {} {:?} is no guitar or bass: NAM plays fretted and fretless tracks",
                    t + 1,
                    track.name
                )));
            }
            let mut map: Map<String, Value> = self.host.track_settings(t as u32)?;
            // A track keeping no amp of its own changes from what it plays.
            let mut s = preferred::effective(&map, track, &preferences, nam.as_deref());
            edits.apply(&mut s);
            s.write(&mut map);
            self.host.set_track_settings_of(t as u32, &map)?;
            done.push(format!("track {} {:?}: {}", t + 1, track.name, summary(&s)));
        }
        if done.is_empty() {
            return Err(invalid("no guitar or bass track to set"));
        }
        Ok(format!("Amp: {}.", done.join("; ")))
    }
}

impl Tool for Amps {
    fn run(&self, options: Option<&Value>) -> Result<String, Error> {
        if let Some(Value::Object(o)) = options
            && let Some(k) = o.keys().next()
        {
            return Err(invalid(format!("unknown option {k:?}: amps takes none")));
        }
        let found = found(&self.host);
        let mut cabinets = vec![json!("auto"), json!("none")];
        cabinets.extend(
            crate::BUILT_IN
                .iter()
                .map(|(n, _)| json!(format!("built-in:{n}"))),
        );
        cabinets.extend(found.responses.iter().map(|r| json!(r)));
        let mut out = json!({
            "models": found.models,
            "cabinets": cabinets,
            "levels_db": [LEVELS.0, LEVELS.1],
        });
        if let Some((_, score)) = self.host.score()? {
            let preferences = preferences(&self.host)?;
            let nam = crate::folder(&self.host);
            let mut tracks = Vec::new();
            for (i, t) in score.tracks.iter().enumerate().filter(|(_, t)| plays(t)) {
                let own = self.host.track_settings(i as u32)?;
                let s = preferred::effective(&own, t, &preferences, nam.as_deref());
                let mut entry = listed(&s);
                entry["track"] = json!(i + 1);
                entry["name"] = json!(t.name);
                entry["changes"] = Value::Array(track_changes(t));
                tracks.push(entry);
            }
            out["tracks"] = Value::Array(tracks);
        }
        Ok(out.to_string())
    }
}

/// Track `t`'s amp changes, in score order, each with its place from 1.
fn track_changes(t: &oxiguitar_plugin::score::Track) -> Vec<Value> {
    let mut out = Vec::new();
    for (si, staff) in t.staves.iter().enumerate() {
        for (bi, bar) in staff.bars.iter().enumerate() {
            for (vi, voice) in bar.voices.iter().enumerate() {
                for (ki, beat) in voice.beats.iter().enumerate() {
                    if let Some(c) = changes::of(beat) {
                        let mut entry = listed(&c);
                        entry["staff"] = json!(si + 1);
                        entry["bar"] = json!(bi + 1);
                        entry["voice"] = json!(vi + 1);
                        entry["beat"] = json!(ki + 1);
                        out.push(entry);
                    }
                }
            }
        }
    }
    out
}

impl Tool for AmpChange {
    fn run(&self, options: Option<&Value>) -> Result<String, Error> {
        let Some(Value::Object(o)) = options else {
            return Err(invalid(
                "amp-change runs with options, such as {\"where\": {\"track\": \"Lead\", \"bars\": 9}, \"model\": \"Marshall\"}",
            ));
        };
        const KEYS: [&str; 7] = [
            "where", "remove", "on", "model", "cabinet", "input", "output",
        ];
        if let Some(k) = o.keys().find(|k| !KEYS.contains(&k.as_str())) {
            return Err(invalid(format!(
                "unknown option {k:?}; the options are {}",
                KEYS.join(", ")
            )));
        }
        let remove = match o.get("remove") {
            None => false,
            Some(Value::Bool(b)) => *b,
            Some(_) => return Err(invalid("\"remove\" is true or false")),
        };
        let found = found(&self.host);
        let edits = Edits::of(o, &found)?;
        if remove == edits.any() {
            return Err(invalid(if remove {
                "remove takes the change off: give no amp options with it"
            } else {
                "amp-change needs something to set (on, model, cabinet, input, output), or remove"
            }));
        }
        let (revision, mut score) = self
            .host
            .score()?
            .ok_or_else(|| invalid("no score is open"))?;
        let selection = self.host.selection()?;
        let places = automation::Where::of(o)
            .and_then(|w| w.beats(&score, selection))
            .map_err(invalid)?;
        let preferences = preferences(&self.host)?;
        let nam = crate::folder(&self.host);
        let mut done: Vec<String> = Vec::new();
        let mut seen = Vec::new();
        for p in places {
            // The first beat named on each track.
            if seen.contains(&p.track) {
                continue;
            }
            seen.push(p.track);
            let Some(track) = score.tracks.get(p.track) else {
                continue;
            };
            if !plays(track) {
                continue;
            }
            let own = self.host.track_settings(p.track as u32)?;
            let start = preferred::effective(&own, track, &preferences, nam.as_deref());
            let name = track.name.clone();
            let Some(beat) = changes::beat_mut(&mut score, &p) else {
                continue;
            };
            let at = format!(
                "track {} {:?}, bar {}, beat {}",
                p.track + 1,
                name,
                p.bar + 1,
                p.beat + 1
            );
            if remove {
                if changes::of(beat).is_some() {
                    changes::write(beat, None);
                    done.push(format!("{at}: removed"));
                }
                continue;
            }
            let mut s = changes::of(beat).unwrap_or(start);
            edits.apply(&mut s);
            changes::write(beat, Some(&s));
            done.push(format!("{at}: {}", summary(&s)));
        }
        if done.is_empty() {
            return Err(invalid(if remove {
                "no amp change there to remove"
            } else {
                "no beat of a guitar or bass track there"
            }));
        }
        self.host.apply(
            revision,
            if remove {
                "Remove Amp Change"
            } else {
                "Amp Change"
            },
            score,
        )?;
        Ok(format!("Amp change: {}.", done.join("; ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Track;

    #[test]
    fn models_and_cabinets_are_found_by_path_file_or_part() {
        let paths: Vec<String> = [
            "Amps/Marshall JCM800.nam",
            "Amps/Twin.nam",
            "Bass/Ampeg SVT.nam",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        assert_eq!(
            pick(&paths, "amps/twin.nam", "amp model").unwrap(),
            "Amps/Twin.nam"
        );
        assert_eq!(pick(&paths, "twin", "amp model").unwrap(), "Amps/Twin.nam");
        assert_eq!(
            pick(&paths, "marshall", "amp model").unwrap(),
            "Amps/Marshall JCM800.nam"
        );
        assert!(
            pick(&paths, "amp", "amp model")
                .unwrap_err()
                .to_string()
                .contains("several")
        );
        assert!(
            pick(&paths, "Vox", "amp model")
                .unwrap_err()
                .to_string()
                .contains("amps lists")
        );
        let found = Found {
            models: paths,
            responses: vec!["Cabs/4x12.wav".into()],
        };
        assert_eq!(cabinet(&found, "none").unwrap(), Cabinet::None);
        assert_eq!(
            cabinet(&found, "4x12").unwrap(),
            Cabinet::File("Cabs/4x12.wav".into())
        );
        assert_eq!(
            cabinet(&found, "built-in:evh-5150-iii").unwrap(),
            Cabinet::BuiltIn("evh-5150-iii".into())
        );
        let title = crate::built_in_title("engl-retro-tube").to_lowercase();
        assert_eq!(
            cabinet(&found, &title).unwrap(),
            Cabinet::BuiltIn("engl-retro-tube".into())
        );
    }

    use oxiguitar_plugin::api::message::{HostAnswer, HostRequest};
    use oxiguitar_plugin::{HostServices, Selection};
    use std::sync::{Arc, Mutex};

    /// A core with a guitar, a bass and drums, keeping NAM's track
    /// settings.
    struct Core {
        settings: Mutex<Vec<String>>,
        score: Mutex<Score>,
        applied: Mutex<Vec<String>>,
    }

    fn song() -> Score {
        use oxiguitar_plugin::score::{Bar, Beat, Instrument, Pitch, Staff, Track as T, Voice};
        // Two bars of two beats.
        let bars = vec![
            Bar {
                voices: vec![Voice {
                    beats: vec![Beat::default(), Beat::default()],
                }],
                ..Bar::default()
            };
            2
        ];
        let strung = |name: &str, n: usize| T {
            name: name.into(),
            staves: vec![Staff {
                tuning: vec![Pitch(40); n],
                bars: bars.clone(),
                ..Staff::default()
            }],
            ..T::default()
        };
        Score {
            master_bars: vec![Default::default(); 2],
            tracks: vec![
                strung("Lead", 6),
                strung("Bass", 4),
                T {
                    name: "Drums".into(),
                    instrument: Instrument {
                        midi_program: 0,
                        percussion: true,
                    },
                    staves: vec![Staff {
                        bars: bars.clone(),
                        ..Staff::default()
                    }],
                    ..T::default()
                },
            ],
            ..Score::default()
        }
    }

    impl HostServices for Core {
        fn request(&self, request: HostRequest<'_>) -> Result<HostAnswer<'static>, Error> {
            Ok(match request {
                HostRequest::Score => HostAnswer::Score {
                    revision: 1,
                    score: Some(Box::new(self.score.lock().unwrap().clone())),
                },
                HostRequest::Apply { name, score, .. } => {
                    self.applied.lock().unwrap().push(name);
                    *self.score.lock().unwrap() = *score;
                    HostAnswer::Done
                }
                HostRequest::Selection => HostAnswer::Selection(Some(Selection::Caret {
                    track: 1,
                    staff: 0,
                    voice: 0,
                    bar: 0,
                    beat: 0,
                    string: 1,
                })),
                HostRequest::TrackSettings { track } => {
                    HostAnswer::TrackSettings(self.settings.lock().unwrap()[track as usize].clone())
                }
                HostRequest::SetTrackSettingsOf { track, settings } => {
                    self.settings.lock().unwrap()[track as usize] = settings;
                    HostAnswer::Done
                }
                // No model preferred.
                HostRequest::Settings => HostAnswer::Settings("{}".into()),
                _ => return Err(Error::not_found("no folders here")),
            })
        }
    }

    fn host() -> (Host, Arc<Core>) {
        let core = Arc::new(Core {
            settings: Mutex::new(vec!["{}".into(); 3]),
            score: Mutex::new(song()),
            applied: Mutex::default(),
        });
        (Host::new(core.clone()), core)
    }

    #[test]
    fn amp_sets_any_tracks_amp_by_number_or_name() {
        let (host, core) = host();
        let amp = Amp { host: host.clone() };
        let run = |o: Value| amp.run(Some(&o));
        // The caret's track, the bass.
        run(json!({"on": true, "cabinet": "none", "output": -3})).unwrap();
        let bass = Track::from_text(&core.settings.lock().unwrap()[1]);
        assert!(bass.on && bass.cabinet == Cabinet::None && bass.output == -3.0);
        run(json!({"track": "lead", "on": true, "input": 6})).unwrap();
        assert!(Track::from_text(&core.settings.lock().unwrap()[0]).on);
        // All: the drums are left out.
        let report = run(json!({"track": "all", "on": false})).unwrap();
        assert!(report.contains("Lead") && report.contains("Bass") && !report.contains("Drums"));
        assert_eq!(core.settings.lock().unwrap()[2], "{}");
        for (o, says) in [
            (json!({"track": "Drums", "on": true}), "no guitar or bass"),
            (json!({"track": "Keys", "on": true}), "no track is named"),
            (json!({"track": 9, "on": true}), "there is no track 9"),
            (json!({"on": true, "gain": 2}), "unknown option"),
            (json!({"track": 1}), "something to set"),
            (json!({"input": 40}), "from -24 to 24"),
            (json!({"model": "Marshall"}), "holds no amp model"),
        ] {
            let why = run(o.clone()).unwrap_err().to_string();
            assert!(why.contains(says), "{o}: {why}");
        }
        assert!(amp.run(None).is_err());
    }

    #[test]
    fn amps_lists_what_can_be_picked_and_what_each_track_has() {
        let (host, _) = host();
        Amp { host: host.clone() }
            .run(Some(&json!({"track": 1, "on": true})))
            .unwrap();
        let text = Amps { host }.run(Some(&json!({}))).unwrap();
        let v: Value = oxiguitar_plugin::serde_json::from_str(&text).unwrap();
        assert_eq!(v["cabinets"][0], "auto");
        assert_eq!(v["cabinets"][2], "built-in:mesa-boogie-mark-v");
        assert_eq!(v["tracks"].as_array().unwrap().len(), 2);
        assert_eq!(v["tracks"][0]["on"], true);
        assert_eq!(v["tracks"][1]["name"], "Bass");
    }

    /// #44: amp-change puts a change on the first beat named on each guitar
    /// or bass track, starting from what the track plays (or the change
    /// already there), all in one step Undo takes back; remove takes it
    /// off; amps lists the changes by place.
    #[test]
    fn amp_change_sets_changes_and_removes_them() {
        let (host, core) = host();
        core.settings.lock().unwrap()[0] = r#"{"on": true, "input": 3}"#.into();
        let tool = AmpChange { host: host.clone() };
        let run = |o: Value| tool.run(Some(&o));
        let report = run(json!({"where": {"track": "all", "bars": 2}, "output": -6})).unwrap();
        assert!(report.contains("Lead") && report.contains("Bass") && !report.contains("Drums"));
        assert_eq!(*core.applied.lock().unwrap(), ["Amp Change"]);
        let beat = |t: usize, bar: usize, b: usize| {
            changes::of(
                &core.score.lock().unwrap().tracks[t].staves[0].bars[bar].voices[0].beats[b],
            )
        };
        let lead = beat(0, 1, 0).unwrap();
        assert!(lead.on && lead.input == 3.0 && lead.output == -6.0);
        assert!(beat(1, 1, 0).is_some_and(|c| !c.on && c.output == -6.0));
        assert_eq!(beat(0, 1, 1), None);
        assert_eq!(beat(0, 0, 0), None);
        // Changing it again keeps what it had.
        run(json!({"where": {"track": 1, "bars": 2}, "on": false})).unwrap();
        let lead = beat(0, 1, 0).unwrap();
        assert!(!lead.on && lead.output == -6.0);
        let text = Amps { host: host.clone() }.run(None).unwrap();
        let v: Value = oxiguitar_plugin::serde_json::from_str(&text).unwrap();
        assert_eq!(v["tracks"][0]["changes"][0]["bar"], 2);
        assert_eq!(v["tracks"][0]["changes"][0]["output"], -6.0);
        run(json!({"where": {"track": "Bass", "bars": 2}, "remove": true})).unwrap();
        assert_eq!(beat(1, 1, 0), None);
        assert_eq!(
            core.applied.lock().unwrap().last().unwrap(),
            "Remove Amp Change"
        );
        for (o, says) in [
            (
                json!({"where": {"track": "Bass", "bars": 2}, "remove": true}),
                "no amp change there",
            ),
            (json!({"remove": true, "on": true}), "no amp options"),
            (json!({"where": {"track": 1}}), "something to set"),
            (
                json!({"where": {"track": "Drums"}, "on": true}),
                "no beat of a guitar or bass",
            ),
            (json!({"gain": 1}), "unknown option"),
            (json!({"where": {"bars": 9}, "on": true}), "bars are 1 to 2"),
        ] {
            let why = run(o.clone()).unwrap_err().to_string();
            assert!(why.contains(says), "{o}: {why}");
        }
    }
}
