// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! The plugin's two windows (#39), drawn by `ui/nam.slint`:
//!
//! - **NAM Settings** (Plugins > NAM Settings…, the tool `settings`): a
//!   model list per kind of guitar and bass, "(none)" first, and "Ask to
//!   set preferred profiles". Its changes go to a draft that OK saves and
//!   Cancel or closing forgets (the plugin guide's settings window).
//! - **Preferred amp models**, shown when a score opens with guitar or
//!   bass tracks that keep no amp of their own while their instruments
//!   have a preferred model and asking is on: it lists them, and Set
//!   writes each one's preferred model into the track (kept in the
//!   score's `.oxg` file), one change Undo takes back per track. Leave
//!   writes nothing: the tracks still play through the preferred models.
//!   "Don't ask again", ticked when the window closes however it closes,
//!   turns asking off in settings.json.

use std::sync::Mutex;

use oxiguitar_plugin::serde_json::{Map, Value as Json};
use oxiguitar_plugin::{Error, Host, Tool, Value};

use crate::files::{self, Found};
use crate::preferred::{INSTRUMENTS, Preferences};

/// The settings window's view id, also its tool's.
pub(crate) const SETTINGS: &str = "settings";

/// The question's view id.
pub(crate) const ASK: &str = "ask";

/// A track the question offers to set: its index and what it would get.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Offer {
    pub(crate) track: u32,
    pub(crate) name: String,
    pub(crate) model: String,
}

/// The question while it is open.
#[derive(Debug, Default)]
struct Question {
    offers: Vec<Offer>,
    dont_ask: bool,
}

/// The settings window while it is open: the draft, and the model each of
/// the lists' lines picks (`None` for "(none)").
#[derive(Debug)]
struct Draft {
    preferences: Preferences,
    lines: Vec<Option<String>>,
}

/// The windows' side in the plugin.
#[derive(Debug)]
pub(crate) struct Windows {
    host: Host,
    draft: Mutex<Option<Draft>>,
    question: Mutex<Option<Question>>,
}

fn strings(lines: impl IntoIterator<Item = String>) -> Value {
    Value::List(lines.into_iter().map(Value::String).collect())
}

fn int(args: &[Value], at: usize) -> Option<usize> {
    match args.get(at) {
        Some(Value::Number(n)) if *n >= 0.0 && n.fract() == 0.0 => Some(*n as usize),
        _ => None,
    }
}

/// The models' lists' lines: "(none)", every model found, then a preferred
/// model no longer in the folder, marked, so opening the window keeps it.
fn lines(found: &Found, preferences: &Preferences) -> Vec<Option<String>> {
    let mut lines: Vec<Option<String>> = vec![None];
    lines.extend(found.models.iter().cloned().map(Some));
    for m in preferences.models.values() {
        if !lines.iter().any(|l| l.as_ref() == Some(m)) {
            lines.push(Some(m.clone()));
        }
    }
    lines
}

/// The settings window's properties for `draft`, with the models `found`.
fn settings_properties(draft: &Draft, found: &Found) -> Vec<(String, Value)> {
    let text = draft.lines.iter().map(|l| match l {
        None => "(none)".to_owned(),
        Some(m) if found.models.contains(m) => m.clone(),
        Some(m) => format!("{m} (missing)"),
    });
    let picked = INSTRUMENTS.iter().map(|(program, _)| {
        let model = draft.preferences.models.get(program);
        let at = draft.lines.iter().position(|l| l.as_ref() == model);
        Value::Number(at.unwrap_or(0) as f64)
    });
    vec![
        (
            "instruments".into(),
            strings(INSTRUMENTS.iter().map(|(_, n)| (*n).to_owned())),
        ),
        ("models".into(), strings(text)),
        ("picked".into(), Value::List(picked.collect())),
        ("ask".into(), Value::Bool(draft.preferences.ask)),
    ]
}

/// Changes `draft` for the settings window's callback; false when it
/// changes nothing.
fn change(draft: &mut Draft, callback: &str, args: &[Value]) -> bool {
    match callback {
        "model-chosen" => {
            let (Some(row), Some(line)) = (int(args, 0), int(args, 1)) else {
                return false;
            };
            let (Some((program, _)), Some(model)) = (INSTRUMENTS.get(row), draft.lines.get(line))
            else {
                return false;
            };
            match model {
                Some(m) => draft.preferences.models.insert(*program, m.clone()),
                None => draft.preferences.models.remove(program),
            };
            true
        }
        "ask-toggled" => match args.first() {
            Some(Value::Bool(b)) => {
                draft.preferences.ask = *b;
                true
            }
            _ => false,
        },
        _ => false,
    }
}

