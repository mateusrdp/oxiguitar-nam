// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! The Track tab's section "Amp Model", for guitars and basses: the amp on
//! or off beside the model, the cabinet, and the levels before and after.
//! No captions, hints or links (mateusrdp/oxiguitar#353): where models go
//! and where to get them are the footer's advice and the manual's. Drawn by
//! `ui/nam.slint`; this side sets its properties and changes the track's
//! settings.

use std::sync::Mutex;

use oxiguitar_plugin::serde_json::{Map, Value as Json};
use oxiguitar_plugin::{Error, Host, TrackView, Ui, Value};

use crate::files::{self, Found};
use crate::preferred::Preferences;
use crate::settings::{Cabinet, LEVELS, Track};

/// The section's side in the plugin: the track's settings as the Track
/// tab holds them.
#[derive(Debug)]
pub(crate) struct Section {
    host: Host,
    settings: Mutex<Map<String, Json>>,
}

impl Section {
    pub(crate) fn new(host: Host) -> Section {
        Section {
            host,
            settings: Mutex::new(Map::new()),
        }
    }

    /// The preferred model's settings for track `index`, by its
    /// instrument; the score is asked for only when some model is
    /// preferred.
    fn preferred(&self, index: u32) -> Result<Option<Track>, Error> {
        let preferences = Preferences::from_settings(&self.host.settings()?);
        if preferences.models.is_empty() {
            return Ok(None);
        }
        let Some((_, score)) = self.host.score()? else {
            return Ok(None);
        };
        Ok(score
            .tracks
            .get(index as usize)
            .filter(|t| !t.instrument.percussion)
            .and_then(|t| {
                let nam = crate::folder(&self.host);
                preferences.track(t.instrument.midi_program, nam.as_deref())
            }))
    }

    fn found(&self) -> Found {
        crate::folder(&self.host)
            .as_deref()
            .map(files::find)
            .unwrap_or_default()
    }
}

/// The model choice's lines: "None", the model the track names when it
/// isn't there any more, then every model found; the line picked; and
/// where the found models start.
fn models(found: &Found, track: &Track) -> (Vec<String>, u32, usize) {
    let mut options = vec!["None".to_owned()];
    let picked = match &track.model {
        None => 0,
        Some(m) => match found.models.iter().position(|o| o == m) {
            Some(i) => i + 1,
            None => {
                options.push(format!("{m} (missing)"));
                1
            }
        },
    };
    let start = options.len();
    options.extend(found.models.iter().cloned());
    (options, picked as u32, start)
}

/// The cabinet choice's lines and what each picks.
fn cabinets(found: &Found) -> Vec<(String, Cabinet)> {
    let mut out = vec![
        ("From the model".to_owned(), Cabinet::Auto),
        ("None".to_owned(), Cabinet::None),
    ];
    for (name, _) in crate::BUILT_IN {
        out.push((
            format!("{} (built in)", crate::built_in_title(name)),
            Cabinet::BuiltIn(name.into()),
        ));
    }
    for r in &found.responses {
        out.push((r.clone(), Cabinet::File(r.clone())));
    }
    out
}

fn strings(lines: Vec<String>) -> Value {
    Value::List(lines.into_iter().map(Value::String).collect())
}

