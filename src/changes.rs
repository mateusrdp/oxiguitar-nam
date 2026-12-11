// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! Amp changes mid-song (#44). The track keeps its amp; a change on a beat
//! swaps what the track plays through from that beat on, for the rest of
//! the song or until the next change. Nothing of the track's own changes.
//!
//! - A change is the Amp Model section's settings (`settings::Track`) kept
//!   as this plugin's data on the beat (`beat.plugins["oxiguitar.nam"]`), so
//!   it is saved in the song's `.oxg` file, travels with its beat, and Undo
//!   takes it back.
//! - The palette's Plugins section has the tool "Amp Change" (the button
//!   "NAM"): on the caret's beat (the first selected one) it opens the
//!   window `NamChange`, the section's own controls over a draft, starting
//!   from the change already there or from what the track plays. OK writes
//!   it; Cancel or closing forgets it; the red X, shown when the beat has a
//!   change, removes it. Each is one step Undo takes back.
//! - The page shows a small bold "NAM" above each changed beat, drawn as
//!   block letters (a drawing's text can't be bold); clicking it opens the
//!   window on that beat.
//! - The effect (`lib.rs`) plays from `timed`: the changes in time order,
//!   repeats unrolled. Where playback starts, the change in force there
//!   plays; before the first, the track's own amp.

use std::sync::Mutex;

use oxiguitar_plugin::automation::{BeatPlace, Where};
use oxiguitar_plugin::display::{Item, Paint, PathCmd, Point};
use oxiguitar_plugin::score::{Beat, Score};
use oxiguitar_plugin::serde_json::{Map, Value as Json};
use oxiguitar_plugin::{
    DrawPlace, DrawTimes, Drawer, Drawn, Error, ErrorKind, Host, PlayedBeat, Tool, Value,
};

use crate::files::{self, Found};
use crate::preferred::{self, Preferences};
use crate::settings::Track;

/// The plugin's id: the key of its data on a beat.
pub(crate) const ID: &str = "oxiguitar.nam";

/// The palette tool's id.
pub(crate) const TOOL: &str = "change";

/// The window's view id.
pub(crate) const VIEW: &str = "change";

/// What Undo names.
const SET: &str = "Amp Change";
const REMOVE: &str = "Remove Amp Change";

fn invalid(why: impl Into<String>) -> Error {
    Error::new(ErrorKind::Invalid, why)
}

/// The change on `beat`, if it has one.
pub(crate) fn of(beat: &Beat) -> Option<Track> {
    beat.plugins.get(ID).map(|text| Track::from_text(text))
}

/// Puts `change` on `beat`, keeping keys a later version added, or takes
/// the change off when `None`.
pub(crate) fn write(beat: &mut Beat, change: Option<&Track>) {
    let Some(change) = change else {
        beat.plugins.remove(ID);
        return;
    };
    let mut map: Map<String, Json> = beat
        .plugins
        .get(ID)
        .and_then(|t| oxiguitar_plugin::serde_json::from_str(t).ok())
        .unwrap_or_default();
    change.write(&mut map);
    beat.plugins
        .insert(ID.into(), Json::Object(map).to_string());
}

/// The beat at `p` in `score`.
pub(crate) fn beat_mut<'a>(score: &'a mut Score, p: &BeatPlace) -> Option<&'a mut Beat> {
    score
        .tracks
        .get_mut(p.track)?
        .staves
        .get_mut(p.staff)?
        .bars
        .get_mut(p.bar)?
        .voices
        .get_mut(p.voice)?
        .beats
        .get_mut(p.beat)
}

/// The changes among a track's played beats, in time order: where several
/// voices change at once, the first one the player lists (the lowest
/// staff, then voice) wins.
pub(crate) fn timed(beats: &[PlayedBeat]) -> Vec<(f64, Track)> {
    let mut out: Vec<(f64, Track)> = beats
        .iter()
        .filter_map(|b| of(&b.content).map(|t| (b.start, t)))
        .collect();
    // Stable: equal times keep the player's order.
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out.dedup_by(|later, first| later.0 == first.0);
    out
}

