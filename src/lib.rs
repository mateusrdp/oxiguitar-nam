// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! OxiGuitar's NAM plugin (M4 slice 6, docs/design/player.md): the effect
//! `nam`, which plays a guitar or bass track through an amp model (a Neural
//! Amp Modeler capture, `.nam`) and a cabinet impulse response, after its
//! instrument; and the Track tab's section `nam`, where each track picks them.
//!
//! - `files` finds the models and responses in the `nam` folder (beside
//!   `plugins` and `soundfonts`); nothing is ever fetched.
//! - `settings` is a track's choice; `section` shows it in the track
//!   dialog.
//! - `preferred` is the model preferred for each kind of guitar and bass,
//!   which a track keeping no amp of its own plays through; `dialogs` sets
//!   them (Plugins > NAM Settings…) and, when a score opens, offers to
//!   write them into such tracks (#39).
//! - `changes` are amp changes mid-song (#44): the section's settings on a
//!   beat, set from the palette, drawn as "NAM" above it, and played from
//!   that beat on.
//! - `engine` reads the model file and plays the model and the cabinet:
//!   NeuralAmpModeler-rs 4.0 (Apache-2.0) wherever it builds, several
//!   times faster (aarch64 under Linux, macOS and Windows, and on x86_64
//!   Linux and Windows the build for x86-64-v3 processors,
//!   `nam-x86-64-v3.oxp`, with its own manifest); elsewhere nam-rs 0.5
//!   (MIT) and `convolve` (with no latency). Both used exactly as published. The model plays at the rate it was captured at: a track
//!   played at another rate goes there and back through `resample`.
//! - Four cabinet responses from Guitarix's BestPlugins pack
//!   (GPL-2.0-or-later) are built in (`irs/`).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use oxiguitar_plugin::audio::PrepareEffect;
use oxiguitar_plugin::{
    Advice, Effect, Error, ErrorKind, Event, Host, Link, Plugin, Processor, TrackView, Ui, Update,
    Value,
};

pub(crate) mod automation;
pub(crate) mod changes;
#[cfg_attr(all(fast, not(test)), allow(dead_code))]
pub(crate) mod convolve;
pub(crate) mod dialogs;
pub mod engine;
pub(crate) mod files;
pub(crate) mod preferred;
pub(crate) mod resample;
pub(crate) mod section;
pub(crate) mod settings;
pub(crate) mod wav;

use settings::{Cabinet, Track};

/// The effect's id in the manifest.
pub const EFFECT: &str = "nam";

/// The Track tab's section's id in the manifest: a view and a track
/// section.
pub const SECTION: &str = "nam";

/// The manual's page on amp models, which the footer's advice links to.
pub const MANUAL: &str = "https://mateusrdp.github.io/oxiguitar-nam/use-cases.html#where-models-go";

/// The advice that no amp model is in the nam folder.
pub const ADVICE_NO_MODEL: &str = "no-model";

/// The advice that no cabinet response is in the nam folder.
pub const ADVICE_NO_CABINET: &str = "no-cabinet";

/// The level a model's sound is brought to, where its file says how loud
/// it plays, in dBFS (as NAM's own plugin does).
const TARGET: f32 = -18.0;

/// The cabinet responses built in, by name, the first the default.
pub const BUILT_IN: [(&str, &[u8]); 4] = [
    (
        "mesa-boogie-mark-v",
        include_bytes!("../irs/mesa-boogie-mark-v.wav"),
    ),
    (
        "marshall-jmp-2203-mod",
        include_bytes!("../irs/marshall-jmp-2203-mod.wav"),
    ),
    ("evh-5150-iii", include_bytes!("../irs/evh-5150-iii.wav")),
    (
        "engl-retro-tube",
        include_bytes!("../irs/engl-retro-tube.wav"),
    ),
];

/// A built-in response's name as people read it.
pub(crate) fn built_in_title(name: &str) -> &'static str {
    match name {
        "mesa-boogie-mark-v" => "Mesa Boogie Mark V",
        "marshall-jmp-2203-mod" => "Marshall JMP 2203 (modded)",
        "evh-5150-iii" => "EVH 5150 III",
        "engl-retro-tube" => "Engl Retro Tube",
        _ => "",
    }
}

