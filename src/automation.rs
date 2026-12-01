// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! Automation (oxiguitar-ai#26): two hidden tools other plugins and the
//! command line run with options, in no menu. Nothing runs unless asked.
//!
//! - `amp` sets what the Track tab's Amp Model section sets, on any guitar
//!   or bass track: on or off, the model, the cabinet, the levels. One
//!   change the user can undo per track (`Host::set_track_settings_of`).
//! - `amps` says what can be picked (the models and cabinet responses in
//!   the nam folder, the built-in cabinets) and what each track has, as
//!   JSON.
//!
//! Tracks are named as the core's tools name them: by number from 1, by
//! name (letter case aside), or `"all"`; absent, the caret's track. A model
//! or cabinet is named by its path in the nam folder, its file name, or a
//! part of it that only one file has.

use oxiguitar_plugin::score::Score;
use oxiguitar_plugin::serde_json::{Map, Value, json};
use oxiguitar_plugin::{Error, ErrorKind, Host, Selection, Tool};

use crate::files::{self, Found};
use crate::settings::{Cabinet, LEVELS, Track};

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

/// The open score, or why there is none.
fn score(host: &Host) -> Result<Score, Error> {
    host.score()?
        .map(|(_, s)| s)
        .ok_or_else(|| invalid("no score is open"))
}

/// Whether NAM plays track `t` (the manifest's `plays`: fretted and
/// fretless instruments, never drums).
fn plays(t: &oxiguitar_plugin::score::Track) -> bool {
    !t.instrument.percussion && t.staves.first().is_some_and(|s| !s.tuning.is_empty())
}

/// "1 \"Lead\", 2 \"Bass\"".
fn names(score: &Score) -> String {
    let all: Vec<String> = score
        .tracks
        .iter()
        .enumerate()
        .map(|(i, t)| format!("{} {:?}", i + 1, t.name))
        .collect();
    all.join(", ")
}

/// The tracks `value` names (from 0); absent, the caret's.
fn tracks(host: &Host, score: &Score, value: Option<&Value>) -> Result<Vec<usize>, Error> {
    let count = score.tracks.len();
    match value {
        None => {
            let track = match host.selection()? {
                Some(Selection::Caret { track, .. } | Selection::Beats { track, .. }) => track,
                Some(Selection::Bars { first_track, .. }) => first_track,
                None => return Err(invalid("no score is open")),
            };
            Ok(vec![track as usize])
        }
        Some(Value::String(s)) if s.trim().eq_ignore_ascii_case("all") => Ok((0..count).collect()),
        Some(Value::Number(n)) => match n.as_u64() {
            Some(n @ 1..) if (n as usize) <= count => Ok(vec![n as usize - 1]),
            _ => Err(invalid(format!(
                "there is no track {n}: the tracks are {}",
                names(score)
            ))),
        },
        Some(Value::String(name)) => {
            let name = name.trim();
            if let Ok(n) = name.parse::<u64>() {
                return tracks(host, score, Some(&json!(n)));
            }
            let found: Vec<usize> = (0..count)
                .filter(|&i| score.tracks[i].name.trim().eq_ignore_ascii_case(name))
                .collect();
            let found = if found.is_empty() {
                (0..count)
                    .filter(|&i| score.tracks[i].short_name.trim().eq_ignore_ascii_case(name))
                    .collect()
            } else {
                found
            };
            match found.len() {
                1 => Ok(found),
                0 => Err(invalid(format!(
                    "no track is named {name:?}; the tracks are {}",
                    names(score)
                ))),
                _ => Err(invalid(format!(
                    "{} tracks are named {name:?}: name it by number ({})",
                    found.len(),
                    names(score)
                ))),
            }
        }
        Some(_) => Err(invalid("\"track\" is a number from 1, a name, or \"all\"")),
    }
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
            Some(Value::String(s)) => Some(cabinet(&found, s)?),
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
        let (input, output) = (level("input")?, level("output")?);
        let all = o.get("track").is_some_and(|t| {
            t.as_str()
                .is_some_and(|s| s.trim().eq_ignore_ascii_case("all"))
        });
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
            let mut s = Track::from_map(&map);
            if let Some(v) = on {
                s.on = v;
            }
            if let Some(v) = &model {
                s.model.clone_from(v);
                // Picking a model is asking to hear it.
                if v.is_some() && on.is_none() {
                    s.on = true;
                }
            }
            if let Some(v) = &cab {
                s.cabinet = v.clone();
            }
            if let Some(v) = input {
                s.input = v;
            }
            if let Some(v) = output {
                s.output = v;
            }
            s.write(&mut map);
            self.host.set_track_settings_of(t as u32, &map)?;
            done.push(format!(
                "track {} {:?}: {}, {}, cabinet {}, in {:+} dB, out {:+} dB",
                t + 1,
                track.name,
                if s.on { "on" } else { "off" },
                s.model.as_deref().unwrap_or("no model"),
                cabinet_name(&s.cabinet),
                s.input,
                s.output
            ));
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
            let mut tracks = Vec::new();
            for (i, t) in score.tracks.iter().enumerate().filter(|(_, t)| plays(t)) {
                let s = Track::from_map(&self.host.track_settings(i as u32)?);
                tracks.push(json!({
                    "track": i + 1,
                    "name": t.name,
                    "on": s.on,
                    "model": s.model,
                    "cabinet": cabinet_name(&s.cabinet),
                    "input": s.input,
                    "output": s.output,
                }));
            }
            out["tracks"] = Value::Array(tracks);
        }
        Ok(out.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    use oxiguitar_plugin::HostServices;
    use oxiguitar_plugin::api::message::{HostAnswer, HostRequest};
    use std::sync::{Arc, Mutex};

    /// A core with a guitar, a bass and drums, keeping NAM's track
    /// settings.
    #[derive(Default)]
    struct Core {
        settings: Mutex<Vec<String>>,
    }

    fn song() -> Score {
        use oxiguitar_plugin::score::{Instrument, Pitch, Staff, Track as T};
        let strung = |name: &str, n: usize| T {
            name: name.into(),
            staves: vec![Staff {
                tuning: vec![Pitch(40); n],
                ..Staff::default()
            }],
            ..T::default()
        };
        Score {
            tracks: vec![
                strung("Lead", 6),
                strung("Bass", 4),
                T {
                    name: "Drums".into(),
                    instrument: Instrument {
                        midi_program: 0,
                        percussion: true,
                    },
                    staves: vec![Staff::default()],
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
                    score: Some(Box::new(song())),
                },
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
                _ => return Err(Error::not_found("no folders here")),
            })
        }
    }

    fn host() -> (Host, Arc<Core>) {
        let core = Arc::new(Core {
            settings: Mutex::new(vec!["{}".into(); 3]),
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
}