/// The block letters' measures, in staff spaces: each letter's height,
/// width and stroke, and the gap between letters.
const HEIGHT: f32 = 1.3;
const LETTER: f32 = 0.95;
const STROKE: f32 = 0.32;
const GAP: f32 = 0.22;

/// "NAM" in block letters, for the place at `index`.
pub(crate) fn drawing(index: u32) -> Drawn {
    let rect = |x: f32, y: f32, width: f32, height: f32| Item::Rect {
        at: Point::new(x, y),
        width,
        height,
        paint: Paint::Ink,
    };
    let (h, w, s) = (HEIGHT, LETTER, STROKE);
    let [n, a, m] = [0.0, w + GAP, 2.0 * (w + GAP)];
    let items = vec![
        // N: two uprights and the diagonal between them.
        rect(n, 0.0, s, h),
        rect(n + w - s, 0.0, s, h),
        Item::Path {
            cmds: vec![
                PathCmd::MoveTo(Point::new(n, 0.0)),
                PathCmd::LineTo(Point::new(n + s, 0.0)),
                PathCmd::LineTo(Point::new(n + w, h)),
                PathCmd::LineTo(Point::new(n + w - s, h)),
                PathCmd::Close,
            ],
            fill: Some(Paint::Ink),
            stroke: None,
        },
        // A, square: a roof, two uprights and the bar.
        rect(a, 0.0, w, s),
        rect(a, 0.0, s, h),
        rect(a + w - s, 0.0, s, h),
        rect(a, 0.55 * h - s / 2.0, w, s),
        // M, square: a roof, two uprights and a shorter middle one.
        rect(m, 0.0, w, s),
        rect(m, 0.0, s, h),
        rect(m + w - s, 0.0, s, h),
        rect(m + (w - s) / 2.0, 0.0, s, 0.65 * h),
    ];
    Drawn {
        place: index,
        width: 3.0 * w + 2.0 * GAP,
        height: h,
        items,
        run: None,
    }
}

/// The window while it is open: the beat, the draft, and whether the beat
/// had a change when it opened (the red X shows then).
#[derive(Debug)]
struct Editing {
    place: BeatPlace,
    settings: Map<String, Json>,
    existed: bool,
}

/// The tool, the window and the drawing.
#[derive(Debug)]
pub(crate) struct Changes {
    host: Host,
    editing: Mutex<Option<Editing>>,
}

/// The window's properties: the section's, and whether it may remove.
fn properties(editing: &Editing, found: &Found) -> Vec<(String, Value)> {
    let mut p = crate::section::properties(&editing.settings, found);
    p.push(("existing".into(), Value::Bool(editing.existed)));
    p
}

impl Changes {
    pub(crate) fn new(host: Host) -> Changes {
        Changes {
            host,
            editing: Mutex::default(),
        }
    }

    fn found(&self) -> Found {
        crate::folder(&self.host)
            .as_deref()
            .map(files::find)
            .unwrap_or_default()
    }

    fn take(&self) -> Option<Editing> {
        self.editing
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
    }

    /// Opens the window on the beat at `place` of `score`.
    fn open(&self, score: &Score, place: BeatPlace) -> Result<String, Error> {
        let track = score
            .tracks
            .get(place.track)
            .filter(|t| crate::automation::plays(t))
            .ok_or_else(|| invalid("NAM plays guitar and bass tracks: put the caret on one"))?;
        let mut copy = score.clone();
        let beat = beat_mut(&mut copy, &place).ok_or_else(|| invalid("that beat isn't there"))?;
        let (settings, existed) = match beat.plugins.get(ID) {
            Some(text) => (
                oxiguitar_plugin::serde_json::from_str(text).unwrap_or_default(),
                true,
            ),
            // A new change starts from what the track plays.
            None => {
                let own = self.host.track_settings(place.track as u32)?;
                let preferences = Preferences::from_settings(&self.host.settings()?);
                let nam = crate::folder(&self.host);
                let mut map = Map::new();
                preferred::effective(&own, track, &preferences, nam.as_deref()).write(&mut map);
                (map, false)
            }
        };
        let editing = Editing {
            place,
            settings,
            existed,
        };
        self.host
            .set_view(VIEW, properties(&editing, &self.found()))?;
        *self.editing.lock().unwrap_or_else(|e| e.into_inner()) = Some(editing);
        self.host.show_view(VIEW)?;
        Ok(String::new())
    }