/// A model file read once and kept while it is unchanged, so tracks and
/// later preparations share it.
struct Loaded {
    path: PathBuf,
    modified: Option<SystemTime>,
    file: Arc<engine::File>,
}

/// The plugin.
pub struct NamPlugin {
    host: Host,
    section: section::Section,
    amp: automation::Amp,
    amps: automation::Amps,
    amp_change: automation::AmpChange,
    windows: dialogs::Windows,
    changes: changes::Changes,
    loaded: Mutex<Vec<Loaded>>,
}

impl std::fmt::Debug for NamPlugin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NamPlugin").finish_non_exhaustive()
    }
}

/// The name of the folder the plugin shares with the user (the
/// manifest's `folders`), where amp models and cabinets go.
pub(crate) const FOLDER: &str = "nam";

/// The user's `nam` folder, asked for by its name (OxiGuitar knows no folder's
/// name).
pub(crate) fn folder(host: &Host) -> Option<PathBuf> {
    host.folder(FOLDER).ok().map(|f| f.user)
}

fn failed(message: String) -> Error {
    Error::new(ErrorKind::Failed, message)
}

fn decibels(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

impl NamPlugin {
    /// The model file at `path`, read or from the ones already read.
    fn model_file(&self, path: &Path) -> Result<Arc<engine::File>, Error> {
        let modified = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        let mut loaded = self
            .loaded
            .lock()
            .map_err(|_| failed("the models in memory are damaged".into()))?;
        if let Some(l) = loaded
            .iter()
            .find(|l| l.path == path && l.modified == modified)
        {
            return Ok(l.file.clone());
        }
        let file = engine::File::read(path)
            .map_err(|e| failed(format!("{} can't be read: {e}", path.display())))?;
        let file = Arc::new(file);
        loaded.retain(|l| l.path != path);
        loaded.push(Loaded {
            path: path.to_path_buf(),
            modified,
            file: file.clone(),
        });
        Ok(file)
    }

    /// Advises, once (the host keeps what the user silenced), what the nam
    /// folder lacks: models, cabinet responses, each on its own. The footer
    /// has no word for it.
    fn advise_files(&self, found: &files::Found, includes_cab: Option<bool>) {
        let link = || {
            vec![Link {
                text: "Amp models".into(),
                url: MANUAL.into(),
            }]
        };
        if found.models.is_empty() {
            let _ = self.host.advise(Advice {
                id: ADVICE_NO_MODEL.into(),
                title: "No amp model to play".into(),
                text: "NAM is on for a track, but the nam folder holds no amp model (a .nam \
                       file), so the track keeps its plain sound. Capture files are shared \
                       freely by their makers; put the ones you like in the nam folder. \
                       OxiGuitar downloads nothing itself."
                    .into(),
                links: link(),
            });
        }
        if found.responses.is_empty() && includes_cab != Some(true) {
            let _ = self.host.advise(Advice {
                id: ADVICE_NO_CABINET.into(),
                title: "No cabinet of your own".into(),
                text: "The nam folder holds no cabinet impulse response (a .wav file), so \
                       only the four built-in cabinets can be picked. Put impulse responses \
                       you like in the nam folder to pick them in the track's Amp Model section."
                    .into(),
                links: link(),
            });
        }
    }

    /// The taps of the cabinet `track` picked, at `rate`, or none.
    fn cabinet(
        &self,
        track: &Track,
        includes_cab: Option<bool>,
        nam: Option<&Path>,
        rate: u32,
    ) -> Result<Option<Vec<f32>>, Error> {
        let data: Vec<u8>;
        let bytes: &[u8] = match &track.cabinet {
            Cabinet::None => return Ok(None),
            // A model of a whole rig has its cabinet already, and the
            // first built-in response is what a bare amp gets.
            Cabinet::Auto if includes_cab == Some(true) || track.model.is_none() => {
                return Ok(None);
            }
            Cabinet::Auto => BUILT_IN[0].1,
            Cabinet::BuiltIn(name) => BUILT_IN
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, d)| *d)
                .ok_or_else(|| failed(format!("there is no built-in cabinet called {name}")))?,
            Cabinet::File(name) => {
                let path = nam
                    .and_then(|f| files::resolve(f, name))
                    .ok_or_else(|| failed(format!("the cabinet {name} isn't in the nam folder")))?;
                data = std::fs::read(&path)
                    .map_err(|e| failed(format!("{} can't be read: {e}", path.display())))?;
                &data
            }
        };
        let response = wav::read(bytes).map_err(|e| failed(format!("the cabinet's file: {e}")))?;
        let taps = resample::convert(&response.taps, response.rate, rate);
        Ok(Some(convolve::normalise(taps, rate)))
    }
}