/// The tracks of `score` the question offers: guitars and basses NAM plays
/// that keep no amp settings of their own, whose instruments have a
/// preferred model in the nam folder `nam`. `unset` answers whether a
/// track keeps no settings of its own.
pub(crate) fn offers(
    score: &oxiguitar_plugin::score::Score,
    preferences: &Preferences,
    nam: Option<&std::path::Path>,
    mut unset: impl FnMut(u32) -> Result<bool, Error>,
) -> Result<Vec<Offer>, Error> {
    let mut out = Vec::new();
    for (i, t) in score.tracks.iter().enumerate() {
        if !crate::automation::plays(t) {
            continue;
        }
        let Some(model) = preferences.model(t.instrument.midi_program, nam) else {
            continue;
        };
        let track = i as u32;
        if unset(track)? {
            out.push(Offer {
                track,
                name: t.name.clone(),
                model: model.to_owned(),
            });
        }
    }
    Ok(out)
}

impl Windows {
    pub(crate) fn new(host: Host) -> Windows {
        Windows {
            host,
            draft: Mutex::default(),
            question: Mutex::default(),
        }
    }

    fn found(&self) -> Found {
        crate::folder(&self.host)
            .as_deref()
            .map(files::find)
            .unwrap_or_default()
    }

    fn preferences(&self) -> Result<Preferences, Error> {
        Ok(Preferences::from_settings(&self.host.settings()?))
    }

    fn save(&self, preferences: &Preferences) -> Result<(), Error> {
        let mut settings: Map<String, Json> = self.host.settings()?;
        preferences.write(&mut settings);
        self.host.set_settings(&settings)
    }

    /// A score was opened: asks about its tracks that keep no amp of their
    /// own, when there are any and asking is on. The score is asked for
    /// only then, once.
    pub(crate) fn score_opened(&self) -> Result<(), Error> {
        let preferences = self.preferences()?;
        if !preferences.ask || preferences.models.is_empty() {
            return Ok(());
        }
        let Some((_, score)) = self.host.score()? else {
            return Ok(());
        };
        let nam = crate::folder(&self.host);
        let offers = offers(&score, &preferences, nam.as_deref(), |t| {
            self.host.track_settings(t).map(|m| m.is_empty())
        })?;
        if offers.is_empty() {
            return Ok(());
        }
        let lines = offers
            .iter()
            .map(|o| format!("{}. {}: {}", o.track + 1, o.name, o.model));
        self.host.set_view(
            ASK,
            vec![
                ("tracks".into(), strings(lines)),
                ("dont-ask".into(), Value::Bool(false)),
            ],
        )?;
        *self.question.lock().unwrap_or_else(|e| e.into_inner()) = Some(Question {
            offers,
            dont_ask: false,
        });
        self.host.show_view(ASK)
    }

    /// The question is answered or closed: sets the tracks when `set`, and
    /// keeps "Don't ask again". Once: a window the plugin closes may still
    /// be told it closed.
    fn answered(&self, set: bool) -> Result<(), Error> {
        let Some(q) = self
            .question
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        else {
            return Ok(());
        };
        if set && let Some((_, score)) = self.host.score()? {
            let preferences = self.preferences()?;
            let nam = crate::folder(&self.host);
            for o in &q.offers {
                // The user may have set the track, or changed its
                // instrument, since the question opened: theirs wins.
                let Some(t) = score.tracks.get(o.track as usize) else {
                    continue;
                };
                if !self.host.track_settings(o.track)?.is_empty() {
                    continue;
                }
                if let Some(track) = preferences.track(t.instrument.midi_program, nam.as_deref()) {
                    let mut map = Map::new();
                    track.write(&mut map);
                    self.host.set_track_settings_of(o.track, &map)?;
                }
            }
        }
        if q.dont_ask {
            let mut preferences = self.preferences()?;
            preferences.ask = false;
            self.save(&preferences)?;
        }
        Ok(())
    }

