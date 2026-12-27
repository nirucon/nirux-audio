# NIRUMIX: mix assistant

NIRUMIX makes mixing easier: the balance between tracks and instruments,
their frequencies, where they mask each other, levels and headroom. It is
fully useful without any AI, and can optionally ask an AI service (Claude,
ChatGPT, DeepSeek or a local server) for advice on the whole mix.

CLAP and VST3 only (no LV2: the instances must share one process and the
plugin starts helper threads).

## How to use it

1. Put one NIRUMIX last on every track you want in the picture, and
   optionally one on the master (role Master). Load the preset that fits
   (Drums: Kick, Snare, Ritual Percussion, Drum Bus; Bass; Guitars: Doom
   Guitar, Clean Goth Guitar; Vocals: Lead Vocal, Growl Vocal, Backing
   Choir; Keys: Pad/Drone, Synth Lead; FX: Ambience, Noise Wall; Master:
   Master Overview; the 0.6 additions are Snare, Ritual Percussion, Clean
   Goth Guitar, Backing Choir, Synth Lead and Noise Wall) or set Role and
   Priority by hand. Choosing a preset keeps the Genre you set.
2. Priority (1 low to 5 high) says what must be heard: the lead vocal is
   usually 5, the kick 4, pads and ambience 1 or 2. Masking is judged by
   it, and Unmask only ducks a track for tracks with a higher priority.
3. Choose the Genre profile on the instance you look at (each instance has
   its own Genre; the one whose editor is open is used for its view).
4. Play the song. Every instance shows the whole mix: Spectrum, Masking,
   Balance and Advice, with a ranked list of suggestions on the right.
5. Suggestions for this track have an APPLY button: NIRUMIX makes the
   change on this track's own corrective section (it never touches other
   tracks or other plugins). UNDO takes the last applied change back. To
   apply a suggestion for another track, open the NIRUMIX on that track.