impl Plugin for NamPlugin {
    fn start(host: Host) -> Result<NamPlugin, Error> {
        Ok(NamPlugin {
            section: section::Section::new(host.clone()),
            amp: automation::Amp { host: host.clone() },
            amps: automation::Amps { host: host.clone() },
            amp_change: automation::AmpChange { host: host.clone() },
            windows: dialogs::Windows::new(host.clone()),
            changes: changes::Changes::new(host.clone()),
            host,
            loaded: Mutex::default(),
        })
    }

    fn effect(&self, id: &str) -> Option<&dyn Effect> {
        (id == EFFECT).then_some(self as &dyn Effect)
    }

    fn tool(&self, id: &str) -> Option<&dyn oxiguitar_plugin::Tool> {
        match id {
            "amp" => Some(&self.amp),
            "amps" => Some(&self.amps),
            automation::AMP_CHANGE => Some(&self.amp_change),
            dialogs::SETTINGS => Some(&self.windows),
            changes::TOOL => Some(&self.changes),
            _ => None,
        }
    }

    fn ui(&self) -> Option<&dyn Ui> {
        Some(self)
    }

    fn drawer(&self) -> Option<&dyn oxiguitar_plugin::Drawer> {
        Some(&self.changes)
    }

    fn event(&self, event: &Event) {
        if let Event::ScoreOpened { .. } = event
            && let Err(e) = self.windows.score_opened()
        {
            self.host.notify(
                oxiguitar_plugin::Level::Warning,
                format!("NAM couldn't offer the preferred amp models: {e}"),
            );
        }
    }
}

/// The section and the windows, by view.
impl Ui for NamPlugin {
    fn shown(&self, view: &str, track: Option<&TrackView>) -> Result<(), Error> {
        self.section.shown(view, track)
    }

    fn callback(&self, view: &str, callback: &str, args: Vec<Value>) -> Result<(), Error> {
        if view == SECTION {
            self.section.callback(view, callback, args)
        } else if view == changes::VIEW {
            self.changes.callback(callback, &args)
        } else {
            self.windows.callback(view, callback, &args)
        }
    }

    fn closed(&self, view: &str, _accepted: bool) -> Result<(), Error> {
        if view == changes::VIEW {
            self.changes.closed();
            return Ok(());
        }
        self.windows.closed(view)
    }
}

impl NamPlugin {
    /// The amp `track` asks for, ready to play at `prepare`'s rate, or
    /// `None` when it is off (the sound passes untouched).
    fn chain(
        &self,
        track: &Track,
        prepare: &PrepareEffect,
        nam: Option<&Path>,
        present: &files::Found,
    ) -> Result<Option<Amp>, Error> {
        if !track.on {
            return Ok(None);
        }
        let frames = (prepare.frames as usize).max(1);
        let mut model = None;
        let mut includes_cab = None;
        let mut level = 1.0;
        if let Some(name) = &track.model {
            let path = nam
                .and_then(|f| files::resolve(f, name))
                .ok_or_else(|| failed(format!("the model {name} isn't in the nam folder")))?;
            let file = self.model_file(&path)?;
            let facts = file.facts();
            includes_cab = facts.includes_cab;
            if let Some(loudness) = facts.loudness {
                level = decibels(TARGET - loudness);
            }
            let runtime = engine::Model::new(&file)
                .map_err(|e| failed(format!("{name} can't be played: {e}")))?;
            let theirs = facts.rate.round() as u32;
            let converted = (theirs != prepare.rate && theirs > 0)
                .then(|| resample::Converted::new(prepare.rate, theirs, frames));
            model = Some((runtime, converted));
        }
        self.advise_files(present, includes_cab);
        let cabinet = self
            .cabinet(track, includes_cab, nam, prepare.rate)?
            .map(|taps| engine::Cabinet::new(&taps))
            .transpose()
            .map_err(|e| failed(format!("the cabinet can't be played: {e}")))?;
        let (input, output) = (decibels(track.input), decibels(track.output));
        Ok(Some(Amp {
            model,
            cabinet,
            input: Glide::new(input, prepare.rate),
            output: Glide::new(output * level, prepare.rate),
            level,
            mono: vec![0.0; frames],
        }))
    }
}

