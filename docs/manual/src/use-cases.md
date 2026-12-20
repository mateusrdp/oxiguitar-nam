# How to use it

## 1. Get some models

The plugin plays files you bring. Before you start, put at least one amp model in the `nam` folder:

| System | The `nam` folder |
| --- | --- |
| Linux | `~/.local/share/oxiguitar/nam/` |
| macOS | `~/Library/Application Support/OxiGuitar/nam/` |
| Windows | `%APPDATA%\OxiGuitar\nam\` |
| OxiGuitar's Flatpak | `~/.var/app/io.github.mateusrdp.OxiGuitar/data/oxiguitar/nam/` |

- **Amp models** are `.nam` files. [TONE3000](https://www.tone3000.com/) has thousands for free, from famous amps to boutique pedals. Each page says what it captures and its licence. A "full rig" or "with cab" capture already includes its cabinet.
- **Cabinets** are `.wav` impulse responses. You don't need any to start: four come built in. Speaker makers and many sites offer free ones.

Subfolders are fine, up to five deep, so you can keep `Amps/`, `Pedals/` and `Cabs/` apart.

## 2. Turn the amp on for a track

1. Click a note of a guitar or bass track, and choose the **Track** tab on the right.
2. Scroll down to **Amp Model** and pick a model from your files in the first list. Picking one turns the amp on; the power button beside the list turns it on (green) and off (red).
3. Pick a cabinet in the list beside the speaker icon: **From the model** uses none if the model has its own and the default built-in cabinet otherwise; **None** turns it off; or pick one of the four built-in cabinets or a `.wav` of your own.

![The Amp Model section: the amp on, a model chosen, the cabinet the model asks for, and the Input and Output sliders](images/nam-section.png)

![The Cabinet list: From the model, None, and the four built-in cabinets](images/nam-cabinet-menu.png)

If your `nam` folder has no models, or no cabinets of your own, a dialog says so once and tells you where to put them:

![A dialog saying the nam folder holds no cabinet impulse response, so only the four built-in cabinets can be picked](images/nam-no-cabinet.png)

## 3. Feed it a clean guitar

A real amp expects a clean guitar, and so does a profile. If the track's instrument is already a distorted guitar, the amp distorts a distorted sound and it turns to mush. Set the track's instrument, at the top of the same tab, to a clean electric guitar.

## 4. Set the drive and the level

- **Input** drives the amp harder or softer, from −24 to +24 dB, like the volume knob on your guitar. More input means more distortion on a crunchy amp.
- **Output** sets the track's level after the amp, so a loud model doesn't drown the band.

Both work while the song plays, so set them by ear.

## Use different amps on different tracks

Each track has its own section. A rhythm guitar through one amp, a lead through another and the bass through a bass amp all play together.

## Change the amp in the middle of a song

A clean verse and a distorted chorus on one track: put the caret on the first beat of the chorus and click **NAM** in the palette's Plugins section. A window opens with the same controls as the Amp Model section. Pick the amp, cabinet and levels for the chorus and click OK. A small bold **NAM** now sits above that beat, and from there on the track plays through the new amp, until the end of the song or the next change. Put another change on the first beat after the chorus to go back to the verse's sound.

The track keeps its own amp: a change only swaps what plays from its beat on. Before the first change the track plays the amp its Amp Model section shows. Wherever you start playing, you hear the amp that is in force at that point, so starting in the chorus plays the chorus amp.

To edit a change, click the **NAM** above its beat, or put the caret on it and click **NAM** in the palette again. The window opens with that change's settings; OK keeps what you change. The red **X** at the bottom left removes the change. Edit → Undo takes back each change you write or remove. Changes are saved in the song's `.oxg` file beside it.

![The Amp Change window: the amp on, a model, the cabinet, the Input and Output sliders, OK and Cancel](images/amp-change.png)

![The small bold NAM drawn above the beat where the amp changes](images/amp-change-mark.png)

## Pick an amp for each kind of guitar

If you mostly play through the same few amps, pick them once instead of on every track. **Plugins → NAM Settings…** lists every kind of guitar and bass a track can be (nylon-string, steel-string, jazz, clean, muted, overdriven and distortion guitar, guitar harmonics, and the eight basses), each with a list of your models and **(none)** at the top. OK keeps what you picked; Cancel forgets it.

From then on, a guitar or bass track that has no amp settings of its own plays through the model you picked for its instrument, in any song you open. Its Amp Model section shows that model, and the amp on. Anything you set on the track itself wins: pick another model, or none, and that track keeps your choice. A track whose song already keeps an amp for it in its `.oxg` file keeps that one too. **(none)** leaves that kind of guitar alone.

When you open a song with such tracks, OxiGuitar asks whether to set them to your preferred models. **Set** writes each one into its track, so the song keeps it (saved in its `.oxg` file when you save) and plays the same if you change your preferences later; Edit → Undo takes each track back. **Leave** writes nothing, and the tracks still play through your preferred models. Tick **Don't ask again** to stop the question; **Ask to set preferred profiles** in NAM Settings turns it back on.

The instruments are General MIDI's, the ones a track's instrument list offers. General MIDI has no twelve-string guitar, so a twelve-string track uses whichever guitar its instrument is set to.

## Let another plugin set the amps

Other plugins can set a track's amp for you, through three tools of this plugin that are in no menu: `amp`, `amp-change` and `amps`. The AI assistant uses them when you ask it something like "put the Marshall model on the rhythm guitar", "turn the amp off on every track" or "switch the lead to the Plexi from bar 17". `amp-change` puts a change on the first beat it is told about on each track, as the palette's NAM button does, or removes it. They do exactly what the Amp Model section does (a track playing through a preferred model starts from it), and Edit, Undo takes each change back. A model is named by its file, or by a part of its name that only one file has; if two files match, the plugin asks for more of the name.

## Put the equalizer before or after the amp

If you also use the equalizer or the wah-wah plugin, each effect has its own section on the Track tab, in the order they play. The small arrows at the right of a section's title move it up or down:

![The Wah-wah and Amp Model sections on the Track tab, each with arrows at the right of its title to move it up or down](images/track-order.png)

## Example: the whole window

![OxiGuitar with a bass track on the page and the Track tab's Amp Model section playing it through a model and a built-in cabinet](images/nam-window.png)
