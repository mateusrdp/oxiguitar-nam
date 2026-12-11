// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! Preferred amp models (#39): one model per kind of guitar and bass, kept
//! in the plugin's settings (settings.json, under the plugin's id):
//!
//! ```json
//! {"preferred": {"29": "Amps/Plexi.nam", "33": "Bass/SVT.nam"}, "ask": true}
//! ```
//!
//! Keys are General MIDI programs, the instruments a track names. A track
//! with no amp settings of its own (none in the score's `.oxg` file, never
//! touched in the Track tab) plays through its instrument's preferred
//! model; anything set on the track wins. `ask` (true when absent) is
//! whether opening a score offers to write the preferred models into such
//! tracks, so they are kept with the score.

use std::collections::BTreeMap;
use std::path::Path;

use oxiguitar_plugin::serde_json::{Map, Value, json};

use crate::files;
use crate::settings::Track;

/// The kinds of guitar and bass a model can be preferred for: General
/// MIDI's guitars and basses (programs 24 to 39, from 0), named as the
/// standard names them. General MIDI has no twelve-string guitar, so a
/// score's twelve-string track is one of these.
pub(crate) const INSTRUMENTS: [(u8, &str); 16] = [
    (24, "Nylon-string guitar"),
    (25, "Steel-string guitar"),
    (26, "Jazz electric guitar"),
    (27, "Clean electric guitar"),
    (28, "Muted electric guitar"),
    (29, "Overdriven guitar"),
    (30, "Distortion guitar"),
    (31, "Guitar harmonics"),
    (32, "Acoustic bass"),
    (33, "Electric bass (finger)"),
    (34, "Electric bass (pick)"),
    (35, "Fretless bass"),
    (36, "Slap bass 1"),
    (37, "Slap bass 2"),
    (38, "Synth bass 1"),
    (39, "Synth bass 2"),
];

const PREFERRED: &str = "preferred";
const ASK: &str = "ask";

/// The preferred models and whether to offer them when a score opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Preferences {
    /// The model's path in the nam folder, by program.
    pub(crate) models: BTreeMap<u8, String>,
    pub(crate) ask: bool,
}

impl Default for Preferences {
    fn default() -> Preferences {
        Preferences {
            models: BTreeMap::new(),
            ask: true,
        }
    }
}

impl Preferences {
    /// Reads them from the plugin's settings; what is of the wrong type, or
    /// names an instrument that isn't a guitar or bass, is left out
    /// (settings.json can be edited by hand).
    pub(crate) fn from_settings(settings: &Map<String, Value>) -> Preferences {
        let models = settings
            .get(PREFERRED)
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .filter_map(|(k, v)| {
                let program = k.parse::<u8>().ok()?;
                let model = v.as_str().filter(|s| !s.is_empty())?;
                INSTRUMENTS
                    .iter()
                    .any(|(p, _)| *p == program)
                    .then(|| (program, model.to_owned()))
            })
            .collect();
        Preferences {
            models,
            ask: settings.get(ASK).and_then(Value::as_bool).unwrap_or(true),
        }
    }

    /// Writes them into the plugin's settings, keeping its other keys.
    pub(crate) fn write(&self, settings: &mut Map<String, Value>) {
        let models: Map<String, Value> = self
            .models
            .iter()
            .map(|(p, m)| (p.to_string(), json!(m)))
            .collect();
        settings.insert(PREFERRED.into(), Value::Object(models));
        settings.insert(ASK.into(), json!(self.ask));
    }

    /// The model preferred for `program`, when its file is in `nam`: a
    /// model that is gone leaves the track's plain sound rather than an
    /// error at every Play.
    pub(crate) fn model(&self, program: u8, nam: Option<&Path>) -> Option<&str> {
        let model = self.models.get(&program)?;
        nam.and_then(|f| files::resolve(f, model))
            .is_some_and(|p| p.is_file())
            .then_some(model.as_str())
    }

    /// The settings a track of `program` with none of its own plays with:
    /// its preferred model, on, the rest as a new track's.
    pub(crate) fn track(&self, program: u8, nam: Option<&Path>) -> Option<Track> {
        self.model(program, nam).map(|m| Track {
            on: true,
            model: Some(m.to_owned()),
            ..Track::default()
        })
    }
}