impl Effect for NamPlugin {
    fn prepare(&self, prepare: &PrepareEffect) -> Result<Box<dyn Processor>, Error> {
        let nam = folder(&self.host);
        // A track keeping no amp of its own plays through its instrument's
        // preferred model (#39).
        let track = if preferred::unset(&prepare.track.settings) && !prepare.track.percussion {
            let preferences = preferred::Preferences::from_settings(&self.host.settings()?);
            preferences
                .track(prepare.track.program, nam.as_deref())
                .unwrap_or_default()
        } else {
            Track::from_text(&prepare.track.settings)
        };
        let present = nam.as_deref().map(files::find).unwrap_or_default();
        let own = self.chain(&track, prepare, nam.as_deref(), &present)?;
        let timed = changes::timed(&prepare.beats);
        if timed.is_empty() {
            return Ok(match own {
                Some(amp) => Box::new(amp),
                None => Box::new(Through),
            });
        }
        // Every amp the changes use is made now, off the audio thread, one
        // per distinct setting: the switch itself allocates nothing.
        let mut settings = vec![track];
        let mut chains = vec![own];
        let mut changes = Vec::with_capacity(timed.len());
        for (start, change) in timed {
            let chain = match settings.iter().position(|s| *s == change) {
                Some(i) => i,
                None => {
                    chains.push(self.chain(&change, prepare, nam.as_deref(), &present)?);
                    settings.push(change);
                    chains.len() - 1
                }
            };
            changes.push((start, chain));
        }
        Ok(Box::new(Switching {
            chains,
            changes,
            current: 0,
        }))
    }

    /// The track's new settings while the song plays
    /// (mateusrdp/oxiguitar#232): Input and Output glide to their new levels.
    /// Anything that loads a file (the amp on or off, another model or
    /// cabinet) waits for the song's next start.
    fn update(&self, prepare: &PrepareEffect, previous: &str) -> Result<Option<Update>, Error> {
        Ok(levels(&prepare.track.settings, previous).map(Update::new))
    }
}

/// What a running amp can follow of a track's settings going from
/// `previous` to `settings`: its levels, unless a file has to load.
fn levels(settings: &str, previous: &str) -> Option<Levels> {
    let (new, old) = (Track::from_text(settings), Track::from_text(previous));
    if new.on != old.on || new.model != old.model || new.cabinet != old.cabinet {
        return None;
    }
    Some(Levels {
        input: decibels(new.input),
        output: decibels(new.output),
    })
}

/// The levels a running amp glides to, as gains.
#[derive(Clone, Copy, Debug)]
struct Levels {
    input: f32,
    /// Before the model's own level.
    output: f32,
}

/// How long a level takes to settle at a new value, in seconds (to about
/// 1/e of the way left).
const GLIDE: f64 = 0.01;

/// A gain moving smoothly to its target, one frame at a time.
#[derive(Clone, Copy, Debug)]
struct Glide {
    now: f32,
    target: f32,
    /// The share of the way it goes each frame.
    rate: f32,
}

impl Glide {
    fn new(gain: f32, sample_rate: u32) -> Glide {
        Glide {
            now: gain,
            target: gain,
            rate: (1.0 - (-1.0 / (GLIDE * f64::from(sample_rate.max(1)))).exp()) as f32,
        }
    }