/// The section's properties for a track whose settings are `settings`,
/// with the models and responses `found`.
pub(crate) fn properties(settings: &Map<String, Json>, found: &Found) -> Vec<(String, Value)> {
    let t = Track::from_map(settings);
    let (model_options, model_picked, _) = models(found, &t);
    let cabs = cabinets(found);
    // A file no longer there (or a built-in one a later version dropped)
    // is shown as picked, at the end.
    let cab_picked = cabs
        .iter()
        .position(|(_, c)| *c == t.cabinet)
        .unwrap_or(cabs.len());
    let mut cab_options: Vec<String> = cabs.into_iter().map(|(n, _)| n).collect();
    if cab_picked == cab_options.len() {
        cab_options.push(match &t.cabinet {
            Cabinet::File(f) | Cabinet::BuiltIn(f) => format!("{f} (not found)"),
            Cabinet::Auto | Cabinet::None => "?".into(),
        });
    }
    vec![
        ("on".into(), Value::Bool(t.on)),
        ("models".into(), strings(model_options)),
        ("model".into(), Value::Number(f64::from(model_picked))),
        (
            "can-pick-model".into(),
            Value::Bool(!found.models.is_empty() || t.model.is_some()),
        ),
        ("cabinets".into(), strings(cab_options)),
        ("cabinet".into(), Value::Number(cab_picked as f64)),
        ("input".into(), Value::Number(f64::from(t.input))),
        ("output".into(), Value::Number(f64::from(t.output))),
        ("minimum".into(), Value::Number(f64::from(LEVELS.0))),
        ("maximum".into(), Value::Number(f64::from(LEVELS.1))),
    ]
}

fn number(args: &[Value]) -> Option<f64> {
    match args.first() {
        Some(Value::Number(n)) if n.is_finite() => Some(*n),
        _ => None,
    }
}

fn index(args: &[Value]) -> Option<usize> {
    number(args)
        .filter(|i| *i >= 0.0 && i.fract() == 0.0)
        .map(|i| i as usize)
}

/// Changes `settings` for the section's callback `callback` with `args`,
/// with the models and responses `found`; false when it changes nothing.
pub(crate) fn change(
    settings: &mut Map<String, Json>,
    found: &Found,
    callback: &str,
    args: &[Value],
) -> bool {
    let mut t = Track::from_map(settings);
    match (callback, args.first()) {
        ("switched", Some(Value::Bool(on))) => t.on = *on,
        ("model-chosen", _) => {
            let Some(i) = index(args) else {
                return false;
            };
            let (_, _, start) = models(found, &t);
            if i == 0 {
                t.model = None;
            } else if let Some(m) = i.checked_sub(start).and_then(|k| found.models.get(k)) {
                t.model = Some(m.clone());
                // Picking a model is wanting to hear it.
                t.on = true;
            } else {
                // The missing file's line: left as it is.
                return false;
            }
        }
        ("cabinet-chosen", _) => {
            match index(args).and_then(|i| cabinets(found).into_iter().nth(i)) {
                Some((_, c)) => t.cabinet = c,
                None => return false,
            }
        }
        ("input-slid", _) | ("output-slid", _) => {
            let Some(v) = number(args) else {
                return false;
            };
            let v = (((v * 2.0).round() / 2.0) as f32).clamp(LEVELS.0, LEVELS.1);
            if callback == "input-slid" {
                t.input = v;
            } else {
                t.output = v;
            }
        }
        _ => return false,
    }
    t.input = t.input.clamp(LEVELS.0, LEVELS.1);
    t.output = t.output.clamp(LEVELS.0, LEVELS.1);
    t.write(settings);
    true
}

impl Ui for Section {
    fn shown(&self, view: &str, track: Option<&TrackView>) -> Result<(), Error> {
        if view != crate::SECTION {
            return Ok(());
        }
        let mut settings: Map<String, Json> = track
            .and_then(|t| oxiguitar_plugin::serde_json::from_str(&t.settings).ok())
            .unwrap_or_default();
        // A track that keeps no amp of its own plays through its
        // instrument's preferred model (#39): the section shows that, and
        // starts from it when the user changes something.
        if let Some(t) = track
            && settings.is_empty()
            && let Some(preferred) = self.preferred(t.track.index)?
        {
            preferred.write(&mut settings);
        }
        let properties = properties(&settings, &self.found());
        *self.settings.lock().unwrap_or_else(|e| e.into_inner()) = settings;
        self.host.set_view(crate::SECTION, properties)
    }