    pub(crate) fn callback(&self, view: &str, callback: &str, args: &[Value]) -> Result<(), Error> {
        match (view, callback) {
            (ASK, "dont-ask-toggled") => {
                if let (Some(Value::Bool(b)), Some(q)) = (
                    args.first(),
                    self.question
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .as_mut(),
                ) {
                    q.dont_ask = *b;
                }
                Ok(())
            }
            (ASK, "set" | "leave") => {
                let answered = self.answered(callback == "set");
                self.host.close_view(ASK)?;
                answered
            }
            (SETTINGS, "ok") => {
                let draft = self.draft.lock().unwrap_or_else(|e| e.into_inner()).take();
                if let Some(d) = draft {
                    self.save(&d.preferences)?;
                }
                self.host.close_view(SETTINGS)
            }
            (SETTINGS, "cancel") => {
                *self.draft.lock().unwrap_or_else(|e| e.into_inner()) = None;
                self.host.close_view(SETTINGS)
            }
            (SETTINGS, _) => {
                let found = self.found();
                let properties = {
                    let mut draft = self.draft.lock().unwrap_or_else(|e| e.into_inner());
                    let Some(d) = draft.as_mut() else {
                        return Ok(());
                    };
                    if !change(d, callback, args) {
                        return Ok(());
                    }
                    settings_properties(d, &found)
                };
                self.host.set_view(SETTINGS, properties)
            }
            _ => Ok(()),
        }
    }