    /// The gain for the next frame.
    fn next(&mut self) -> f32 {
        if self.now != self.target {
            self.now += (self.target - self.now) * self.rate;
            // Within a ten-thousandth (-80 dB) it is there: closer, f32 steps
            // would stall.
            if (self.target - self.now).abs() <= 1e-4 * self.target.abs().max(1e-3) {
                self.now = self.target;
            }
        }
        self.now
    }
}

/// NAM off on a track: its sound passes untouched.
struct Through;

impl Processor for Through {
    fn process(&mut self, _left: &mut [f32], _right: &mut [f32]) {}
}

/// A track through its amp model and cabinet.
struct Amp {
    model: Option<(engine::Model, Option<resample::Converted>)>,
    cabinet: Option<engine::Cabinet>,
    input: Glide,
    output: Glide,
    /// The model's own level, brought to −18 dBFS, under the output.
    level: f32,
    /// The track's sound in mono, as long as the longest piece.
    mono: Vec<f32>,
}

impl Processor for Amp {
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let most = self.mono.len();
        let mut at = 0;
        while at < left.len() {
            let n = (left.len() - at).min(most);
            let (l, r) = (&mut left[at..at + n], &mut right[at..at + n]);
            let mono = &mut self.mono[..n];
            for ((m, a), b) in mono.iter_mut().zip(l.iter()).zip(r.iter()) {
                *m = (a + b) * 0.5 * self.input.next();
            }
            if let Some((model, converted)) = &mut self.model {
                match converted {
                    Some(c) => c.process(mono, |x| model.process(x)),
                    None => model.process(mono),
                }
            }
            if let Some(c) = &mut self.cabinet {
                c.process(mono);
            }
            for ((m, a), b) in mono.iter().zip(l.iter_mut()).zip(r.iter_mut()) {
                let v = m * self.output.next();
                *a = v;
                *b = v;
            }
            at += n;
        }
    }

    fn apply(&mut self, update: &mut Update) {
        if let Some(levels) = update.get::<Levels>() {
            self.input.target = levels.input;
            self.output.target = levels.output * self.level;
        }
    }

    fn latency(&self) -> u32 {
        let model = self
            .model
            .as_ref()
            .and_then(|(_, c)| c.as_ref())
            .map_or(0, resample::Converted::latency);
        let cabinet = self.cabinet.as_ref().map_or(0, engine::Cabinet::latency);
        (model + cabinet) as u32
    }
}

/// A track whose amp changes mid-song (#44): its own amp (chain 0) and
/// the one of each distinct change, `None` where the amp is off. Only the
/// chain in force plays; the switch is immediate, on the change's frame.
struct Switching {
    chains: Vec<Option<Amp>>,
    /// Each change's start, in the score's seconds, in time order, and
    /// its chain.
    changes: Vec<(f64, usize)>,
    /// The chain playing, kept while the score isn't (a typed note's
    /// preview, the tail after Stop).
    current: usize,
}

impl Switching {
    /// The chain in force at `time`: the last change at or before it, or
    /// the track's own before the first. Wherever playback starts, it
    /// finds its place again.
    fn at(&self, time: f64) -> (usize, Option<f64>) {
        let next = self.changes.partition_point(|(start, _)| *start <= time);
        let chain = next.checked_sub(1).map_or(0, |i| self.changes[i].1);
        (chain, self.changes.get(next).map(|(start, _)| *start))
    }

    fn run(&mut self, left: &mut [f32], right: &mut [f32]) {
        if let Some(amp) = &mut self.chains[self.current] {
            amp.process(left, right);
        }
    }
}

