# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project
follows [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- The README and the manual say how to install the plugin with Homebrew on macOS.

## [1.0.0] - 2026-12-24

The first public, stable release, made for OxiGuitar 1.0. The versions before it were for testers and aren't supported.

### Changed

- Built on OxiGuitar's v1.0.0 SDK.
- **Any release of the MIDI plugin will do**: the manifest and the packages no longer ask for a version of it, and the tests take its newest release instead of a pinned one.

## [0.11.1] - 2026-12-20

### Changed

- **OxiGuitar's SDK v0.29.3** (from v0.29.0), and the manifest asks for plugin interface 3.3 (from 3.2). The README and the manual's Requirements say OxiGuitar 0.29 or later, without the notes on what older releases of the plugin needed; the Cargo.toml comments no longer tell the SDK's history. Dependencies updated in Cargo.lock.
- **nam-rs's `fma` feature** where nam-rs plays the models (Intel Macs, and x86_64 processors without the x86-64-v3 level): on a processor with AVX2 and FMA, such as any Intel Mac that runs a current macOS, the library picks its fused code while running and the models take less of the processor; elsewhere the same file runs the plain code. Cargo.lock holds generator, which NeuralAmpModeler-rs takes through loom, at 0.8.11 so windows-link keeps one copy.
- Screenshots retaken in the dark theme, with the current window: the Wah-wah and Amp Model sections with their arrows (track-order.png).
- Screenshots retaken in the dark theme, with the current window: the Amp Model section, its cabinet list and the no-cabinet advice; the manual's How to use it shows the Amp Change window and the NAM mark it leaves above the beat.
- The manual's whole-window picture shows a bass track playing through a model and a built-in cabinet, in the dark theme.
- Fewer needless copies: clones the compiler doesn't need, and conversions that only cloned, are gone; a model's name without an extension no longer allocates when it has one.

## [0.11.0] - 2026-12-11

### Added

- **Preferred amp models** (#39): Plugins → NAM Settings… picks a model, or (none), for each kind of guitar and bass (General MIDI's eight guitars and eight basses). A guitar or bass track with no amp settings of its own then plays through its instrument's preferred model, in any song, and its Amp Model section shows it; anything set on the track, or kept for it in the song's `.oxg` file, wins. Opening a song with such tracks asks whether to set them to the preferred models (Set writes each into its track, one step Undo takes back per track; Leave writes nothing), with "Don't ask again"; "Ask to set preferred profiles" in NAM Settings turns the question back on. The automation tools start from and list what such a track plays.

- **Amp changes mid-song** (#44): the palette's Plugins section has **NAM** (Amp Change), which opens a window with the Amp Model section's controls on the caret's beat. OK puts the change on the beat, and the track plays through that amp from there until the next change or the end of the song; the track keeps its own amp for before. A small bold "NAM" is drawn above each changed beat, and clicking it, or the palette button on that beat, opens the change again; its red X removes it. Each change written or removed is one step Undo takes back, saved in the song's `.oxg` file. Playback started anywhere uses the amp in force there. The switch is immediate (no crossfade), and the track stays lined up by its own amp's delay. A hidden automation tool, `amp-change`, does the same for other plugins and the command line, and `amps` lists the changes.

### Changed

- **nam-rs 0.5.1** (from 0.4.0; #41), the engine on Intel Macs and on x86_64 processors without AVX2 and FMA. Its LSTM models run about twice as fast, it loads more kinds of `.nam` file (Linear, Sequential and five more activations), and a few files it used to play wrongly now play as NAM's own code plays them. A model now starts settled against silence as NAM does, so the plugin no longer warms it up itself; an LSTM's first note no longer carries the end of its startup sound. It still plays what NeuralAmpModeler-rs plays, to within 2e-7.

### Security

- **serde 1.0.230**: 1.0.229 was yanked, which failed the licence and advisory check.
- **serde_json 1.0.157** (RUSTSEC-2026-0649, RUSTSEC-2026-0650): a JSON value from untrusted input could overflow the stack, and a `RawValue` read from a map skipped validation.

## [0.10.1] - 2026-12-07

### Added

- **The manifest names the manual** (mateusrdp/oxiguitar-ai#29): its new `manual` key gives the address of this plugin's manual, https://mateusrdp.github.io/oxiguitar-nam/, where OxiGuitar's AI assistant reads how to use the plugin. Older versions of OxiGuitar ignore the key. The SDK is at its tag, `v0.29.0` (plugin interface 3.3), whose manifest check knows the key; the plugin still asks for interface 3.2.

## [0.10.0] - 2026-12-02

### Added

- **Automation** (mateusrdp/oxiguitar-ai#26): two hidden tools that other plugins (such as the AI assistant) and the command line run with options, shown in no menu. `amp` sets what the Amp Model section sets, on any guitar or bass track: on or off, the model, the cabinet and the levels, with tracks named by number, by name or as "all", and models and cabinets by their path, file name or a part only one of them has. `amps` lists the models and cabinets that can be picked and each track's amp, as JSON. Each change is one step Undo takes back. Needs OxiGuitar with plugin interface 3.2 (the SDK is pinned to mateusrdp/oxiguitar#373's commit until its release).

### Fixed

- **CI's x86-64-v3 job on Windows no longer fails on an Intel runner** (the Release 0.9.0 run stopped on it): the check that the processor has the level's features reads Git Bash's `/proc/cpuinfo`, which spells the flags by vendor, so it now runs on Linux only.

## [0.9.0] - 2026-11-30

### Changed

- **NeuralAmpModeler-rs 4.0** (from 2.0; #35). Nothing the plugin calls changed: the loader, the model, the cabinet's partitioned convolution and its latency are the same, and the builds still play what nam-rs plays.
- **NeuralAmpModeler-rs plays on Windows too** (its 4.0 builds there; its authors call Windows 11 support experimental). Windows ARM64's `nam.oxp` always uses it, as aarch64 Linux and Apple Silicon do; Windows x86_64 gets a second file, `nam-x86-64-v3.oxp`, for processors with AVX2 and FMA, as Linux x86_64 has, and `manifest-x86-64-v3.json` now allows `windows` beside `linux`. nam-rs stays for what 4.0 still can't run: Intel Macs, and x86_64 processors without the x86-64-v3 level (no fallback in the library). CI's "NAM for x86-64-v3" job runs on Windows as well as Linux, and "NAM on aarch64" on Windows ARM64. The Windows installer and zip need mateusrdp/oxiguitar-packages#64 to hold the second file under its own name.

## [0.8.1] - 2026-11-30

### Changed

- **A shorter Amp Model section** (mateusrdp/oxiguitar#353; it was "Amp (NAM)"): a power button beside the model list (green on, red off) in place of the "Play this track through an amp model" box, the model list without its caption, and a speaker icon for the cabinet. The clean-guitar hint, the folder line, "No amp models found yet" and the link to the manual are gone; the footer still says once when the nam folder has no models or cabinets, with the link. A missing model's line says "(missing)".

## [0.8.0] - 2026-11-29

### Changed

- **Plugin interface 3.0** (mateusrdp/oxiguitar#358): the manifest asks for `"3.0"` and the SDK is at its tag, `v0.25.0`. Interface 3.0 keeps one version of every message and nothing for older plugins. Its track section is a view of place `track` in the manifest, for guitars and basses as before. The tests use the MIDI plugin's first release for 3.0, v0.6.0. It needs OxiGuitar 0.25 or later, which no longer loads plugins built for interface 2.

## [0.7.0] - 2026-11-29

### Changed

- **Plugin interface 2.0** (mateusrdp/oxiguitar#346): the manifest asks for `"2.0"` and the SDK is at the tag `v0.24.0`. Interface 2.0 is 1.16 without the plugin UI OxiGuitar drew itself; nothing else changes for this plugin. It needs OxiGuitar 0.24 or later, which no longer loads plugins built for interface 1.

## [0.6.0] - 2026-11-25

### Changed

- **The Amp (NAM) section is drawn in Slint** (mateusrdp/oxiguitar#346, plugin interface 1.16): `ui/nam.slint`, packed in the plugin file, which OxiGuitar runs with its own widgets, fonts and colours. Same choices as before; the clean-guitar hint is one line that wraps, and the plugin opens the manual's link in the browser itself (`https://` only). The plugin needs OxiGuitar 0.23.0 or later (it already did, since its plugin file is an archive); the README and the manual now say so.

## [0.5.0] - 2026-11-25

### Changed

- **The plugin file is a tar archive** (mateusrdp/oxiguitar#347): `build-oxp.sh` packs `manifest.json` first and the library second (`plugin.so`, `plugin.dll` or `plugin.dylib`), as OxiGuitar 0.23 and later read plugin files, which older OxiGuitars can't load. The SDK is at OxiGuitar v0.23.0 (interface 1.16); the host test names no display system (`NO_DISPLAY`), as the SDK now has it. The x86-64-v3 build is packed with `manifest-x86-64-v3.json`. `scripts/midi.sh` packs the MIDI plugin it builds as an archive too, and refuses a release of the format before; the tests take MIDI 0.2.6 (`MIDI_REF`), since 0.2.4 misses this SDK's real-time check on its notes' start. `scripts/test-all.py` 1.1.0, as in every repository.

### Added

- **Every test with one command** (mateusrdp/oxiguitar#273): `scripts/test-all.py` builds and runs all of this repository's tests, and tests the plugin against the newest OxiGuitar release, with a progress bar, a summary to paste into an issue and a log to diagnose from. The manual has a Features page naming the tests of every feature (CI checks it) and a Testing page.

### Changed

- **CI outlasts a slow Ubuntu mirror**: it installs packages with `scripts/apt-install.sh`, the same file as in every OxiGuitar repository. apt is stopped only when its downloads have not grown for 2 minutes, then tried again on the next mirror; while they grow, it may take as long as it needs (24 Nov 2026: fixed 5-minute tries failed jobs on mirrors at 80 to 185 kB/s).
- **The manual is the plugin's own** (OxiGuitar #325): `docs/manual`, published at https://mateusrdp.github.io/oxiguitar-nam/. The advice dialogs link to its page on where models go instead of a page of OxiGuitar's.
- **The manual explains the ideas behind the plugin** (its overview, with pictures), shows how to use it with screenshots, says in Architecture and strategy what it can't do yet, what is left out on purpose and where help is wanted, and has a Credits page listing every project it uses, with links and thanks. The README has a plain-words introduction and a Credits section.

### Fixed

- `scripts/midi.sh` with no ref fetches the newest MIDI release again: it asked for `releases/latest`, which answers 404 while every release is a pre-release, and looked in the zip for `midi.oxp`, which is named `midi-VERSION-SYSTEM-ARCH.oxp`.

## [0.4.2] - 2026-11-17

### Changed

- The `nam` folder is asked for by its name (`host.folder`, interface 1.8), as OxiGuitar no longer knows it (the core owns nothing of a plugin, OxiGuitar's ADR 0012; mateusrdp/oxiguitar#308 retires the folder names it knew). Nothing changes for users.

## [0.4.1] - 2026-11-16

### Changed

- **NeuralAmpModeler-rs plays wherever it builds**, now that its 2.0
  runs on ARM64: `nam.oxp` on Linux ARM64 and the Apple Silicon half of
  the macOS file use it too, as `nam-x86-64-v3.oxp` does on Linux
  x86_64, about ten times faster than nam-rs (a cabinet sounds 64 frames,
  1.3 ms at 48 kHz, late there, and the other tracks wait for it). nam-rs
  stays where NeuralAmpModeler-rs can't build: Windows, Intel Macs and
  `nam.oxp` on Linux x86_64 (processors without AVX2 and FMA). The
  NeuralAmpModeler-rs builds read the model files with it too (the ARM64
  ones hold no nam-rs at all), and whether a capture holds a cabinet is
  read the same way in every build, as nam-rs reads it.
### Added

- **A Flatpak extension**, `io.github.mateusrdp.OxiGuitar.Plugin.nam`, in
  the release and in OxiGuitar's Flatpak repository, for OxiGuitar
  installed as a Flatpak. 0.4.0 was released without it: its release was
  built just before the packaging gained Flatpak extensions.

## [0.4.0] - 2026-11-16

### Changed

- **`nam-x86-64-v3.oxp` uses NeuralAmpModeler-rs 2.0** (from 1.0.1). Its
  cabinet adapter now takes pieces of any size at a constant latency of one
  partition (64 frames), so the plugin hands it the track's sound as it
  comes and takes the latency from the adapter: a cabinet still sounds
  1.3 ms late at 48 kHz, not 2.7 ms. The amp models sound as before.

- **The amp says where it goes in a track's chain** (mateusrdp/oxiguitar#293):
  `"order": 200` on the effect, plugin interface 1.8. OxiGuitar no longer
  keeps a list of plugin ids for the default order of a track's effects;
  each effect's manifest says it (pedals 100, amp models 200, equalizers
  300), and the Track tab's arrows still change it for a track. The plugin
  now needs OxiGuitar 0.20.0 or later (interface 1.8), whose tag the SDK
  comes from.

## [0.3.0] - 2026-11-08

### Added

- **Knowledge graph analysis** (Understand Anything): the `.ua/knowledge-graph.json` captures the project's architecture — 36 nodes, 52 edges across 7 layers and an 8-step guided tour — for navigation and documentation. Generated by the `/understand` command.

### Changed

- **Input and Output follow the track's section while the song plays**
  (mateusrdp/oxiguitar#232): moving either slider changes the sound at
  once, the level gliding to the new one in about 10 ms so nothing clicks.
  Turning the amp on or off, or another model or cabinet, loads files, so
  it is heard when the song next starts, as before. Needs OxiGuitar 0.14
  (plugin interface 1.5): the SDK is the tag v0.14.0.

## [0.2.0] - 2026-11-04

### Added

- While a track's amp is on, the section Amp (NAM) says under the model how to feed it a clean guitar: set the track's Sound (the MIDI plugin's section) to "Like clean guitars" (mateusrdp/oxiguitar#152). A NAM capture expects a clean guitar; a track whose General MIDI program is overdriven or distortion would otherwise go into the amp already distorted.

### Changed

- The release and publish workflows call oxiguitar's at v0.12.1, whose install check passes on Fedora's rpm (which now refuses unsigned packages without `--nosignature`).

## [0.1.0] - 2026-11-02

First release in a repository of its own (mateusrdp/oxiguitar#165). The
plugin (`oxiguitar.nam`, file `nam.oxp`) is the one of OxiGuitar 0.11.0, with its
history.

### Added

- `build-oxp.sh`, and a contract test that builds the `.oxp` file and checks
  it through OxiGuitar's plugin host.
- `release.yml`: test builds, and on a `v*` tag a draft release with the
  packages for each system; `publish.yml`.

### Changed

- The plugin SDK is a git dependency on the `v0.11.0` tag of
  mateusrdp/oxiguitar (plugin interface 1.4). The plugin sits at the
  repository's root.