/// What track `track` plays with: its own settings `own`, or, when it
/// keeps none, its instrument's preferred model.
pub(crate) fn effective(
    own: &Map<String, Value>,
    track: &oxiguitar_plugin::score::Track,
    preferences: &Preferences,
    nam: Option<&Path>,
) -> Track {
    if !own.is_empty() || track.instrument.percussion {
        return Track::from_map(own);
    }
    preferences
        .track(track.instrument.midi_program, nam)
        .unwrap_or_default()
}

/// A track's own settings, as text, hold nothing: the score keeps no amp
/// for it.
pub(crate) fn unset(settings: &str) -> bool {
    match oxiguitar_plugin::serde_json::from_str::<Value>(settings) {
        Ok(Value::Object(map)) => map.is_empty(),
        Ok(_) | Err(_) => settings.trim().is_empty(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_round_trip_keep_other_keys_and_drop_what_is_wrong() {
        let mut settings = Map::new();
        settings.insert("later".into(), json!(1));
        assert_eq!(
            Preferences::from_settings(&settings),
            Preferences::default()
        );
        let p = Preferences {
            models: BTreeMap::from([(29, "Amps/Plexi.nam".into()), (33, "SVT.nam".into())]),
            ask: false,
        };
        p.write(&mut settings);
        assert_eq!(settings["later"], json!(1));
        assert_eq!(Preferences::from_settings(&settings), p);
        let hand: Map<String, Value> = oxiguitar_plugin::serde_json::from_str(
            r#"{"preferred": {"0": "piano.nam", "29": 5, "x": "a.nam", "30": "", "31": "h.nam"},
                "ask": "no"}"#,
        )
        .unwrap();
        assert_eq!(
            Preferences::from_settings(&hand),
            Preferences {
                models: BTreeMap::from([(31, "h.nam".into())]),
                ask: true,
            }
        );
    }

    /// A preferred model plays only while its file is in the nam folder;
    /// other instruments have none.
    #[test]
    fn a_preferred_model_plays_only_while_its_file_is_there() {
        let dir =
            std::env::temp_dir().join(format!("oxiguitar-nam-preferred-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Amps")).unwrap();
        std::fs::write(dir.join("Amps/Plexi.nam"), "{}").unwrap();
        let p = Preferences {
            models: BTreeMap::from([(29, "Amps/Plexi.nam".into()), (30, "gone.nam".into())]),
            ask: true,
        };
        let t = p.track(29, Some(&dir)).unwrap();
        assert!(t.on);
        assert_eq!(t.model.as_deref(), Some("Amps/Plexi.nam"));
        assert_eq!(p.track(30, Some(&dir)), None);
        assert_eq!(p.track(27, Some(&dir)), None);
        assert_eq!(p.track(29, None), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What a track plays with: its own settings when it has any, else
    /// its instrument's preferred model, never on drums.
    #[test]
    fn a_track_plays_its_own_settings_or_else_the_preferred_model() {
        use oxiguitar_plugin::score::{Instrument, Track as T};
        let dir =
            std::env::temp_dir().join(format!("oxiguitar-nam-effective-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Plexi.nam"), "{}").unwrap();
        let p = Preferences {
            models: BTreeMap::from([(29, "Plexi.nam".into())]),
            ask: true,
        };
        let track = |percussion| T {
            instrument: Instrument {
                midi_program: 29,
                percussion,
            },
            ..T::default()
        };
        let none = Map::new();
        let t = effective(&none, &track(false), &p, Some(&dir));
        assert!(t.on && t.model.as_deref() == Some("Plexi.nam"));
        assert_eq!(
            effective(&none, &track(true), &p, Some(&dir)),
            Track::default()
        );
        let mut own = Map::new();
        own.insert("on".into(), json!(false));
        assert_eq!(
            effective(&own, &track(false), &p, Some(&dir)),
            Track::default()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_track_without_settings_of_its_own_is_unset() {
        for text in ["", "{}", " {} ", "not json"] {
            assert_eq!(unset(text), text != "not json", "{text:?}");
        }
        assert!(!unset(r#"{"on": false}"#));
    }
}