impl Processor for Switching {
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.run(left, right);
    }

    fn process_at(&mut self, left: &mut [f32], right: &mut [f32], time: f64, step: f64) {
        if step <= 0.0 {
            self.run(left, right);
            return;
        }
        let mut at = 0;
        while at < left.len() {
            let (chain, next) = self.at(time + at as f64 * step);
            self.current = chain;
            // Up to the frame the next change starts on, at least one.
            let n = next.map_or(left.len() - at, |start| {
                let frames = ((start - time) / step).ceil() as usize;
                frames.saturating_sub(at).clamp(1, left.len() - at)
            });
            self.run(&mut left[at..at + n], &mut right[at..at + n]);
            at += n;
        }
    }

    /// The Track tab's levels while the song plays are the track's own
    /// amp's.
    fn apply(&mut self, update: &mut Update) {
        if let Some(amp) = &mut self.chains[0] {
            amp.apply(update);
        }
    }

    /// The track's own amp's: the player lines tracks up by one number
    /// for the whole song, so a change whose rate conversion or cabinet
    /// differs comes that much early or late (a known limit).
    fn latency(&self) -> u32 {
        self.chains[0].as_ref().map_or(0, Processor::latency)
    }
}

#[cfg(not(x86_64_v3))]
oxiguitar_plugin::export_plugin!(NamPlugin);
// The build for x86-64-v3 processors carries the manifest saying so, so a
// processor without them never loads it (and takes nam.oxp instead).
#[cfg(x86_64_v3)]
oxiguitar_plugin::export_plugin!(NamPlugin, "manifest-x86-64-v3.json");

#[cfg(test)]
mod tests {
    use oxiguitar_plugin::serde_json::{self, Value};

    use super::{Glide, levels};

    /// #232: the levels follow while the song plays; the amp turned on or
    /// off, another model or cabinet wait for its next start.
    #[test]
    fn levels_follow_and_files_wait() {
        let on = r#"{"on": true, "model": "a.nam", "input": 0, "output": 0}"#;
        let louder = r#"{"on": true, "model": "a.nam", "input": 6, "output": -6}"#;
        let l = levels(louder, on).unwrap();
        assert!((l.input - 10f32.powf(0.3)).abs() < 1e-4);
        assert!((l.output - 10f32.powf(-0.3)).abs() < 1e-4);
        for waits in [
            r#"{"on": false, "model": "a.nam"}"#,
            r#"{"on": true, "model": "b.nam"}"#,
            r#"{"on": true, "model": "a.nam", "cabinet": "none"}"#,
        ] {
            assert!(levels(waits, on).is_none(), "{waits}");
        }
    }

    /// A level moves to its target smoothly, frame by frame, and gets
    /// there.
    #[test]
    fn a_level_glides() {
        let mut g = Glide::new(1.0, 48_000);
        g.target = 2.0;
        let first = g.next();
        assert!(first > 1.0 && first < 1.01, "{first}");
        let mut last = first;
        for _ in 0..48_000 {
            let v = g.next();
            assert!(v >= last && v <= 2.0);
            last = v;
        }
        assert_eq!(last, 2.0);
    }

    const PLAIN: &str = include_str!("../manifest.json");
    const V3: &str = include_str!("../manifest-x86-64-v3.json");

    /// The two builds are one plugin: the second manifest is the first with
    /// the conditions only x86-64-v3 processors on Linux and Windows meet,
    /// and both
    /// are valid for the plugin (the version, the contributions).
    #[test]
    fn the_two_manifests_differ_only_in_their_conditions() {
        let plain: Value = serde_json::from_str(PLAIN).unwrap();
        let mut v3: Value = serde_json::from_str(V3).unwrap();
        let conditions = v3.as_object_mut().unwrap().remove("conditions").unwrap();
        assert_eq!(plain, v3);
        assert_eq!(conditions["os"], serde_json::json!(["linux", "windows"]));
        assert_eq!(conditions["arch"], serde_json::json!(["x86_64"]));
        // The x86-64-v3 level's features, which the library needs and
        // build.rs checks, all among them.
        let cpu: Vec<&str> = conditions["cpu"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f.as_str().unwrap())
            .collect();
        for f in [
            "avx", "avx2", "bmi1", "bmi2", "f16c", "fma", "lzcnt", "movbe",
        ] {
            assert!(cpu.contains(&f), "{f} is missing");
        }
        for manifest in [PLAIN, V3] {
            let problems =
                oxiguitar_plugin::check::<super::NamPlugin>(manifest, env!("CARGO_PKG_VERSION"));
            assert!(problems.is_empty(), "{}", problems.join("; "));
        }
    }
}