    /// Writes the draft on its beat (or takes the change off when
    /// `remove`), as one step Undo takes back, and closes the window.
    fn commit(&self, remove: bool) -> Result<(), Error> {
        let Some(editing) = self.take() else {
            return self.host.close_view(VIEW);
        };
        let closed = self.host.close_view(VIEW);
        let (revision, mut score) = self
            .host
            .score()?
            .ok_or_else(|| invalid("no score is open"))?;
        let beat = beat_mut(&mut score, &editing.place)
            .ok_or_else(|| invalid("the beat of the amp change isn't there any more"))?;
        if remove {
            write(beat, None);
        } else {
            write(beat, Some(&Track::from_map(&editing.settings)));
        }
        self.host
            .apply(revision, if remove { REMOVE } else { SET }, score)?;
        closed
    }

    pub(crate) fn callback(&self, callback: &str, args: &[Value]) -> Result<(), Error> {
        match callback {
            "ok" => self.commit(false),
            "remove" => self.commit(true),
            "cancel" => {
                self.take();
                self.host.close_view(VIEW)
            }
            _ => {
                let found = self.found();
                let properties = {
                    let mut editing = self.editing.lock().unwrap_or_else(|e| e.into_inner());
                    let Some(e) = editing.as_mut() else {
                        return Ok(());
                    };
                    if !crate::section::change(&mut e.settings, &found, callback, args) {
                        return Ok(());
                    }
                    properties(e, &found)
                };
                self.host.set_view(VIEW, properties)
            }
        }
    }

    pub(crate) fn closed(&self) {
        self.take();
    }
}

impl Tool for Changes {
    /// Opens the window on the caret's beat, or the selection's first beat
    /// on a guitar or bass track.
    fn run(&self, _options: Option<&Json>) -> Result<String, Error> {
        let Some((_, score)) = self.host.score()? else {
            return Err(invalid("no score is open"));
        };
        let places = Where::default()
            .beats(&score, self.host.selection()?)
            .map_err(invalid)?;
        let place = places
            .into_iter()
            .find(|p| {
                score
                    .tracks
                    .get(p.track)
                    .is_some_and(crate::automation::plays)
            })
            .ok_or_else(|| invalid("NAM plays guitar and bass tracks: put the caret on one"))?;
        self.open(&score, place)
    }
}

impl Drawer for Changes {
    fn draw(&self, places: &[DrawPlace], _times: &DrawTimes) -> Result<Vec<Drawn>, Error> {
        Ok(places
            .iter()
            .enumerate()
            .filter(
                |(_, p)| matches!(p, DrawPlace::Beat { beat, .. } if beat.plugins.contains_key(ID)),
            )
            .map(|(i, _)| drawing(i as u32))
            .collect())
    }