    pub(crate) fn closed(&self, view: &str) -> Result<(), Error> {
        match view {
            ASK => self.answered(false),
            SETTINGS => {
                *self.draft.lock().unwrap_or_else(|e| e.into_inner()) = None;
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

impl Tool for Windows {
    /// Opens NAM Settings from what is saved.
    fn run(&self, _options: Option<&Json>) -> Result<String, Error> {
        let preferences = self.preferences()?;
        let found = self.found();
        let draft = Draft {
            lines: lines(&found, &preferences),
            preferences,
        };
        self.host
            .set_view(SETTINGS, settings_properties(&draft, &found))?;
        *self.draft.lock().unwrap_or_else(|e| e.into_inner()) = Some(draft);
        self.host.show_view(SETTINGS)?;
        Ok(String::new())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use oxiguitar_plugin::HostServices;
    use oxiguitar_plugin::api::message::{HostAnswer, HostRequest};
    use oxiguitar_plugin::score::{Instrument, Pitch, Score, Staff, Track as T};

    use super::*;
    use crate::settings::Track;

    /// A core with a score, a nam folder, settings.json's object for the
    /// plugin, each track's NAM settings, and the views shown and set.
    struct Core {
        nam: std::path::PathBuf,
        settings: Mutex<String>,
        tracks: Mutex<Vec<String>>,
        shown: Mutex<Vec<String>>,
        views: Mutex<BTreeMap<String, Vec<(String, Value)>>>,
    }

    fn song() -> Score {
        let strung = |name: &str, program: u8, n: usize| T {
            name: name.into(),
            instrument: Instrument {
                midi_program: program,
                percussion: false,
            },
            staves: vec![Staff {
                tuning: vec![Pitch(40); n],
                ..Staff::default()
            }],
            ..T::default()
        };
        Score {
            tracks: vec![
                strung("Rhythm", 29, 6),
                strung("Lead", 29, 6),
                strung("Bass", 33, 4),
                strung("Acoustic", 25, 6),
                T {
                    name: "Drums".into(),
                    instrument: Instrument {
                        midi_program: 29,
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
            use oxiguitar_plugin::api::message::FolderPlaces;
            Ok(match request {
                HostRequest::Score => HostAnswer::Score {
                    revision: 1,
                    score: Some(Box::new(song())),
                },
                HostRequest::Folder { .. } => HostAnswer::Folder(FolderPlaces {
                    user: self.nam.to_string_lossy().into_owned(),
                    others: Vec::new(),
                }),
                HostRequest::Settings => {
                    HostAnswer::Settings(self.settings.lock().unwrap().clone())
                }
                HostRequest::SetSettings { json } => {
                    *self.settings.lock().unwrap() = json;
                    HostAnswer::Done
                }
                HostRequest::TrackSettings { track } => {
                    HostAnswer::TrackSettings(self.tracks.lock().unwrap()[track as usize].clone())
                }
                HostRequest::SetTrackSettingsOf { track, settings } => {
                    self.tracks.lock().unwrap()[track as usize] = settings;
                    HostAnswer::Done
                }
                HostRequest::SetView { view, properties } => {
                    let mut views = self.views.lock().unwrap();
                    let kept = views.entry(view).or_default();
                    for (name, value) in properties {
                        kept.retain(|(n, _)| *n != name);
                        kept.push((name, value));
                    }
                    HostAnswer::Done
                }
                HostRequest::ShowView { view } => {
                    self.shown.lock().unwrap().push(view);
                    HostAnswer::Done
                }
                HostRequest::CloseView { .. } => HostAnswer::Done,
                other => panic!("unexpected {other:?}"),
            })
        }
    }

    /// A nam folder with `models`, the plugin's settings `settings`, and a
    /// score whose tracks keep `tracks`.
    fn core(tag: &str, models: &[&str], settings: &str, tracks: &[&str]) -> Arc<Core> {
        let nam = std::env::temp_dir().join(format!(
            "oxiguitar-nam-dialogs-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&nam);
        for m in models {
            let path = nam.join(m);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "{}").unwrap();
        }
        std::fs::create_dir_all(&nam).unwrap();
        Arc::new(Core {
            nam,
            settings: Mutex::new(settings.into()),
            tracks: Mutex::new(tracks.iter().map(|s| (*s).to_owned()).collect()),
            shown: Mutex::default(),
            views: Mutex::default(),
        })
    }

    fn property(core: &Core, view: &str, name: &str) -> Value {
        let views = core.views.lock().unwrap();
        views[view]
            .iter()
            .find(|(n, _)| n == name)
            .unwrap()
            .1
            .clone()
    }

    fn saved(core: &Core) -> Preferences {
        let map: Map<String, Json> =
            oxiguitar_plugin::serde_json::from_str(&core.settings.lock().unwrap()).unwrap();
        Preferences::from_settings(&map)
    }

    const PREFERRED: &str =
        r#"{"preferred": {"29": "Amps/Plexi.nam", "33": "SVT.nam", "25": "gone.nam"}}"#;

    /// The window lists every guitar and bass with "(none)" and the models,
    /// a preferred model that is gone marked; OK keeps the draft, Cancel
    /// forgets it.
    #[test]
    fn the_settings_window_picks_a_model_per_instrument_and_ok_keeps_it() {
        let c = core("settings", &["Amps/Plexi.nam", "SVT.nam"], PREFERRED, &[]);
        let w = Windows::new(Host::new(c.clone()));
        w.run(None).unwrap();
        assert_eq!(*c.shown.lock().unwrap(), [SETTINGS]);
        let Value::List(instruments) = property(&c, SETTINGS, "instruments") else {
            panic!()
        };
        assert_eq!(instruments.len(), INSTRUMENTS.len());
        assert_eq!(
            property(&c, SETTINGS, "models"),
            strings(
                ["(none)", "Amps/Plexi.nam", "SVT.nam", "gone.nam (missing)"].map(String::from)
            )
        );
        let row = |program: u8| INSTRUMENTS.iter().position(|(p, _)| *p == program).unwrap();
        let Value::List(picked) = property(&c, SETTINGS, "picked") else {
            panic!()
        };
        assert_eq!(picked[row(29)], Value::Number(1.0));
        assert_eq!(picked[row(25)], Value::Number(3.0));
        assert_eq!(picked[row(24)], Value::Number(0.0));
        assert_eq!(property(&c, SETTINGS, "ask"), Value::Bool(true));

        let pick = |row: usize, line: usize| {
            w.callback(
                SETTINGS,
                "model-chosen",
                &[Value::Number(row as f64), Value::Number(line as f64)],
            )
            .unwrap();
        };
        pick(row(30), 1);
        pick(row(25), 0);
        pick(99, 1);
        w.callback(SETTINGS, "ask-toggled", &[Value::Bool(false)])
            .unwrap();
        // Cancel forgets.
        w.callback(SETTINGS, "cancel", &[]).unwrap();
        assert_eq!(saved(&c).models.len(), 3);
        // OK keeps, from a new opening.
        w.run(None).unwrap();
        pick(row(30), 1);
        pick(row(25), 0);
        w.callback(SETTINGS, "ask-toggled", &[Value::Bool(false)])
            .unwrap();
        w.callback(SETTINGS, "ok", &[]).unwrap();
        let p = saved(&c);
        assert_eq!(
            p.models,
            BTreeMap::from([
                (29, "Amps/Plexi.nam".into()),
                (30, "Amps/Plexi.nam".into()),
                (33, "SVT.nam".into())
            ])
        );
        assert!(!p.ask);
    }

    /// Opening a score offers the guitars and basses that keep no amp of
    /// their own and have a preferred model there; Set writes it into each,
    /// and a track set meanwhile keeps its own.
    #[test]
    fn opening_a_score_offers_the_preferred_models_and_set_writes_them() {
        let own = r#"{"on":false}"#;
        let c = core(
            "set",
            &["Amps/Plexi.nam", "SVT.nam"],
            PREFERRED,
            &["{}", own, "", "{}", "{}"],
        );
        let w = Windows::new(Host::new(c.clone()));
        w.score_opened().unwrap();
        assert_eq!(*c.shown.lock().unwrap(), [ASK]);
        // Lead has its own; the acoustic's model is gone; drums aren't
        // NAM's.
        assert_eq!(
            property(&c, ASK, "tracks"),
            strings(["1. Rhythm: Amps/Plexi.nam", "3. Bass: SVT.nam"].map(String::from))
        );
        // The rhythm is set by hand meanwhile.
        c.tracks.lock().unwrap()[0] = r#"{"on":true,"model":"SVT.nam"}"#.into();
        w.callback(ASK, "set", &[]).unwrap();
        // Told it closed, after: nothing more.
        w.closed(ASK).unwrap();
        let tracks = c.tracks.lock().unwrap().clone();
        assert_eq!(tracks[0], r#"{"on":true,"model":"SVT.nam"}"#);
        assert_eq!(tracks[1], own);
        let bass = Track::from_text(&tracks[2]);
        assert!(bass.on && bass.model.as_deref() == Some("SVT.nam"));
        assert_eq!(&tracks[3..], ["{}", "{}"]);
        assert!(saved(&c).ask);
    }

    /// Leave writes nothing; "Don't ask again", ticked when the window
    /// closes, turns asking off, and then nothing is asked.
    #[test]
    fn dont_ask_again_is_kept_however_the_question_closes() {
        let c = core("leave", &["Amps/Plexi.nam"], PREFERRED, &["{}"; 5]);
        let w = Windows::new(Host::new(c.clone()));
        w.score_opened().unwrap();
        w.callback(ASK, "leave", &[]).unwrap();
        assert!(saved(&c).ask);
        assert!(c.tracks.lock().unwrap().iter().all(|t| t == "{}"));

        w.score_opened().unwrap();
        w.callback(ASK, "dont-ask-toggled", &[Value::Bool(true)])
            .unwrap();
        // Closed with the window's own button.
        w.closed(ASK).unwrap();
        assert!(!saved(&c).ask);
        assert!(c.tracks.lock().unwrap().iter().all(|t| t == "{}"));
        w.score_opened().unwrap();
        assert_eq!(c.shown.lock().unwrap().len(), 2);
    }

    /// The file compiles as OxiGuitar compiles it, with every property and
    /// callback the windows set and hear.
    #[test]
    fn the_slint_windows_have_what_the_plugin_sets_and_hears() {
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/nam.slint");
        let compiled = oxiguitar_plugin_test::compile_ui_file(&file).unwrap();
        for (component, properties, callbacks) in [
            (
                "NamSettings",
                &["instruments", "models", "picked", "ask"][..],
                &["model-chosen", "ask-toggled", "ok", "cancel"][..],
            ),
            (
                "NamAsk",
                &["tracks", "dont-ask"][..],
                &["dont-ask-toggled", "set", "leave"][..],
            ),
        ] {
            let c = compiled
                .components
                .iter()
                .find(|c| c.name == component)
                .unwrap();
            for name in properties {
                assert!(c.properties.iter().any(|p| p == name), "{component}.{name}");
            }
            for name in callbacks {
                assert!(c.callbacks.iter().any(|p| p == name), "{component}.{name}");
            }
        }
    }

    /// Nothing preferred, or every track set: nothing is asked.
    #[test]
    fn nothing_is_asked_without_a_track_to_offer() {
        let c = core("none", &["Amps/Plexi.nam"], "{}", &["{}"; 5]);
        Windows::new(Host::new(c.clone())).score_opened().unwrap();
        let set = r#"{"on":true}"#;
        let d = core(
            "all-set",
            &["Amps/Plexi.nam", "SVT.nam"],
            PREFERRED,
            &[set; 5],
        );
        Windows::new(Host::new(d.clone())).score_opened().unwrap();
        assert!(c.shown.lock().unwrap().is_empty() && d.shown.lock().unwrap().is_empty());
    }
}