#[cfg(test)]
mod advice {
    use std::sync::{Arc, Mutex};

    use oxiguitar_plugin::api::message::{HostAnswer, HostRequest};
    use oxiguitar_plugin::{HostServices, Plugin};

    use super::*;

    /// A host that keeps the ids of the advice it is asked to show.
    #[derive(Default)]
    struct Advised(Mutex<Vec<String>>);

    impl HostServices for Advised {
        fn request(&self, request: HostRequest<'_>) -> Result<HostAnswer<'static>, Error> {
            if let HostRequest::Advise(a) = request {
                assert!(a.links.iter().all(|l| l.url == MANUAL), "{:?}", a.links);
                self.0.lock().unwrap().push(a.id);
            }
            Ok(HostAnswer::Done)
        }
    }

    fn advised(models: &[&str], responses: &[&str], includes_cab: Option<bool>) -> Vec<String> {
        let host = Arc::new(Advised::default());
        let plugin = NamPlugin::start(Host::new(host.clone())).unwrap();
        let found = files::Found {
            models: models.iter().map(|s| (*s).to_owned()).collect(),
            responses: responses.iter().map(|s| (*s).to_owned()).collect(),
        };
        plugin.advise_files(&found, includes_cab);
        host.0.lock().unwrap().clone()
    }

    /// An empty nam folder is said, models and cabinets each on its own and
    /// linking the manual; a model with its own cabinet needs none; a full
    /// folder says nothing. (Saying it once is the host's: it keeps what the
    /// user silenced.)
    #[test]
    fn what_the_nam_folder_lacks_is_advised() {
        assert_eq!(
            advised(&[], &[], None),
            [ADVICE_NO_MODEL, ADVICE_NO_CABINET]
        );
        assert_eq!(advised(&["a.nam"], &[], None), [ADVICE_NO_CABINET]);
        assert!(advised(&["a.nam"], &[], Some(true)).is_empty());
        assert_eq!(advised(&[], &["4x12.wav"], Some(false)), [ADVICE_NO_MODEL]);
        assert!(advised(&["a.nam"], &["4x12.wav"], None).is_empty());
    }
}

#[cfg(test)]
mod preferred_play {
    use std::sync::Arc;

    use oxiguitar_plugin::api::message::{
        FolderPlaces, HostAnswer, HostRequest, PreparedTrack, TrackInfo,
    };
    use oxiguitar_plugin::{HostServices, InstrumentClass, Plugin};

    use super::*;

    /// A core whose nam folder holds the fixture model, preferred for
    /// overdriven guitars.
    struct Core(PathBuf);