    /// A click on "NAM" opens the window on its beat.
    fn clicked(&self, place: &DrawPlace, _at: Point, _double: bool) -> Result<String, Error> {
        let DrawPlace::Beat { at, .. } = place else {
            return Ok(String::new());
        };
        let Some((_, score)) = self.host.score()? else {
            return Ok(String::new());
        };
        let [track, staff, bar, voice, beat] = at.map(|n| n as usize);
        self.open(
            &score,
            BeatPlace {
                track,
                staff,
                voice,
                bar,
                beat,
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use oxiguitar_plugin::api::message::{HostAnswer, HostRequest};
    use oxiguitar_plugin::score::{Bar, Instrument, Pitch, Staff, Track as T, Voice};
    use oxiguitar_plugin::{HostServices, Selection};

    use super::*;
    use crate::settings::Cabinet;

    #[test]
    fn a_change_is_kept_on_its_beat_with_keys_it_doesnt_know() {
        let mut beat = Beat::default();
        assert_eq!(of(&beat), None);
        beat.plugins
            .insert(ID.into(), r#"{"later": 1, "on": false}"#.into());
        let change = Track {
            on: true,
            model: Some("Amps/Twin.nam".into()),
            cabinet: Cabinet::None,
            input: 2.0,
            output: -3.5,
        };
        write(&mut beat, Some(&change));
        assert_eq!(of(&beat), Some(change));
        assert!(beat.plugins[ID].contains("later"));
        write(&mut beat, None);
        assert!(beat.plugins.is_empty());
    }

    fn played(start: f64, voice: u32, change: Option<&str>) -> PlayedBeat {
        let mut content = Beat::default();
        if let Some(c) = change {
            content.plugins.insert(ID.into(), c.into());
        }
        // Another plugin's data marks a beat too: it isn't a change.
        content.plugins.insert("oxiguitar.wah".into(), "{}".into());
        PlayedBeat {
            start,
            end: start + 0.5,
            staff: 0,
            bar: 0,
            voice,
            beat: 0,
            content: Box::new(content),
        }
    }

    /// The player lists beats by staff and voice, repeats unrolled: the
    /// changes come back by time, the first voice's winning a tie.
    #[test]
    fn changes_are_put_in_time_order_and_the_first_voice_wins_a_tie() {
        let beats = [
            played(2.0, 0, Some(r#"{"on": true, "output": -6}"#)),
            played(0.5, 0, None),
            played(6.0, 0, Some(r#"{"on": true, "output": -6}"#)),
            played(2.0, 1, Some(r#"{"on": false}"#)),
            played(1.0, 1, Some(r#"{"on": false}"#)),
        ];
        let t = timed(&beats);
        let times: Vec<f64> = t.iter().map(|(s, _)| *s).collect();
        assert_eq!(times, [1.0, 2.0, 6.0]);
        assert!(!t[0].1.on);
        assert!(t[1].1.on && t[1].1.output == -6.0);
    }

    /// The letters keep inside their box and the drawing's limits, and
    /// only beats carrying a change get one (a bar never does).
    #[test]
    fn nam_is_drawn_inside_its_box_above_changed_beats_only() {
        let d = drawing(3);
        assert_eq!(d.place, 3);
        assert!(d.width <= 40.0 && d.height <= 40.0);
        let inside = |p: &Point| {
            (-1e-4..=d.width + 1e-4).contains(&p.x) && (-1e-4..=d.height + 1e-4).contains(&p.y)
        };
        for item in &d.items {
            match item {
                Item::Rect {
                    at, width, height, ..
                } => {
                    assert!(inside(at));
                    assert!(inside(&Point::new(at.x + width, at.y + height)));
                }
                Item::Path { cmds, .. } => {
                    for c in cmds {
                        if let PathCmd::MoveTo(p) | PathCmd::LineTo(p) = c {
                            assert!(inside(p));
                        }
                    }
                }
                other => panic!("unexpected {other:?}"),
            }
        }
        let mut changed = Beat::default();
        changed.plugins.insert(ID.into(), "{}".into());
        let places = [
            DrawPlace::Bar {
                at: [0, 0, 0],
                data: "{}".into(),
            },
            DrawPlace::Beat {
                at: [0, 0, 0, 0, 0],
                beat: Box::new(Beat::default()),
            },
            DrawPlace::Beat {
                at: [0, 0, 0, 0, 1],
                beat: Box::new(changed),
            },
        ];
        let changes = Changes::new(Host::new(Arc::new(Core::default())));
        let drawn = changes.draw(&places, &DrawTimes::default()).unwrap();
        assert_eq!(drawn.len(), 1);
        assert_eq!(drawn[0].place, 2);
    }

    /// A core with a guitar (two beats) and drums, the caret where a test
    /// puts it, the window's properties, and the changes applied.
    #[derive(Default)]
    struct Core {
        score: Mutex<Option<Score>>,
        caret: Mutex<Option<Selection>>,
        own: Mutex<String>,
        view: Mutex<Vec<(String, Value)>>,
        shown: Mutex<Vec<String>>,
        applied: Mutex<Vec<String>>,
    }

    fn song() -> Score {
        let voice = Voice {
            beats: vec![Beat::default(), Beat::default()],
        };
        let bar = Bar {
            voices: vec![voice],
            ..Bar::default()
        };
        let track = |name: &str, percussion: bool, strings: usize| T {
            name: name.into(),
            instrument: Instrument {
                midi_program: 29,
                percussion,
            },
            staves: vec![Staff {
                tuning: vec![Pitch(40); strings],
                bars: vec![bar.clone()],
                ..Staff::default()
            }],
            ..T::default()
        };
        Score {
            master_bars: vec![Default::default()],
            tracks: vec![track("Lead", false, 6), track("Drums", true, 0)],
            ..Score::default()
        }
    }

    fn caret(track: u32, beat: u32) -> Selection {
        Selection::Caret {
            track,
            staff: 0,
            voice: 0,
            bar: 0,
            beat,
            string: 1,
        }
    }

    impl HostServices for Core {
        fn request(&self, request: HostRequest<'_>) -> Result<HostAnswer<'static>, Error> {
            Ok(match request {
                HostRequest::Score => HostAnswer::Score {
                    revision: 7,
                    score: self.score.lock().unwrap().clone().map(Box::new),
                },
                HostRequest::Selection => HostAnswer::Selection(*self.caret.lock().unwrap()),
                HostRequest::Settings => HostAnswer::Settings("{}".into()),
                HostRequest::Folder { .. } => {
                    return Err(Error::new(ErrorKind::NotFound, "no folder"));
                }
                HostRequest::TrackSettings { .. } => {
                    HostAnswer::TrackSettings(self.own.lock().unwrap().clone())
                }
                HostRequest::SetView { properties, .. } => {
                    *self.view.lock().unwrap() = properties;
                    HostAnswer::Done
                }
                HostRequest::ShowView { view } => {
                    self.shown.lock().unwrap().push(view);
                    HostAnswer::Done
                }
                HostRequest::CloseView { .. } => HostAnswer::Done,
                HostRequest::Apply {
                    revision,
                    name,
                    score,
                } => {
                    assert_eq!(revision, 7);
                    self.applied.lock().unwrap().push(name);
                    *self.score.lock().unwrap() = Some(*score);
                    HostAnswer::Done
                }
                other => panic!("unexpected {other:?}"),
            })
        }
    }

    fn get<'a>(p: &'a [(String, Value)], name: &str) -> &'a Value {
        &p.iter().find(|(n, _)| n == name).unwrap().1
    }

    fn second_beat(core: &Core) -> Beat {
        core.score.lock().unwrap().as_ref().unwrap().tracks[0].staves[0].bars[0].voices[0].beats[1]
            .clone()
    }

    /// The tool opens the window on the caret's beat, from the track's own
    /// amp; OK writes the draft there, one step for Undo. Opened again, it
    /// shows that change with the red X, whose click removes it. Cancel
    /// writes nothing; drums and no score are refused with a sentence.
    #[test]
    fn the_tool_sets_edits_and_removes_a_change_on_the_caret_s_beat() {
        let core = Arc::new(Core::default());
        let changes = Changes::new(Host::new(core.clone()));
        assert!(
            changes
                .run(None)
                .unwrap_err()
                .to_string()
                .contains("no score")
        );
        *core.score.lock().unwrap() = Some(song());
        *core.own.lock().unwrap() = r#"{"on": true, "output": -3}"#.into();
        *core.caret.lock().unwrap() = Some(caret(1, 0));
        assert!(
            changes
                .run(None)
                .unwrap_err()
                .to_string()
                .contains("guitar")
        );

        *core.caret.lock().unwrap() = Some(caret(0, 1));
        changes.run(None).unwrap();
        assert_eq!(*core.shown.lock().unwrap(), [VIEW]);
        {
            let p = core.view.lock().unwrap();
            assert_eq!(get(&p, "existing"), &Value::Bool(false));
            assert_eq!(get(&p, "on"), &Value::Bool(true));
            assert_eq!(get(&p, "output"), &Value::Number(-3.0));
        }
        changes
            .callback("output-slid", &[Value::Number(-9.0)])
            .unwrap();
        assert_eq!(
            get(&core.view.lock().unwrap(), "output"),
            &Value::Number(-9.0)
        );
        changes.callback("ok", &[]).unwrap();
        assert_eq!(*core.applied.lock().unwrap(), [SET]);
        let change = of(&second_beat(&core)).unwrap();
        assert!(change.on && change.output == -9.0);
        assert_eq!(
            of(
                &core.score.lock().unwrap().as_ref().unwrap().tracks[0].staves[0].bars[0].voices[0]
                    .beats[0]
            ),
            None
        );

        changes.run(None).unwrap();
        assert_eq!(
            get(&core.view.lock().unwrap(), "existing"),
            &Value::Bool(true)
        );
        assert_eq!(
            get(&core.view.lock().unwrap(), "output"),
            &Value::Number(-9.0)
        );
        changes.callback("switched", &[Value::Bool(false)]).unwrap();
        changes.callback("cancel", &[]).unwrap();
        assert_eq!(core.applied.lock().unwrap().len(), 1);
        assert!(of(&second_beat(&core)).unwrap().on);

        changes.run(None).unwrap();
        changes.callback("remove", &[]).unwrap();
        assert_eq!(*core.applied.lock().unwrap(), [SET, REMOVE]);
        assert_eq!(of(&second_beat(&core)), None);
        // Once closed, the window's buttons change nothing.
        changes.callback("ok", &[]).unwrap();
        assert_eq!(core.applied.lock().unwrap().len(), 2);
    }

    /// The window compiles as OxiGuitar compiles it, with every property
    /// and callback this side uses.
    #[test]
    fn the_slint_window_has_what_the_plugin_sets_and_hears() {
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/nam.slint");
        let compiled = oxiguitar_plugin_test::compile_ui_file(&file).unwrap();
        let c = compiled
            .components
            .iter()
            .find(|c| c.name == "NamChange")
            .unwrap();
        let editing = Editing {
            place: BeatPlace {
                track: 0,
                staff: 0,
                voice: 0,
                bar: 0,
                beat: 0,
            },
            settings: Map::new(),
            existed: true,
        };
        for (name, _) in properties(&editing, &Found::default()) {
            assert!(c.properties.contains(&name), "{name}");
        }
        for name in [
            "switched",
            "model-chosen",
            "cabinet-chosen",
            "input-slid",
            "output-slid",
            "remove",
            "ok",
            "cancel",
        ] {
            assert!(c.callbacks.iter().any(|p| *p == name), "{name}");
        }
    }

    /// Clicking the drawing opens the window on its beat.
    #[test]
    fn clicking_nam_opens_its_change() {
        let core = Arc::new(Core::default());
        let mut score = song();
        write(
            &mut score.tracks[0].staves[0].bars[0].voices[0].beats[1],
            Some(&Track {
                on: true,
                output: 4.0,
                ..Track::default()
            }),
        );
        *core.score.lock().unwrap() = Some(score);
        *core.own.lock().unwrap() = "{}".into();
        let changes = Changes::new(Host::new(core.clone()));
        changes
            .clicked(
                &DrawPlace::Beat {
                    at: [0, 0, 0, 0, 1],
                    beat: Box::new(Beat::default()),
                },
                Point::new(0.0, 0.0),
                false,
            )
            .unwrap();
        let p = core.view.lock().unwrap();
        assert_eq!(get(&p, "existing"), &Value::Bool(true));
        assert_eq!(get(&p, "output"), &Value::Number(4.0));
    }
}