The track name comes from the host (CLAP track info, VST3 channel context).
NAME opens the LCD to type your own (Enter stores it, Escape cancels;
empty: the host's name).
Tracks without any name get their role's name ("Guitar", "Guitar 2").

### Hosts: one process

Instances find each other through a registry inside the loaded library, so
they must run in the same process:

- REAPER: the default (plugins run inside REAPER) is right. Do not set
  NIRUMIX to "Run as: separate process" or "dedicated process".
- Bitwig Studio: set plugin hosting to "Within Bitwig" (or "Together"), not
  "By plug-in" or "Individually".
- Ardour, Carla, Qtractor: plugins share the host process by default.

### Measured before the fader

A plugin sees its track before the host's fader and pan. Leave the track
faders near 0 dB and use Trim for the balance (applied suggestions do), or
put NIRUMIX after any fader plugin.

## What it measures (analysis thread)

The audio thread only copies its output into a lock-free ring. One shared
background thread measures every instance 20 times a second:

- loudness after ITU-R BS.1770 (K-weighting): momentary, short-term (3 s)
  and a gated long-term level (an energy average of the momentary blocks
  with sound, about 10 s) used for the balance;
- sample peak and crest factor (3 s);
- stereo width (side to mid), correlation, and both below 150 Hz;
- a spectrum in 48 log bands (20 Hz to 20 kHz), smoothed short (300 ms) for
  the picture and long (gated, about 6 s) for masking and advice.

Paused or sleeping tracks keep their last picture (shown as PAUSED). A slot
whose instance stopped processing more than 15 minutes ago without being
removed is dropped. Up to 64 instances.

## The built-in advice

- Masking: for each pair, per band, how much the masker covers the bands
  that matter to the victim (within 20 dB of the victim's strongest band,
  the masker within 8 dB of it or louder), weighted by role pairs (kick and
  bass below 130 Hz, guitars or synths against vocals at 0.9 to 4.5 kHz,
  pads against anything at 180 to 550 Hz, bass and guitar at 90 to 320 Hz,
  and others) and by the priority difference. The masker gets an EQ dip at
  the centre of the collision (1.5 to 4.5 dB, Q from its width); a track
  that covers several others in one place "crowds" that range. If the
  victim has the higher priority, Unmask is offered as the dynamic
  alternative.
- Balance: every role has a target level per genre (Doom/Sludge, Death
  industrial, Dark ambient, Goth rock, Black metal, Folk/Pagan, Rock/Pop,
  and from 0.6 Lofi noir, Retro dark and Pagan/Martial). Lofi noir: the
  keys and a close voice lead, soft dusty drums, the upright bass under
  them. Retro dark: big drums, a driving synth bass and the lead synth up
  front, the voice one layer among them. Pagan/Martial (pagan and martial
  industrial): war drums and metal percussion carry it, chants and synths
  over them, noise and ambience close behind.
  The reference is fitted to the tracks (weighted by priority), so the
  targets are relative and do not depend on the number of tracks. Tracks
  more than 2 dB off get a Trim suggestion of about three quarters of the
  difference. With a Drums bus in the picture, kick, snare and percussion
  are balanced against the bus and left out of the rest.
- Headroom: peaks above -1 dBFS (bring them to about -6), very quiet tracks,
  a very loud master, low crest factors on drums and the master.
- Low end: stereo content below 150 Hz gives a Mono bass suggestion; a
  negative correlation a polarity warning.
- Rumble: vocals, backing vocals, snare, percussion, FX and guitars with
  energy below what their role needs get a high-pass suggestion.

## The corrective section (on the track itself)

Trim, a 24 dB/oct high-pass, four EQ bands (bells; band 1 also a low shelf,
band 4 a high shelf), Width and Mono bass (the side signal is high-passed
at 24 dB/oct below the Mono bass frequency), and Unmask. "Fixes" off moves
all of them smoothly to neutral for comparison. Everything is smoothed per
32 samples; there is no latency.

Unmask: every instance measures ten octave bands of its own signal at block
rate and publishes them. An instance with Unmask on reads, each block, the
loudest band level at its Unmask frequency among the running tracks with a
higher priority (not the master). The dip is full when that key is no more
than 6 dB below this track in the band and zero when it is 24 dB below or
quieter than -60 dB; attack 10 ms, release 150 ms. The meter under the
Unmask knobs shows the dip and whom it ducks for. The key level is at most
one block old.

Offline (a bounce, 1.9.0) Unmask keys by the render's own clock: every
instance stamps the levels it publishes with the samples it has rendered,
keeps the last two, and a key is the other track's levels from the end of
the previous block. Live instances and offline ones never key each other,
and the wall clock (the 500 ms a key may be old live) plays no part, so
a bounce is the same bit for bit whatever order the tracks run in, how
fast the machine is or what plays live meanwhile.

## Optional AI advice

Nothing is sent until you press ASK AI and then SEND. ASK AI first shows,
in the Advice view, the exact text that will be sent and where it goes.

### Setup

Create `~/.config/nirux-audio/ai.toml` (`$XDG_CONFIG_HOME` is honoured).
Pressing ASK AI without a config writes `ai.example.toml` there (no key in
it) and explains the setup. Keys:

```toml
provider = "anthropic"          # "anthropic", "openai", "deepseek" or "openai-compatible"
model = "claude-sonnet-5-5"     # defaults: claude-sonnet-5-5, gpt-4o-mini, deepseek-chat
api_key_file = "~/.config/nirux-audio/anthropic.key"   # a file with only the key (chmod 600)
# api_key = "..."               # or the key itself
# api_key_env = "ANTHROPIC_API_KEY"   # or an environment variable
# base_url = "http://127.0.0.1:11434/v1"   # required for openai-compatible
# max_tokens = 4000
```

A relative `api_key_file` is read from `~/.config/nirux-audio/`. For a
local server (llama.cpp, Ollama, LM Studio) use `openai-compatible`, a
`base_url` and a `model`; the key may be left out.

Endpoints:

- anthropic: POST `https://api.anthropic.com/v1/messages`, headers
  `x-api-key`, `anthropic-version: 2023-06-01`,
  `content-type: application/json`; body
  `{"model", "max_tokens", "messages": [{"role": "user", "content": ...}]}`.
- openai: POST `https://api.openai.com/v1/chat/completions` with
  `authorization: Bearer KEY`; body `{"model", "max_completion_tokens",
  "messages"}`.
- deepseek: POST `https://api.deepseek.com/chat/completions` (OpenAI
  compatible) with `max_tokens`.
- openai-compatible: POST `<base_url>/chat/completions`.

### Exactly what is sent

One user message of plain text (a few KB), never audio:

- the instructions: answer with a short explanation and a JSON list of at
  most 8 suggestions in the shape below, and what NIRUMIX can change;
- the genre profile and your goal (typed with GOAL on the Advice view);
- the mix loudness and peak (from the master, else the sum of the tracks);
- per track: its name, role, priority, gated loudness (LUFS), peak, crest,
  width, correlation, low-end correlation, the fixes in use (trim,
  high-pass, EQ in use, width, mono bass, Unmask), and its long-term
  spectrum summarised in eight bands (sub, bass, upper bass, low mids,
  mids, upper mids, presence, air) as dB values;
- the masking NIRUMIX found (who masks whom, where, how badly), each
  track's deviation from its balance target, and NIRUMIX's own suggestions.

Nothing else: no file names, no project name, no host name, no audio.

### How it is sent

The request runs on a background thread with the system `curl`. curl is
started as `curl --config -` and reads the URL, the headers (including the
API key) and the body file name from its standard input, so the key never
appears in the process list or in a command line. The JSON body is written
to a temporary file created with mode 0600 in `$XDG_RUNTIME_DIR` (or the
temporary directory) and deleted right after. Timeouts: 15 s to connect,
180 s in all. Status and errors flash in the LCD.

### The answer

The model is asked for a short explanation and a JSON list of suggestions:

```json
[{"track": "Bass DI", "action": "eq", "band": 2, "freq": 60, "gain_db": -2.5, "q": 1.4, "reason": "room for the kick"}]
```

`action` is one of `gain`, `eq`, `low_shelf`, `high_shelf`, `highpass`,
`mono_bass`, `width` (`gain_db` or `width` is the target width in percent),
`unmask` (`gain_db` is the depth) or `info`. The reader is tolerant: a
```json fence or a bare list, numbers as strings ("60 Hz", "+2 dB"),
common synonyms for actions, a list cut off by the token limit (the
complete entries are kept) and answers without a list (the text is kept).
Unknown actions and suggestions without a valid frequency are dropped.
AI suggestions appear in the Advice view and at the top of the list, marked
AI, and apply and undo exactly like the built-in ones, on the track they
name only.

## Text entry

The goal and the track name are typed in the LCD, like preset names and
typed values: click GOAL (Advice view) or NAME (the track strip), type,
then Enter stores the text and Escape cancels. This uses the kit's
`Shared::request_text`; the editor takes keyboard focus while the LCD is
open, so it works in every host that lets a plugin window have the
keyboard (the same as typing a value with a right click). Both texts are
saved with the project. The kit's LCD entry takes up to 24 characters.

## Cost

Measured in the release tests (48 kHz stereo, every fix on): about 0.3 % of
one core for the audio thread and about 0.4 % for the analysis share of
one instance. The editor redraws the Mix view at most eight times a second
and only when what it shows changed; a moving frame takes about 0.2 to
0.5 ms.

## Files

- `src/registry.rs`: the process-wide track registry, sample rings and the
  analysis thread.
- `src/analysis.rs`: loudness, peaks, stereo and the band spectrum.
- `src/mix.rs`: masking, balance, the checks and the ranked suggestions.
- `src/dsp.rs`: the corrective section and Unmask.
- `src/apply.rs`: suggestions to parameter changes, and undo.
- `src/ai.rs`, `src/json.rs`: the AI config, request, curl and answer.
- `src/ui.rs`: the displays and the mouse.
- `src/demo.rs`: synthetic tracks for the tests and the `snap` example
  (`NIRUMIX_VIEW=0..3` shows other views, `NIRUMIX_TEXT=text` the goal
  being typed in the LCD).