    impl HostServices for Core {
        fn request(&self, request: HostRequest<'_>) -> Result<HostAnswer<'static>, Error> {
            Ok(match request {
                HostRequest::Settings => {
                    HostAnswer::Settings(r#"{"preferred": {"29": "Amps/wavenet.nam"}}"#.into())
                }
                HostRequest::Folder { .. } => HostAnswer::Folder(FolderPlaces {
                    user: self.0.to_string_lossy().into_owned(),
                    others: Vec::new(),
                }),
                _ => HostAnswer::Done,
            })
        }
    }

    fn prepare(program: u8, percussion: bool, settings: &str) -> PrepareEffect {
        PrepareEffect {
            effect: EFFECT.into(),
            rate: 44_100,
            frames: 512,
            track: PreparedTrack {
                info: TrackInfo {
                    index: 0,
                    name: "Lead".into(),
                    class: InstrumentClass::Fretted,
                },
                program,
                percussion,
                tuning: vec![64, 59, 55, 50, 45, 40],
                capo: 0,
                settings: settings.into(),
            },
            beats: Vec::new(),
        }
    }

    /// #39: a track keeping no amp of its own plays through its
    /// instrument's preferred model (the model, captured at 48 kHz, makes
    /// a 44.1 kHz track late by the rate conversion); anything of the
    /// track's own, another instrument or drums keep their plain sound.
    #[test]
    fn a_track_without_its_own_amp_plays_its_preferred_model() {
        let nam = std::env::temp_dir().join(format!(
            "oxiguitar-nam-preferred-play-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&nam);
        std::fs::create_dir_all(nam.join("Amps")).unwrap();
        std::fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/nam/wavenet.nam"),
            nam.join("Amps/wavenet.nam"),
        )
        .unwrap();
        let plugin = NamPlugin::start(Host::new(Arc::new(Core(nam.clone())))).unwrap();
        let latency = |p: PrepareEffect| plugin.prepare(&p).unwrap().latency();
        assert!(latency(prepare(29, false, "")) > 0);
        assert!(latency(prepare(29, false, "{}")) > 0);
        assert_eq!(latency(prepare(29, false, r#"{"on": false}"#)), 0);
        assert_eq!(latency(prepare(27, false, "{}")), 0);
        assert_eq!(latency(prepare(29, true, "{}")), 0);
        let _ = std::fs::remove_dir_all(&nam);
    }

    fn played(start: f64, change: &str) -> oxiguitar_plugin::PlayedBeat {
        let mut content = oxiguitar_plugin::score::Beat::default();
        content.plugins.insert(changes::ID.into(), change.into());
        oxiguitar_plugin::PlayedBeat {
            start,
            end: start + 0.25,
            staff: 0,
            bar: 0,
            voice: 0,
            beat: 0,
            content: Box::new(content),
        }
    }

    /// #44: a track plays its own amp until a change's frame, then the
    /// change's, until the next; turned off by a change, its sound passes
    /// untouched. Starting anywhere plays the change in force there, and
    /// while the score isn't playing the amp last heard stays. (Amps with
    /// no model and no cabinet are levels only, so each is a gain here.)
    #[test]
    fn a_track_switches_amps_on_the_frames_its_changes_start() {
        let nam =
            std::env::temp_dir().join(format!("oxiguitar-nam-changes-play-{}", std::process::id()));
        std::fs::create_dir_all(&nam).unwrap();
        let plugin = NamPlugin::start(Host::new(Arc::new(Core(nam.clone())))).unwrap();
        let mut p = prepare(29, false, r#"{"on": true, "output": 6}"#);
        // A frame lasts a hundredth of a second of the score.
        let step = 0.01;
        p.beats = vec![
            played(1.0, r#"{"on": true, "output": -6}"#),
            played(2.0, r#"{"on": false}"#),
            played(3.0, r#"{"on": true, "output": 6}"#),
        ];
        let mut amp = plugin.prepare(&p).unwrap();
        assert_eq!(amp.latency(), 0);
        let mut run = |time: f64, frames: usize, step: f64| {
            let mut l = vec![0.5f32; frames];
            let mut r = l.clone();
            amp.process_at(&mut l, &mut r, time, step);
            l
        };
        let (up, down) = (0.5 * decibels(6.0), 0.5 * decibels(-6.0));
        let near = |a: f32, b: f32| (a - b).abs() < 1e-6;
        let song = run(0.0, 400, step);
        assert!(
            song[..100].iter().all(|v| near(*v, up)),
            "{:?}",
            &song[95..105]
        );
        assert!(
            song[100..200].iter().all(|v| near(*v, down)),
            "{:?}",
            &song[95..105]
        );
        assert!(song[200..300].iter().all(|v| *v == 0.5));
        assert!(song[300..].iter().all(|v| near(*v, up)));
        // From the middle: the change in force there, and on.
        let middle = run(1.5, 100, step);
        assert!(middle[..50].iter().all(|v| near(*v, down)));
        assert!(middle[50..].iter().all(|v| *v == 0.5));
        // Stopped: the last heard (none: the amp is off there).
        assert!(run(0.0, 10, 0.0).iter().all(|v| *v == 0.5));
        // Back to the start: the track's own.
        assert!(run(0.0, 10, step).iter().all(|v| near(*v, up)));
        let _ = std::fs::remove_dir_all(&nam);
    }
}