    fn callback(&self, view: &str, callback: &str, args: Vec<Value>) -> Result<(), Error> {
        if view != crate::SECTION {
            return Ok(());
        }
        let found = self.found();
        let settings = {
            let mut settings = self.settings.lock().unwrap_or_else(|e| e.into_inner());
            if !change(&mut settings, &found, callback, &args) {
                return Ok(());
            }
            settings.clone()
        };
        self.host.set_track_settings(crate::SECTION, &settings)?;
        self.host
            .set_view(crate::SECTION, properties(&settings, &found))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_model_stays_shown_and_none_comes_first() {
        let found = Found {
            models: vec!["a.nam".into(), "b.nam".into()],
            responses: vec!["4x12.wav".into()],
        };
        let none = models(&found, &Track::default());
        assert_eq!(
            none,
            (vec!["None".into(), "a.nam".into(), "b.nam".into()], 0, 1)
        );
        let b = Track {
            model: Some("b.nam".into()),
            ..Track::default()
        };
        assert_eq!(models(&found, &b).1, 2);
        let gone = Track {
            model: Some("gone.nam".into()),
            ..Track::default()
        };
        let (lines, picked, start) = models(&found, &gone);
        assert_eq!(lines[1], "gone.nam (missing)");
        assert_eq!((picked, start), (1, 2));
        let cabs = cabinets(&found);
        assert_eq!(cabs.len(), 2 + crate::BUILT_IN.len() + 1);
        assert_eq!(cabs.last().unwrap().1, Cabinet::File("4x12.wav".into()));
    }

    fn get<'a>(p: &'a [(String, Value)], name: &str) -> &'a Value {
        &p.iter().find(|(n, _)| n == name).unwrap().1
    }

    /// Off by default; the switch turns it on; without models the list
    /// can't be opened.
    #[test]
    fn the_switch_turns_the_amp_on() {
        let found = Found::default();
        let mut settings = Map::new();
        assert_eq!(
            get(&properties(&settings, &found), "on"),
            &Value::Bool(false)
        );
        assert!(change(
            &mut settings,
            &found,
            "switched",
            &[Value::Bool(true)]
        ));
        let p = properties(&settings, &found);
        assert_eq!(get(&p, "on"), &Value::Bool(true));
        assert_eq!(get(&p, "can-pick-model"), &Value::Bool(false));
    }

    /// Picking a model turns the amp on; the levels go by half decibels
    /// within their range; what is out of range changes nothing.
    #[test]
    fn the_section_picks_the_model_the_cabinet_and_the_levels() {
        let found = Found {
            models: vec!["a.nam".into(), "b.nam".into()],
            responses: vec!["4x12.wav".into()],
        };
        let mut settings = Map::new();
        assert!(change(
            &mut settings,
            &found,
            "model-chosen",
            &[Value::Number(2.0)]
        ));
        let t = Track::from_map(&settings);
        assert_eq!((t.on, t.model.as_deref()), (true, Some("b.nam")));
        let last = (cabinets(&found).len() - 1) as f64;
        assert!(change(
            &mut settings,
            &found,
            "cabinet-chosen",
            &[Value::Number(last)]
        ));
        assert_eq!(
            Track::from_map(&settings).cabinet,
            Cabinet::File("4x12.wav".into())
        );
        assert!(change(
            &mut settings,
            &found,
            "input-slid",
            &[Value::Number(3.3)]
        ));
        assert!(change(
            &mut settings,
            &found,
            "output-slid",
            &[Value::Number(-99.0)]
        ));
        let t = Track::from_map(&settings);
        assert_eq!((t.input, t.output), (3.5, LEVELS.0));
        let before = settings.clone();
        assert!(!change(
            &mut settings,
            &found,
            "cabinet-chosen",
            &[Value::Number(99.0)]
        ));
        assert!(!change(
            &mut settings,
            &found,
            "model-chosen",
            &[Value::Number(-1.0)]
        ));
        assert!(!change(&mut settings, &found, "other", &[]));
        assert_eq!(settings, before);
        let p = properties(&settings, &found);
        assert_eq!(get(&p, "model"), &Value::Number(2.0));
        assert_eq!(get(&p, "cabinet"), &Value::Number(last));
    }

    /// #39: a track keeping no amp of its own shows its instrument's
    /// preferred model, on, and a change starts from it; a track with
    /// settings of its own shows them.
    #[test]
    fn a_track_without_its_own_amp_shows_its_preferred_model() {
        use std::sync::Arc;

        use oxiguitar_plugin::api::message::{FolderPlaces, HostAnswer, HostRequest, TrackInfo};
        use oxiguitar_plugin::score::{Instrument, Score, Track as T};
        use oxiguitar_plugin::{HostServices, InstrumentClass};

        struct Core {
            nam: std::path::PathBuf,
            view: Mutex<Vec<(String, Value)>>,
            track: Mutex<Option<String>>,
        }
        impl HostServices for Core {
            fn request(&self, request: HostRequest<'_>) -> Result<HostAnswer<'static>, Error> {
                Ok(match request {
                    HostRequest::Settings => {
                        HostAnswer::Settings(r#"{"preferred": {"29": "Plexi.nam"}}"#.into())
                    }
                    HostRequest::Folder { .. } => HostAnswer::Folder(FolderPlaces {
                        user: self.nam.to_string_lossy().into_owned(),
                        others: Vec::new(),
                    }),
                    HostRequest::Score => HostAnswer::Score {
                        revision: 1,
                        score: Some(Box::new(Score {
                            tracks: vec![T {
                                instrument: Instrument {
                                    midi_program: 29,
                                    percussion: false,
                                },
                                ..T::default()
                            }],
                            ..Score::default()
                        })),
                    },
                    HostRequest::SetView { properties, .. } => {
                        *self.view.lock().unwrap() = properties;
                        HostAnswer::Done
                    }
                    HostRequest::SetTrackSettings { settings, .. } => {
                        *self.track.lock().unwrap() = Some(settings);
                        HostAnswer::Done
                    }
                    other => panic!("unexpected {other:?}"),
                })
            }
        }
        let nam = std::env::temp_dir().join(format!(
            "oxiguitar-nam-section-preferred-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&nam);
        std::fs::create_dir_all(&nam).unwrap();
        std::fs::write(nam.join("Plexi.nam"), "{}").unwrap();
        let core = Arc::new(Core {
            nam: nam.clone(),
            view: Mutex::default(),
            track: Mutex::default(),
        });
        let section = Section::new(Host::new(core.clone()));
        let view = |settings: &str| TrackView {
            track: TrackInfo {
                index: 0,
                name: "Rhythm".into(),
                class: InstrumentClass::Fretted,
            },
            settings: settings.into(),
        };
        section.shown(crate::SECTION, Some(&view("{}"))).unwrap();
        {
            let p = core.view.lock().unwrap();
            assert_eq!(get(&p, "on"), &Value::Bool(true));
            assert_eq!(get(&p, "model"), &Value::Number(1.0));
        }
        section
            .callback(crate::SECTION, "output-slid", vec![Value::Number(-6.0)])
            .unwrap();
        let t = Track::from_text(core.track.lock().unwrap().as_deref().unwrap());
        assert!(t.on && t.model.as_deref() == Some("Plexi.nam") && t.output == -6.0);
        section
            .shown(crate::SECTION, Some(&view(r#"{"on": false}"#)))
            .unwrap();
        assert_eq!(get(&core.view.lock().unwrap(), "on"), &Value::Bool(false));
        let _ = std::fs::remove_dir_all(&nam);
    }

    /// The file compiles as OxiGuitar compiles it, with every property and
    /// callback this side uses.
    #[test]
    fn the_slint_file_has_what_the_section_sets_and_hears() {
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/nam.slint");
        let compiled = oxiguitar_plugin_test::compile_ui_file(&file).unwrap();
        let c = compiled
            .components
            .iter()
            .find(|c| c.name == "NamSection")
            .unwrap();
        for (name, _) in properties(&Map::new(), &Found::default()) {
            assert!(c.properties.contains(&name), "{name}");
        }
        for name in [
            "switched",
            "model-chosen",
            "cabinet-chosen",
            "input-slid",
            "output-slid",
        ] {
            assert!(c.callbacks.iter().any(|p| *p == name), "{name}");
        }
    }
}
