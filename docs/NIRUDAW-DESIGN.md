# NIRUDAW design

NIRUDAW is the lean DAW of the NIRUX audio suite. It records, edits, mixes
and plays live with the nirux-audio instruments and effects, and nothing
else: no third-party plugins, no notation. This document is the plan the
code follows; where the code and this text disagree, the code is fixed or
this text is updated in the same commit.

Goals, in order: it never stops the sound, it is simple to understand, it
is fast and light (near zero CPU when idle, start and project load under
one second), it looks like the rest of the suite, and it is played from
the keyboard as much as from the mouse.

## 1. Where it lives

```
crates/nirudaw/            its own Cargo workspace (see below)
  Cargo.toml               package nirudaw, binary `nirudaw`
  src/main.rs              command line: UI, --engine, new, render, export, info
  src/model.rs             the project: tracks, clips, notes, automation, parts
  src/ops.rs               every edit as an Op; apply, undo, redo
  src/tempo.rs             tempo and meter map, beats <-> samples, bars
  src/project.rs           folders, load, save, autosave, versions, templates
  src/plugins.rs           the registry of every nirux-audio plugin (Slot)
  src/engine/              the sound: program, rt, media, record, click,
                           meters, limiter, offline, control, io
  src/ipc.rs               engine <-> UI protocol and framing
  src/export.rs            mix, region and stems to WAV and FLAC, normalize
  src/rpp.rs               REAPER project export
  src/midiedit.rs          quantize, humanize, legato, transpose, split, join
  src/scales.rs            scales for highlight and lock
  src/controllers.rs       MPK mini 3, nanoKONTROL2, FCB1010 maps, learn
  src/devices.rs           device profiles, latency
  src/mirror.rs            backup laptop following over the network
  src/ui/                  the X11 windows and the four views
assets/nirudaw.desktop, assets/nirudaw.svg
```

**Why a separate workspace.** Every plugin crate ends with
`niruaudio::export_plugin!`, which exports `clap_entry`, `GetPluginFactory`
and the LV2 symbols with `#[no_mangle]`. Linking 37 plugin crates into one
program gives 37 definitions of the same symbols. niruaudio gets a feature
`embed` that turns `export_plugin!` into nothing. Cargo unifies features
inside one build, so if NIRUDAW were a member of the main workspace, a
`cargo build --workspace` would build every plugin `.so` without its entry
points. `crates/nirudaw` is therefore its own workspace (the root workspace
`exclude`s it), with its own `Cargo.lock` and target directory, and turns
on `niruaudio/embed` only there. The bundle builds it with a second cargo
call (`--manifest-path crates/nirudaw/Cargo.toml`); CI runs fmt, clippy and
tests on it the same way.

Plugins are hosted in process through the `niruaudio::plugin::Plugin`
trait and `Instance<P>`, exactly as the CLAP and VST3 wrappers do. There
is no CLAP layer, no scanning and no sandbox: every plugin is ours and
known at compile time.

## 2. Processes

```
 nirudaw (UI process)                nirudaw --engine (engine process)
 +------------------------+  unix   +-----------------------------------+
 | X11 windows, views     |  socket | control thread: project, undo,    |
 | local copy of project  |<------->| compile, IPC, autosave, MIDI map, |
 | sends Ops, gets status |  JSON   | recording writers, mirror         |
 +------------------------+         | RT thread: JACK/ALSA/null callback|
                                    | plugin editor threads             |
                                    +-----------------------------------+
```

* The **engine** owns the authoritative project, the undo history, the
  audio device, the plugin instances and the recordings. It keeps playing
  whatever happens to the UI.
* The **UI** is a client. It holds a copy of the project, applies the same
  Ops locally for an immediate picture, and sends them to the engine,
  which applies them and broadcasts them to every client. On connect (and
  after undo, redo, load) the engine sends the whole project.
* The socket is `$XDG_RUNTIME_DIR/nirudaw/engine.sock` (0700 folder). One
  engine per user (`niruio::app::claim`). Running `nirudaw` connects to a
  running engine or starts one (`nirudaw --engine`, detached with setsid)
  and connects.
* **A UI crash never stops the sound.** The engine notices the connection
  drop. If the UI did not say goodbye, the engine starts a new UI after one
  second (at most five times a minute), which connects and gets the
  project and the transport state back. Closing the main window is a
  goodbye: the engine saves the autosave and stops.
* An engine without any UI and without playing for 10 minutes writes its
  autosave and exits.
* **Plugin editors** (the kit's own editor windows) run on their own
  threads inside the engine process, as they do inside any host. They are
  the suite's mature, tested code; the new and complex UI code is the part
  that runs in the separate process.

### Protocol

Frames are a 4-byte little-endian length and a UTF-8 JSON object
(serde_json). UI to engine: `Hello`, `Op`, `Undo`, `Redo`, `Transport`
(play, stop, record, locate, loop, click), `Live` (part go, next, hold,
record), `Panic`, `OpenEditor`, `Save`, `SaveAs`, `Open`, `New`,
`Export`, `Device` (list, open, measure latency), `Learn`, `Mirror`,
`Bye`. Engine to UI: `Project` (all), `Applied` (an Op with the project
version), `Status` (position, transport, meters, CPU, xruns, live state;
at most 30 a second while something moves, nothing while idle), `Devices`,
`Progress` (export), `Message` (a line for the status bar).

Meters travel in `Status` as small arrays (peak and RMS per track, master
loudness and true peak). Thirty small frames a second cost nothing next to
drawing.

## 3. The project

One folder per project: `~/Music/NIRUDAW/<name>/`

```
project.json          the project (pretty JSON, human readable)
autosave.json         written every 60 s when there are unsaved changes
versions/             project-YYYYMMDD-HHMMSS.json, one per save, last 50
media/                recordings and imported audio (32-bit float WAV)
media/*.peaks         waveform overview caches (rebuilt when missing)
live/                 Live recordings, one folder per take
export/               bounces and stems
```

`project.json`, abridged:

```json
{
  "format": "nirudaw-project 1",
  "name": "Ensamverk 01",
  "sample_rate": 48000,
  "time": { "mode": "bars", "tempo": [{"beat": 0.0, "bpm": 72.0}],
            "meter": [{"beat": 0.0, "num": 4, "den": 4}] },
  "tracks": [{
    "id": 1, "name": "DRONE", "kind": "instrument", "color": 2,
    "instrument": {"id": 11, "plugin": "nirudrone", "state": "...", "bypass": false},
    "fx": [{"id": 12, "plugin": "nirutape", "state": "...", "bypass": false}],
    "input": {"midi": "all", "audio": [0, 1]},
    "volume_db": 0.0, "pan": 0.0, "mute": false, "solo": false, "phase": false,
    "sends": [{"to": 7, "level_db": -6.0, "pre": false}],
    "output": null, "arm": false, "monitor": "auto",
    "clips": [{"id": 3, "start": 0.0, "name": "drone",
               "midi": {"len": 16.0, "notes": [[0.0, 16.0, 38, 90, 0]],
                        "cc": [{"cc": 74, "points": [[0.0, 0.2], [16.0, 0.9]]}]}}],
    "automation": [{"target": {"param": [11, "darkness"]},
                    "points": [[0.0, 0.3], [32.0, 0.8]]}]
  }],
  "master": {"fx": [], "volume_db": 0.0, "limiter": true, "ceiling_db": -1.0},
  "parts": [{"id": 1, "name": "INTRO", "start": 0.0, "end": 32.0,
             "hold": true, "change": "bar", "fade_ms": 0}],
  "markers": [], "loop": {"on": false, "start": 0.0, "end": 16.0},
  "punch": {"on": false, "start": 0.0, "end": 0.0},
  "click": {"on": false, "count_in": 1, "out": "main", "volume_db": -12.0}
}
```

* **Time** is in beats (quarter notes, f64) everywhere in the model.
  Bars come from the meter map. **Free time** (`"mode": "free"`) is the
  same model with a hidden fixed tempo of 60 BPM, so one beat is one
  second; the ruler shows minutes and seconds and nothing snaps to a grid.
* **MIDI clips** keep notes relative to the clip start as `[start, length,
  key, velocity, channel]`, and controller lanes (CC numbers, `"pb"` for
  pitch bend, `"at"` for channel pressure) as points. Velocity is edited
  on the notes themselves.
* **Audio clips** reference a file in `media/` with `src` (first frame in
  the file) and `frames` (length); `start` is in beats. Audio does not
  stretch with tempo: a clip keeps its length in time. Fades in and out
  are in frames, `gain_db` is the clip gain.
* **Takes.** A clip has `takes` (one or more sources: a file and offset
  for audio, a note list for MIDI) and `take` (the one that plays). Loop
  recording makes a take per pass. Splitting a clip keeps every take in
  both halves, so "the best take per section" is: split, then pick. Takes
  are invisible while a clip has only one.
* **Plugin state** is the kit's own state text (`save_state` /
  `load_state`), the same text the CLAP and VST3 builds save, so a slot
  sounds the same in REAPER, in the apps and in NIRUDAW.
* **Automation** targets `volume`, `pan`, `send` (index), `param` (slot
  id and parameter key) and `master`. Points are `[beat, value]` in the
  target's own unit (dB, -1..1, the parameter's plain value), joined by
  straight lines.
* **Ids** are numbers unique in the project (tracks, clips, slots, parts);
  Ops refer to ids, never to positions in a list.

### Undo, autosave, versions

Every change is an `Op` (add track, move clips, set notes, set parameter,
...). The engine applies it to the project and pushes the previous project
on the undo stack. Tracks and clips are behind `Arc`, so keeping the old
project costs a list of pointers, not a copy; an edit clones only the clip
or track it touches (`Arc::make_mut`). Undo and redo swap projects. The
stack keeps 500 steps.

A plugin's own knobs live in the plugin (its editor, MIDI, automation).
The control thread reads the states of changed plugins when they have been
still for 700 ms and records a single `SetSlotState` step, so plugin edits
undo too. Undo of such a step loads the old state into the instance.

Autosave writes `autosave.json` 60 s after the first unsaved change
(atomic: write, fsync, rename). Save (`Ctrl+S`) writes `project.json` and
a copy in `versions/`. Opening a project whose autosave is newer than its
`project.json` offers the autosave in the project panel (no popup).

### Templates

* **Empty:** no tracks, a master.
* **One synth + one audio track:** NIRUSYNTH on an instrument track, an
  audio track on input 1.
* **ENSAMVERK:** DRONE (NIRUDRONE), MELODY (NIRUSVARTSYNTH), PULSE
  (NIRUPULSE), TEXTURE (NIRUSOUNDSCAPES) and the send busses ROOM
  (NIRUSPACE big hall), TAPE (NIRUTAPE delay settings: NIRUDELAY tape
  mode), GRID (NIRUDELAY digital), DIRT (NIRUDIST). Every instrument track
  sends a little to ROOM; parts INTRO, BUILD, CORE, DECAY with hold on.

## 4. Real time

The RT thread is the device callback (JACK process callback, the niruio
ALSA writer thread, or the null backend's thread). Its rules:

* no allocation, no lock, no I/O, no syscalls that can block;
* everything it uses is allocated by the control thread and handed over
  through lock-free single-producer single-consumer queues;
* the **RT no-alloc test** runs the engine through play, record, loop,
  locate, part changes, automation, MIDI input and program swaps under a
  counting global allocator and requires zero allocations and frees on the
  RT thread.

### Program and slots

The control thread compiles the project into a `Program`: an immutable,
fully allocated description of what to play (tracks in processing order,
their clips with notes and audio already in samples through the tempo map,
automation breakpoints in samples, sends, gains, the click). It hands the
RT thread a `Box<Program>` through a queue; the RT thread swaps it in at
the start of a block and returns the old one through the garbage queue,
where the control thread drops it.

Plugin instances (`Box<dyn Slot>`, an `Instance<P>` behind a trait) live
in a slot table owned by the RT side with fixed capacity. New slots are
created and activated on the control thread and sent over; removed slots
travel back for dropping. A Program refers to slots by index, so a
recompile (any edit) keeps every plugin's sound and state.

### One block

1. Take commands (transport, program, slots, parameter changes, MIDI from
   the UI's virtual keyboard) and MIDI input from the niruio reader.
2. Split the block at loop ends, part changes and punch points.
3. For each track in order (instrument and audio tracks, then busses in
   dependency order, master last): gather MIDI from clips and live input,
   run the instrument, read audio clips (with fades, clip gain and a
   crossfade head for Live jumps), or take the live input; run the FX
   slots with sample-accurate parameter automation (events every 32
   samples); apply phase, volume and pan with per-sample ramps; meter;
   feed sends (pre or post fader) and the output bus.
4. Master: FX, volume, a 1.5 ms look-ahead peak limiter (ceiling
   -1 dBFS by default, true peak measured), K-weighted loudness (momentary,
   short term; integrated in the control thread from 100 ms blocks) and
   4x true peak.
5. Click and count-in to the main or the cue outputs.
6. Recording taps push input (and in Live, every track and the master)
   into per-track rings; MIDI input is stamped with its sample position
   and pushed to the control thread.

Latency compensation: each track's FX latency is summed and shorter paths
are delayed to the longest (delay lines allocated with the program).
Recorded audio is moved earlier by the device profile's measured round
trip (or, unmeasured, by the latencies JACK reports).

The mix bus is 32-bit float. With a 1.5 ms limiter look-ahead and the
plugins' own headroom there is no audible gain from 64-bit summing, and
32-bit halves the memory traffic.

### Worker threads (1.3.0)

`engine::pool::Pool` holds N worker threads, made when a device opens
(never on the RT thread) with SCHED_FIFO when allowed; since 1.15 they
follow the audio thread's own priority at one under (section 33, "Worker
priority"). `Rt::run` splits each slice in two per track:
`process_track` (input, notes and live notes (`live`, `live_to`), generators,
instrument, clips or device input, trim, HEAT, FX, part morphing values,
delay compensation, fader and pan, meters; the result stays in the
track's `TrackRt` buffers, with a pre-fader copy when the track has
pre-fader sends) and `mix_track` (recording taps, sends and the output
into busses or the master, Live recording taps). Each `TrackRt` carries
its own note and event scratch, so tracks share nothing mutable while
processing. `process_track` is also the per-track timing point: its time
feeds the switch below and `Status::track_ns` (per track, all threads;
the CPU popover's heaviest tracks, `Status.heavy` over IPC, which also
carries `dsp_workers` and `tracks_load`, the single-thread estimate).

The RT thread walks the tracks in program order and mixes them; before
mixing track i it runs it itself if no worker claimed it yet, or waits
for it (running other ready tasks meanwhile). A bus is ready when every
earlier track that plays or sends into it is mixed (`PTrack::wait`), so it
reads exactly the input the single thread gives it. The sums into busses
and the master happen on one thread in the single-thread order: the output
is bit-identical with any number of workers
(`worker_threads_render_bit_identical`). Hand-off is atomics only (job
pointer, epoch, per-task claim); a worker spins 20 us after a job, then
parks; the RT thread unparks only parked workers. No locks, no allocation
(the no-alloc test runs with workers and counts their allocations).

The switch (`rt::ParSwitch`): the workers take part only while one thread
would need more than 65 % of the block for the tracks (`PAR_ON`), and stop
under 40 % (`PAR_OFF`), with a program of two or more tracks with
plugins. 1.16.1: at blocks up to 256 frames the limits are lower (`par_on`:
22 % at 64, 28 % at 128, 45 % at 256; `par_off` 0.6 of that), and one
single-thread slice over `PAR_PEAK` (60 %) holds them on for 10 s. Under
PipeWire a USB device's driver writes the graph's block when the graph
is done, with about one block plus a USB frame left in the hardware, so
at 128 frames the tracks have about 75 % of the block, not 100 %.
`NIRUDAW_DSP_PARALLEL=always|never` overrides the switch. The estimate is single-thread time, smoothed over about half a
second: measured directly while one thread works, and while the workers
work by a single-thread probe slice about once a second. The workers'
summed time runs long (contention, wake-ups, cold caches), which kept a
mid-size project on the workers in the 1.2.0 attempt; now it is only
trusted to say "low" (under `PAR_OFF` it switches off at once), and a
probe is not risked while it is over 85 % (`PROBE_SAFE`). If the RT
thread is real time but a worker did not get the real-time class, the
pool is not used. Offline export renders on one thread.

`dsp_threads` in settings.json (absent: automatic, one per physical
fast core of one cache group less one, at most 7, see below; 0: off) and `NIRUDAW_DSP_THREADS` (a number, `auto`, 0)
set the pool. A project under the threshold never wakes the workers, so
it costs what one thread costs.

### Processor and threads (1.5.2)

`engine::topo` reads the processor's layout once from sysfs, limited to
the CPUs the process may use (so `taskset` is honoured): each logical
CPU's physical core (`topology/thread_siblings_list`), its L3 group
(`cache/index3/shared_cpu_list`) and how fast it is. Intel hybrid parts
list their performance cores in `/sys/devices/cpu_core/cpus`; AMD and
others are ranked by `acpi_cppc/highest_perf`, else by
`cpufreq/cpuinfo_max_freq`. The fast cores are those within 15 % of the
fastest, and of them the L3 group with the most physical cores is used
(one CCX or CCD). The automatic worker count is one per physical core of
that group less one for the audio thread, at most 7: othala (6 cores, 12
threads) gets 5, an X240 (2 cores, 4 threads) 1, a Ryzen AI 9 HX 375 3
(its four Zen5 cores; the Zen5c cores rank lower), Arrow Lake 7 on the
P-cores. Asking for more takes the other fast cores first, never more
than the physical cores less one.

Only NIRUDAW's own threads are pinned, with `sched_setaffinity` on the
calling thread (never a system or PipeWire setting): the audio thread
keeps to the chosen group (applied once, at the first block of a live
device; the mask is made off the audio thread), a real-time worker to its
own physical core with its SMT sibling, a worker without the real-time
class to the group. From 1.16.2 the audio thread keeps to the group's
CPUs less the cores the workers are pinned to (the whole group only if
that leaves none): a worker runs one priority under the audio thread,
and on a shared core the audio thread waiting for that worker's track
kept it from running at all (NIRUDAW 1.16.1 hung at quit on a 6-core
i5 with 5 workers and the audio thread allowed on all 6). Every wait of
the audio thread on a worker is also bounded: after 1 ms of spinning it
naps 20 us between looks, which gives a held-up worker its core. A
worker whose CPU time barely moved meanwhile counts as a stall (logged;
a busy worker never does), and with a real-time audio thread the
workers then stay off for 10 s. At quit the
workers stop taking slices before the device closes
(`Status::workers_off`), and a watchdog ends an engine that cannot close
its device. `NIRUDAW_PIN=0` turns pinning off. Every thread that
renders (the audio thread, the workers, offline export through
`Rt::process`) runs with FTZ and DAZ set (`dsp::DenormalGuard`). The
engine logs the layout once per device, for example `cpu: 6 cores / 12
threads, 6 fast cores in one cache group, audio on cpus 0,6, 5
workers; 5 dsp workers, pinned; simd avx2`.

Vector code: the release builds the x86-64 baseline (SSE2), so it runs on
any 64-bit PC, and ships a second NIRUDAW built with `-C
target-cpu=x86-64-v3` (AVX2, FMA, BMI1/2: Haswell and later, every Zen)
as `nirudaw-v3` next to it (`xtask bundle`, a helper). `nirudaw` starts
it with `exec` when the processor has v3 (`niruaudio::simd`), passing
its version; a v3 build of another version goes back to the baseline.
`NIRUAUDIO_SIMD=sse2` keeps the baseline. Rust never contracts a
multiply and add into FMA on its own and does not reorder float sums,
so both builds give the same samples: `engine::simd_tests` (ignored,
run by hand) renders every plugin that loads on the audio thread's
terms and prints a hash of the samples and the time, and the hashes of
the two builds match for all of them (1.5.2: 22 plugins; NIRUSTRIP
differs run to run in either build). The v3 build was 2 to 8 % faster
per plugin on othala, NIRUMASTER 30 % and NIRUVERB 12 %. One binary for
everything was chosen over hand-written kernels per hot path because
the DSP is spread over 37 plugin crates: the wider build speeds all of
it at once with no second copy of any algorithm to keep in step.
AVX-512 (x86-64-v4) is not shipped: no fleet machine to measure it on
but niruxwork, and Zen5 already runs AVX2 at full width.

### Sleeping while stopped (1.3.0)

A plugin sleeps when it reports silence (input and output, two seconds)
and is skipped while nothing reaches it, checked every 24 blocks
(`SLEEP_CHECK`, so an editor edit is heard within about a quarter
second). Stopped, and with no parameter or text change since it fell
asleep (`Shared::generation`, `strings_gen`), it is checked only every
240 blocks (`SLEEP_DEEP`); an edit moves the generation and brings the
check back to 24 blocks, notes, events or input wake it at once. A whole
track chain is skipped (`rt::chain_sleeps`, `Status::chain_skips`) when
the transport is stopped, nothing reaches it (no notes, live notes,
armed or monitored input, morphing, a bus that hears silence), its chain
gave exact silence for at least `MAX_DELAY` frames (the delay line is
empty), HEAT rests and every plugin dozes (`Slot::doze`, which keeps
their check counters running). Never offline.

### Disk

Audio files are 32-bit float WAV (imports are converted once on import),
so the RT thread reads samples straight from a memory map. A prefetch
thread touches the pages of the next four seconds of every playing clip
ahead of the playhead (`madvise(WILLNEED)` and a read of one byte per
page), so the RT thread does not wait for the disk.

Recording streams through a lock-free ring (ten seconds) to a writer
thread that writes the WAV in chunks of about 40 ms and rewrites the
header sizes (with a `sync_data`) every three seconds, so a crash or power
cut loses at most three seconds (a sync every second for each of the 65
files of a 64-track Live recording cost a third of a core); on load a header that does
not match the file length is repaired.

## 5. Audio devices

`niruio::multi` (new) is a multi-channel duplex stream: a JACK client
with N inputs (`in_1` ... ) and four outputs (`main_l`, `main_r`, `cue_l`,
`cue_r`), through PipeWire's JACK or a real JACK server; when JACK is not
there, the stereo ALSA duplex `niruio::audio::Output`; and the null
backend (with an optional loopback for tests). JACK clients never start a
server.

* **Device profiles** (`~/.config/nirudaw/devices.json`), one per
  interface, keyed by the JACK client name of its physical ports or the
  ALSA PCM: sample rate (48 kHz default), buffer (256, or 1024 for
  Bluetooth), input and output channel names, the cue outputs and the
  measured round-trip latency. Remembered automatically when used.
* **First start** shows only the device chooser. The computer alone works
  (built-in audio, safe buffer of 512); a Bluetooth output shows a warning
  that recording will not line up and live playing lags.
* **Latency measurement** (Settings, one step in): a short click train on
  a chosen output, captured on a chosen input through a cable, cross
  correlated; the round trip goes into the profile.
* **Record offset (1.5.0)**: recorded audio moves earlier by the round
  trip plus `Program::mix_delay` (the slowest track's plugin latency, the
  master effects' latency and the limiter's look-ahead, `Host::mix_delay`
  after each sync), because the player hears the mix that late; MIDI by
  the output latency plus the same. A reamp track's recording moves by
  the round trip only (its DI leaves before the mix).
* **Loopback test (1.5.0)**: `crate::loopback` (signals, `align` by
  normalised cross-correlation within 50 ms, `boundary_residual`, the
  `Report`) and `control::loopback` (the driver). `nirudaw loopback-test`
  builds an `Engine` in its own process on a test project in
  `$XDG_RUNTIME_DIR` with a copy of devices.json (MIDI, clock, vault
  off), measures the round trip with `Measurer` N times, then records
  band-limited noise (100 Hz to 4 kHz, -20 dBFS) through the real record
  path three times: through the mix (`Cmd::Routes` with the mix to a cue
  channel for outputs above 2), as a reamp pass, and as an auto punch
  (smart placement off) into the first pass. Renders of each track alone
  (`host::render`) are compared with the source: lag, polarity, gain,
  comp boundaries, and the residual near the boundaries rendered with
  linear crossfades (identical signals must sum to themselves). The DAW's
  engine runs it as a child process (`ToEngine::Loopback`,
  `LoopbackCmd::Run`): it closes its device (as `open_audio` does),
  waits for the child (progress lines on its stdout), opens the device
  again and broadcasts `FromEngine::Loopback`. The null backend's
  `NIRUIO_NULL_LOOPBACK=DELAY[,GAIN_DB[,NOISE_DB]][,flip][,left]` is the
  software cable the tests use.
* **Reamp (1.5.0)**: `TrackX::reamp` (`Reamp { source, out }`). While a
  recording runs with an armed reamp track, `Engine::reamp_start` sends
  `Cmd::Routes`: `Rt::route_out` overwrites that device output with the
  DI track's clips (`read_clips`, before effects and fader; main L/R
  directly, other outputs through the cue pair, whose other channel is
  silenced); `reamp_end` clears it in `make_clips` and puts the cue pair
  back. Lock-free and allocation-free (scratch buffers made in `Rt::new`).
* **Cue output**: the click and count-in can go to the cue pair (an
  interface's headphone outputs) instead of the main outputs.

## 6. MIDI and controllers

niruio's sequencer input (all hardware inputs, hot-plug) feeds the RT
thread. Notes and controllers go to the **input track**: every armed
instrument track, else the selected instrument track. Messages from a
port that a controller map claims go to the control thread instead.

* **AKAI MPK mini 3**: keys and pads (channel 10, notes 36 to 51) play the
  input track; knobs CC 70 to 77 are the instrument's K1 to K8 (the kit's
  hardware knob standard with soft takeover); joystick bend and CC 1.
* **KORG nanoKONTROL2** (factory scene, or the NIRUNANOK2 virtual port on
  channel 16): faders 1 to 8 are the volumes of the first eight tracks,
  knobs their pans, S/M/R solo, mute and arm, the transport buttons play,
  stop, record, rewind, forward and loop; track < > selects tracks.
* **Behringer FCB1010** (stock firmware, Program Change on channel 1):
  PC 0 previous part, PC 1 next part, PC 2 play/stop, PC 3 hold on/off,
  PC 4 Live recording on/off, PC 5 click, PC 9 panic; expression CC 27
  master volume, CC 28 click volume.
* **MIDI learn**: in Settings > Controllers, choose an action (or a
  plugin parameter via "learn" on the mixer), move a control; stored in
  `~/.config/nirudaw/controllers.json`.
* **Always capture**: the engine keeps the last ten minutes of MIDI played
  into the input track even when nothing records. `Shift+R` makes a clip of
  the last phrase (everything since the last silence of four seconds) on
  the input track, at the place it was played when the transport ran, or
  at the play position.
* **MIDI clock in** (1.2.0): `Settings::clock_in` ("off", "follow") and
  `clock_in_port` (a substring; empty: every hardware input but Midi
  Through and NIRUDAW's own). The control thread sends `Cmd::Follow { on,
  ports, latency_ns }` (a bit per niruio port slot, the output latency).
  The RT thread routes F8/FA/FB/FC/F2 of followed ports to
  `niruio::clockin::ClockIn` and a least-squares `TickFit` (the last 96
  ticks, reset after a 200 ms gap) instead of the input track. Each block,
  `follow_clock` asks ClockIn for the beat at the block's output time:
  stopped, a running clock starts the transport there; playing, an error
  above 50 ms jumps, above 2 ms nudges the position by at most n/64
  frames. The clock stopping stops the transport. Live mode and the
  count-in are left alone. `Status::follow`/`follow_bpm` reach the UI as
  `Status::clock_in`; the control thread adopts the TickFit tempo with
  `Op::FollowTempo` (not undoable) once it has held within 0.1 BPM for
  300 ms. Tested with a virtual ALSA port sending a 98 BPM clock with
  1.5 ms jitter (worst 0.05 beats from the leader).
* **MIDI clock out** (to the AKAI MPC One) through niruio's clock out on a
  timeline the engine updates at every tempo change and locate.

## 7. Time and recording

* **Retro capture** (1.2.0): `rt::Retro` holds a preallocated ring per
  wanted input (audio tracks with monitoring on or armed; `retro_secs`
  seconds, capped at 1 GiB in all), page-touched on the control thread
  and swapped in with `Cmd::Retro` (the old one comes back as
  `Back::Retro`). The RT thread writes the inputs before each slice and a
  small mark ring (transport position at each discontinuity or play/stop
  change). `Alt+R` (`ToEngine::CaptureAudio`) swaps in fresh rings and,
  when the old ones come back, a worker thread finds the sound (over
  0.002 from the first to the last, 0.25 s before, 0.5 s after), places
  it from the marks less the round trip, writes `media/<TRACK>-RETRO-
  <stamp>.wav` and the control thread adds the clips (one undo step).
* **Part morphing** (1.2.0): `Project::scenes` (`PartScene { part,
  morph_bars, snap }`, serde default, `Op::SetPartScene`) and
  `ToEngine::PartSnap` (the control thread reads the faders and the
  automatable float parameters that are not `keep`). `compile_morph`
  makes `PMorph`: targets (fader, pan, sends per track, `Param(slot,
  param)`), a value per part and target (a part without a snapshot: the
  track's fader values, parameters left alone as NaN) and the glide per
  part in samples. The RT thread keeps `mcur`/`mfrom` (capacity
  `MAX_MORPH`, no allocation) and in `morph_step` starts a glide when the
  playing position enters a new part (stopped: at once); a program with
  the same target signature keeps the glide going. Fader, pan and sends
  read `mcur` in place of the static values (automation lanes still win);
  parameter values go out as events at the slice start, so the plugin's
  own smoothing makes the ramp continuous.

Bars, tempo and meter are primary: a tempo map (constant tempo segments
or linear ramps in beats) and a meter map (changes on bar lines).

* **Tempo edits keep audio in time** (1.5.0): every tempo or meter edit
  of the UI is `Op::Retime { time, step }` (retime.rs) rather than the
  plain `Op::SetTime`. It sets the map and moves each audio clip's start
  (and the points of audio tracks' automation lanes) to the beat that is
  at the same sample under the new map; anything that would move less
  than 1e-6 samples is left bit for bit, so audio before the first
  change and projects edited only in their meter render identically.
  MIDI, parts, songs, markers, loop/punch, lyrics and the automation of
  instrument tracks, buses and the master keep their beats. `step` (the
  wheel) gives the op the merge key `time:step`, so a run of wheel steps
  within 1.5 s is one undo step. `SetTime` stays for MIDI file import
  into an empty project and for old callers; `FollowTempo` (MIDI clock
  in) is unchanged.
* **Count-in** (1.5.0): without pre-roll, `rt::count_in_samples` counts
  `count_in` bars of the meter at the recording's start at the tempo
  there (`count_step`), and the click (`count_beat`) and the voice
  (`Block::count_to`, `count_back`) count backwards from the start,
  whatever tempo or meter comes before it. With pre-roll the song plays
  and the click follows the map as before.
* **Tempo row UI** (ui/tempo_lane.rs, ui/record_stack.rs): the add rows
  (`record_stack::add_items`, also in the ruler's menu) open
  `Rename::NewTempo(beat, ramp)` / `Rename::NewMeter(beat)` fields; the
  change is made only on Return (`tempo_lane::new_change`, `set_meter`).
  `tempo_wheel` steps a point, a line or a meter tag; Alt+click deletes.
  The transport's BPM label reads RAMP inside a ramp
  (`TempoMap::ramping_at`); the SONGS info shows a song's range including
  where ramps arrive (`songs_lane::song_range`). Click and count-in (0, 1 or 2
bars), punch in and out, loop with optional loop recording (a take per
pass). Audio records as 32-bit float WAV, one file per armed track per
recording, streamed and crash safe. Input monitoring per track: auto (on
while armed), on, off.

**Record modes (1.5.0, `src/recmode.rs`).** `Click::record_mode` (None in
older files: PUNCH RANGE when `Project::punch` is on, else FROM CURSOR, so
1.4 projects record as before and re-save byte-identical) picks where a
recording starts. `recmode::punch_span` gives the punch range of the mode:
none (cursor), the ruler range, or the span of the clips the window
selected (`ToEngine::ClipSelection`, kept by the engine so a controller's
REC works too). Every way of setting a range goes through
`recmode::set_range_op` (one undo step that also switches to PUNCH
RANGE); `clear_range_op` turns it off and leaves PUNCH RANGE.

FROM CURSOR records the count-in as hidden handles: `RecordX::handles`
makes the RT thread start the file at the count-in's start (`RecordSet::
start`) while the count-in itself runs up to the cue (`rt.cue`, `cued`;
`counting` and the click follow the cue, not the file start, and
`limit_len` splits a block at both). `Recording::cue` trims the clip (audio:
`src` grows by the handle; MIDI: notes more than a beat before the cue are
dropped) so the clip starts at the cursor and its left edge drags out.
From 1.5.1 a straight take without a cue starts at `Recording::start` as
well (the round trip and mix delay before it stay in the file as a
handle; before, the clip began that far before the cursor). The live
clip follows: `RecLive::clip_from` (the cue or the start) makes
`LiveTakes::span` skip the peaks before it. `ui/handles.rs` finds a plain
audio clip's handles (file frames before `src` and after its end, from
the overview's length; comps and loops have none, under 10 ms is none),
draws the notch in Record's `draw_clip` and gives the edge tooltips
(Record `handle_tip`, Edit `draw_audio` while a trim edge is hot).

REHEARSE (`TransportCmd::Rehearse`) is a recording with no writers and
`RecordX::rehearse`: the same pre-roll, `PunchMon` tape monitoring and
post-roll stop, `Status::recording` stays false and `rehearsing` is set;
`make_clips` does nothing. REHEARSE while a recording is `stopping`
sets `Engine::rehearse_next`, which `finish_records` honours right after
`make_clips` (a retake wins); while it still records it is refused with
a message. AUTO REVIEW (`Click::auto_review`): after a
punch that recorded, `finish_records` locates to the pre-roll, plays and
sets `review_stop` (the post-roll); `punch_tick` stops there, and any
transport command clears it. Controller actions `rec_mode`, `rehearse`,
`punch_in`, `punch_out`, `punch_clear` (keymap ids of the same names).

## 8. Views

Four views with the same frame everywhere:

```
+------------------------------------------------------------------+
| NIRUDAW  [F1 RECORD][F2 EDIT][F3 MIX][F4 LIVE]   transport  LCD  |  top bar
+------------------------------------------------------------------+
|                                                                  |
|                        the view                                  |
|                                                                  |
+------------------------------------------------------------------+
| hints and messages                        CPU 3%  XRUN 0  48k/256 |  status
+------------------------------------------------------------------+
```

The top bar always has the tabs on the left, the transport (play, stop,
record, loop, click) and the position LCD (bars.beats.ticks or m:ss.mmm,
tempo, meter) in the middle, and the device and project at the right.
F1 to F4 switch views everywhere.

* **Record (F1)**: track headers (name, arm, monitor, mute, solo, input,
  meter) at the left, the timeline at the right with the ruler, the parts
  lane (song parts as coloured bars) and the clips (notes in MIDI clips,
  waveforms in audio clips). The Edit panel opens in its bottom half.
* **Edit (F2)**: the piano roll of the selected MIDI clip with the lanes
  below (velocity, mod wheel, pitch bend, CC 70 to 77), or the audio clip
  editor (waveform, trim, fades, gain). In Record it is the bottom half;
  F2 makes it the whole window.
* **Mix (F3)**: one strip per track (input gain, FX slots, sends with pre
  and post, pan, fader, mute, solo, phase, meter), the busses, and the
  master with loudness (M, S, I), true peak, the limiter and Export.
* **Live (F4)**: the current part big, the next part, bar and beat, time,
  tempo, CPU and xruns, the part list; readable in stage light (large
  type, high contrast). Recording is off until the red button (or `R`)
  turns it on; then every track and the master record into `live/`.

Settings, project, export and device panels slide over the view inside
the window; nothing opens a popup while you work.

Motion (1.2.0), cheap by design: a panel slides in over 140 ms and, when
closed, out again from where it is (`Panels::leaving`: drawn, never hit;
the frame draws in full only while a slide runs). The zoom keys in Record
and Edit (`+`, `-`, `Z`, `Shift+Z`) glide the visible window to the new
one over 160 ms, ease out (`ui::glide::Glide`, the view asks for full
draws only while it runs; the mouse wheel still zooms at once). The meters
in Record and Mix fall like a needle, by time (about 40 dB a second, the
same at any frame rate), not by a factor per frame; the CONSOLE needles
keep their springs. Nothing animates when nothing moves.

- Bars and real time (1.5.1 clock, ui/clock.rs): plain functions over the
  TempoMap (`bbt`, `time`, `bars_len`, `length`, `pos_info`,
  `time_ticks`, `parse_goto`, `HINTS`). The TIME row is `TopRow::Time`
  under the ruler (`Stack::with_rows(.., form, time)`; `with_form` keeps
  the old rows), 14 px, drawn in the full draw only (the ruler stack is
  never drawn per frame). Its ticks come from seconds mapped through
  `secs_to_beat`, with the label step chosen for the fewest pixels per
  second across the view (16 samples of the tempo), so labels never come
  closer than 56 px even inside a ramp. UiState `time_row` and `follow`
  come from ui.json (`hide_time_row`, `no_follow`, both false by default)
  and change through `UiChange::TimeRow` / `Follow`. The counter draws the
  chosen unit with the seven-segment figures and the other in Mono under
  it; `TopHit::LcdAlt` (that line) swaps, `TopHit::Lcd` opens
  `TopField::GoTo`. Bars before bar 1 count back from 0 (`bbt`). The
  one-time hints live in ui.json `hints_seen`; one is shown per start.


### Keys (the same in every view where they apply)

| Key | Action | | Key | Action |
| --- | --- | --- | --- | --- |
| Space | play / stop | | F1..F4 | views |
| R | arm selected track (Live: recording) | | Shift+R | capture last MIDI phrase |
| Ctrl+R | record start / stop | | I | input monitoring |
| C / Shift+C | click / count-in | | L | loop on/off |
| E | edit the selected clip | | Escape | close panel, clear selection |
| N / Ctrl+T | new track | | Ctrl+B | new bus |
| S | split at the play position | | J | join |
| M / Alt+S | mute / solo | | Delete | delete |
| Ctrl+Z / Ctrl+Shift+Z | undo / redo | | Ctrl+D | duplicate |
| Ctrl+C / X / V | copy, cut, paste | | Ctrl+S | save |
| Home / End | to start / end | | , . | nudge play position |
| Q / Shift+Q | quantize / quantize settings | | H | humanize |
| Up / Down | transpose (Shift: octave) | | Left / Right | move by grid |
| Alt+Left/Right | shorten / lengthen | | G | legato |
| Ctrl+Escape | panic | | Ctrl+E | export |
| Right / PgDn (Live) | next part | | Left / PgUp (Live) | previous part |
| Enter (Live) | go | | H (Live) | hold on/off |

## 9. Windows and screens

All windows are drawn by NIRUDAW's own small X11 layer (x11rb, MIT-SHM)
with the kit's canvas, fonts (Nirufont), palette and theme. Any view can be
detached (`Ctrl+Shift+D`, or the tab's arrow) into its own top-level window
that NIRUWM tiles. The placement of detached views is remembered per screen
setup (the set of RandR outputs and their geometry); when a screen goes
away, its windows come back into the main window. HiDPI follows the NIRUX
scale (`Xft.dpi`, the kit's `auto_scale` and its settings).

Drawing: each window keeps its picture; a change to the project or the
view redraws it, and while playing only the playhead strip and the meters
are drawn again (about 30 frames a second). Idle, nothing is drawn.

## 10. Export

Offline render with fresh plugin instances from the project's states, on
a worker thread of the engine (the live sound keeps playing): the full
mix, a region (the loop or a part) or stems (each track and each bus,
rendered with its sends so reverb tails come along), with a tail until
the sound has been under -90 dBFS for a second (at most 30 s). WAV 24-bit
(TPDF dither) or 32-bit float, FLAC 24-bit (nirumasterlab-core's encoder),
optional loudness normalize (integrated LUFS target, true peak kept at
-1 dBTP). MP3 is left out: there is no pure-Rust MP3 encoder of good
enough quality, and the suite does not link C codecs.

**REAPER export (.RPP)**: tracks, folders for busses as sends, volume,
pan, mute, solo, items (audio items referencing the same media files, MIDI
items with their notes and controllers), tempo and meter, markers and
regions (the parts), and each slot as the same nirux-audio CLAP plugin
with its state, so the project opens in REAPER with the same plugins.

**Exports on worker threads (1.5.0)**: `export::render` gives the
offline `Rt` a `Pool` (`export_workers()`: `NIRUDAW_EXPORT_THREADS`, else
the DSP threads setting) with `always` set, so every slice runs the
tracks on the workers. The tracks are mixed into the busses and the
master in track order on the rendering thread whichever thread processed
them (the same rule as live), so the file is bit-identical to a
single-threaded render (`export_threads_render_bit_identical`, 1/3/7
workers and a stem). Plugins whose sound depends on when a thread of
their own gets done (samples, responses, amp models or loops loaded off
the audio thread) or on other instances (NIRUMIX Unmask) are listed in
`plugins::LOADS_IN_BACKGROUND`; every plugin crate that starts such a
thread must be on it. `export::workers_for` renders a project with any
of them on one thread (as 1.4.1 did) and `Report::one_thread` names the
plugin in the export message
(`a_plugin_that_loads_in_the_background_exports_on_one_thread`). A
wait-until-loaded hook for offline renders would let those use the
workers too.

## 11. Live and mirroring

Live plays the project's parts. A part with `hold` loops until a trigger
(pedal, pad, `Right`), then the change happens at the next bar line
(`change: bar`), at the part's end (`end`) or at once with a crossfade of
`fade_ms` (audio clips cross-fade between their old and new read heads;
instruments get note-offs and keep their tails).

**Mirroring** (Settings > Mirror, off by default): the main laptop
announces itself on the LAN or a direct cable (UDP multicast
239.255.73.78:47690, TTL 1, and broadcast on link-local networks). A
second NIRUDAW chooses it and follows over TCP: it receives the project
and missing media first, then every applied Op, transport and part change
with the leader's clock time, and plugin parameter changes (knobs, patches)
at 20 Hz. The clock offset comes from ping and pong (lowest round trip of
eight); the follower starts at the same instant and corrects drift above
10 ms by skipping or repeating a few samples. It shows a clear status:
FOLLOWING (offset, drift), LEADER LOST (it keeps playing), INDEPENDENT.
**Take over** makes the follower independent at once, without stopping.

## 12. Tests

* deterministic offline render (same project, same samples, any block
  size 32 to 2048, and the same as a stored hash for simple sources);
* plugins at varying block sizes (block-size independence where the
  plugin promises it; every plugin finite and bounded);
* tempo map conversions, meter changes, free time;
* automation (sample-accurate values, latch recording);
* recording through the null backend with a loopback: MIDI from a virtual
  ALSA sequencer port, audio through the loopback, latency compensation;
* bounce, region and stems (tails), loudness normalize, WAV and FLAC read
  back;
* RPP export parsed back;
* undo and redo of every Op kind; project round trip (save, load, equal);
* the RT no-alloc test;
* engine and UI: Xvfb screenshots at 1366x768, 1920x1080 and two screens,
  xdotool flows, and a crash test (kill the UI while playing, the output
  keeps changing, the UI comes back).

## 13. Instruments, presets and the hardware check (1.0.3)

* **Presets live in the engine.** The UI lists presets from the same
  registry as the plugins (`plugins::Entry::preset_items`, factory then the
  user's, cached for 5 s) and sends `ToEngine::Preset { slot, name }`. The
  engine flushes the plugin's own edits, builds the new state text off the
  audio thread (`Entry::preset_state`: a fresh `Shared`, load, apply the
  preset's values, its text slots and data words, mark the name) and
  applies `Op::SetPreset`, which is one undo step that never merges. The
  next `Host::sync` loads the state into the running plugin. No host edits
  are queued, so a preset change writes no automation under AutoWrite.
  The state's header carries `preset` and `modified`; the header chip reads
  them (`ui::presets::state_preset`). Favorites and recent lists are the
  plugins' own files (`niruaudio::browser::NameList`), so the plugin
  windows and NIRUDAW share them.
* **Plugin windows** stay in the engine process (`EditorHandle`), one per
  slot, toggled with `OpenEditor { toggle }`. The UI sends
  `UiWindow { xid, setup }`; windows are transient for the main window
  (kept above it) and open at the position stored per screen setup in
  `settings.json` (`editors`). The engine broadcasts `Editors { open }`.
* **FX panel**: the only panel that slides in from the left (300 px), so
  the track headers it belongs to stay in view. Reorder is `Op::MoveSlot`,
  bypass `Op::BypassSlot`.
* **Render and freeze**: `export::render_track` renders the track alone on
  a worker thread (fader, pan, sends, master FX and limiter neutral), then
  one `Op::Batch` adds the audio track (taking over volume, pan, sends,
  output and their lanes), mutes the source and, for freeze, bypasses its
  slots and stores `Track::frozen`. Bypassed slots are not compiled into
  the program, so frozen plugins cost nothing. Unfreeze is the inverse
  batch.
* **Looped MIDI clips**: `ClipData::Midi::looped` is the source length;
  `len` the whole clip. The program compiles the written-out notes
  (`Clip::played_midi`, built in the engine thread, never the audio
  thread). Split, a left trim and join write the repeats out first
  (`model::unloop`).
* **Step input and hearing notes**: the engine forwards note-ons as
  `NotesIn` only while a UI asked for `StepInput { on: true }`;
  `ToEngine::Note { key, vel, ms }` plays a short note on the selected
  track's instrument (the note-off is timed in housekeeping).
* **TEST page**: `ToEngine::Test { on }` makes the audio callback keep the
  input peaks (atomics, `fetch_max`, no locks or allocations) and count MIDI
  messages per port; the engine sends `Test` about 15 times a second. The
  tone (`TestTone`) is a sine written by the callback to one device output,
  reached through the cue routing as the latency measurement does.
* **First start**: with no `devices.json` the device chooser is modal and
  then offers the test. It never shows with `NIRUDAW_AUDIO` set (tests,
  scripts) unless `NIRUDAW_FIRST_START=1`.
* **Keys**: `W` joins `Home`; `F`, `Shift+F`, `Ctrl+Left/Right` are global
  (the Edit view keeps `F` for follow). F3 is the Mix view in Live too; the
  old `live_panic` key is ignored when found in an old `keys.toml`.

## 14. The desk, HEAT, the sample panel (1.1.0)

* **Parameter set**: `ToEngine::SetParam { slot, param, value, gesture }`
  (a plugin parameter by its id) and `StripParam { track, .. }` (the
  track's NIRUSTRIP, added with `Op::AddSlot` and synced at once on the
  first touch) go through the plugin's `Shared::edit` with the gesture
  (`Begin`, `Drag`, `End`, `Single`). That is the path a knob in the
  plugin's window takes, so the edit becomes `SetSlotState` after the
  usual stillness (one undo step per drag, merged per slot) and is written
  as automation under AutoWrite like any other knob. The macro knobs and
  the CONSOLE use it; no new RT command was needed.
* **Mix looks**: `MixMode` (DEFAULT, COMPACT, CONSOLE) is UI state saved
  per screen setup in the UI config (`mix_modes`). The CONSOLE reads its
  knob positions from the strip's state text (parsed once per state
  version) with local overrides while dragging. VU needles are damped
  springs (300 ms to 99 %, a little overshoot) driven by the track meters;
  the gain reduction needle reads `TrackMeter::gr`, which the engine fills
  from the first non-bypassed NIRUSTRIP's meter.
* **HEAT** (`Master::heat`: amount, tone, drift, noise, crosstalk; desk
  model `Master::desk`): `engine::heat::HeatStage` is NIRUSTRIP's colour
  stage alone (EQ, dynamics and gate off), one per non-bus track after the
  trim and before the FX (channel mode, drive 75 % of the amount, a unit
  number per track for its tolerance) and one on the master before the
  master FX (bus mode, drive 50 %, crosstalk). A stage sleeps after one
  second of silence and wakes at the first non-zero frame with a reset, so
  the output does not depend on block boundaries (tested at 480 and
  1000 frames, and in the engine at several block sizes). `HeatCompare`
  keeps the stages running but outputs the dry signal scaled to the wet
  RMS (slow follower), so A/B is at the same loudness. All allocated with
  the track; the RT no-alloc test runs with HEAT on.
* **Sample panel**: the UI lists folders (dirs first, `audiofile::EXTS`,
  hidden files skipped, at most 2000 entries). `ToEngine::Audition { path }`
  decodes and resamples on a worker thread (`niruaudio::preview::render`)
  and sends `Cmd::Preview(Box<Clip>)`; the RT thread mixes it into the
  master after the click (and the master meter), whether the song plays or
  not, and hands the box back through `Back::Preview` to be dropped off the
  RT thread. `ToEngine::SampleTrack { path, index }` makes one
  `Op::Batch`: the NIRUSAMPLE track and its state (the Init preset with
  `string.sample` set and the trigger Drum for sounds under two seconds).
* **Stress** (`tests/engine.rs`, `stress_many_tracks_recorded_live`,
  ignored by default): N tracks (a quarter of them instruments with notes,
  the rest audio clips through NIRUSTRIP), HEAT on, looping, Live recording
  every track and the master; prints DSP load, engine CPU and memory every
  30 s and checks every file's length. `NIRUDAW_DSP_THREADS=0` or `auto`
  compares one thread with the workers; the numbers are in
  docs/NIRUDAW.md ("Limits").

## 15. Setlist, show mode, good moments (1.2.0)

* **Setlist** (`setlist.rs`): `setlist.json` in the config folder, a list
  of project folders. While Live is on, the control thread keeps one
  `Loading` worker for the song after the current one: it reads the
  project (its autosave when newer), calls `Entry::instantiate` for every
  slot at the engine rate (plugins start their own threads and read their
  files there) and maps the audio media, giving a `Preloaded`. A change
  (`SetlistCmd::Next/Prev/Go`) sends `Cmd::OutGain { gain: 0, 30 ms }`;
  when `Status::out_silent` is set (or 300 ms passed) `switch_song` hands
  the ready set to `Host::stage` and calls `set_project`: `Host::sync`
  then takes the staged instances (same plugin and state text) instead of
  making them, so the swap costs the control thread only the program
  compile, and the RT thread only the usual `Cmd::Slot`/`Cmd::Program`
  pointer swaps (the old instances come back through `Back::Slot`). Then
  `Cmd::OutGain { 1, 10 ms }`. A preload is dropped when its song's files
  changed after it was read (`Preloaded::fresh`) or the device rate
  differs. The RT side is a per-frame gain ramp on the four device
  outputs (no allocation; in the alloc test).
* **Show mode** is an engine flag (`ToEngine::ShowMode`, `Status::show`):
  `show_blocks` refuses client messages (Ops for which `show_locked` is
  true, recursively through `Batch`; undo, redo, open, new, save as,
  import, render, template and sample tracks) and `undo()` refuses the
  controllers' undo. The UI also stops the same keys before the views see
  them (`show_locked_key`, on the default keys after remapping).
* **CPU warning**: `Status::cpu_peak` is the heaviest block's DSP load
  since the last status (`rt::Status::load_peak`, raised per block and
  taken by the status), shown from 70 %, red from 85 %, held 4 s.
* **Good moments**: `ToEngine::GoodMarker` (also `Action::GoodMarker`,
  and `Action::Marker` while Live is on) adds a `GOOD n` marker (palette
  MOSS) via `Op::SetMarkers`, and while a Live take runs appends
  `secs\tsecs\tGOOD n` to its `markers.txt` (frames written by the first
  writer / rate).
## 16. Creative tools (1.2.0)

- Clip effects (`clipfx.rs`): `ToEngine::ClipFx { clip, fx }`. Audio
  takes render on a `nirudaw-clipfx` worker (Progress messages, the
  usual worker pattern) into `media/<stem>-<tag>.wav`; the result is a
  new `AudioTake` set to play, `frames` set to the new length and the
  fades scaled, applied as one `Op::SetClip` (undo restores the take
  list and the length). Stretch is a Paulstretch-style STFT with random
  phases (Hann, window about 0.2 s, hop a quarter, seeded so a render is
  repeatable); transpose is a phase vocoder stretch then a windowed sinc
  resample; half speed is the resample alone. MIDI clips get the same
  effects on the notes at once.
- Generate (`generate.rs`): NIRUOMEN's own `niruomen::gen` stepping code
  as a library (no port), lanes MELODY/CHORDS/BASS/PEDAL from the
  strip's settings, time in beats from the song start so the phrase
  sits on the bars. The UI keeps the notes before the last suggestion so
  a new seed replaces it; all of it is one `Op::SetClip`.
- Preset variation (`variation.rs`): only continuous, automatable
  parameters whose key is not output, volume, tuning, seed, sync and the
  like; values at an Off end stay; dB parameters move up to 3 dB times
  the amount, the rest up to a quarter of their normalised range; ranges
  and steps come from `ParamInfo`. Applied through
  `Entry::with_values` and `Op::SetPreset`, so it is one undo step.
- Reference A/B: decoded and resampled on a `nirudaw-reference` worker,
  measured with `nirumasterlab_core::loudness::Meter`, handed to the RT
  thread as `Cmd::Reference(Box<RefClip>)` (the old one goes back via
  `Back`). The RT thread crossfades (20 ms) from the master to the
  reference after the master meters and the live-record tap and before
  the click, never when offline, so exports, renders and recordings only
  ever hold the mix. The gain follows `lufs_i` of the mix (else -14
  LUFS), smoothed, as `Cmd::RefGain`. `Status.reference` (serde default)
  feeds the REF button. The allocation test covers load, gain, swap and
  unload while playing.
## 17. Arrangement, comping, slow shapes (1.2.0)

* **Arrangement** (`arrange.rs`): `Op::InsertTime { at, len }`,
  `Op::DeleteTime { start, end }`, `Op::CopyTime { start, end, to }`, one
  Op each so one undo step, applied the same way on every copy (new ids
  from `Project::new_id`). Clips across an edge are cut with
  `ops::split_clip` (audio in frames through the tempo map, looped MIDI
  unlooped). Lanes: `lane_insert` adds (at, v) and (at+len, v) so the value
  holds across new time; `lane_delete` keeps the value at the start and
  goes on from the value at the end (two points on one beat make the
  step). Parts, loop and punch grow or shrink with `map_delete`; tempo and
  meter points move, the point at beat 0 never does; after a delete the
  tempo and meter in force at the end go on from the start; `tidy_time`
  drops repeats. `CopyTime` snapshots the range (clips cut to it, lane
  pieces with their edge values, markers, parts fully inside, tempo and
  meter changes inside), inserts the time, then pastes; after the copy the
  lane and tempo values that were at `to` go on. The UI's range is
  `arrange::range_at` (the loop on bar lines, or the bar at the playhead).
* **Comping** (`comp.rs`): `Clip::comp: Vec<(f64, usize)>` (offset, take),
  frames for audio and beats for MIDI, serde default and skipped when
  empty (old projects load, new ones without comps are unchanged). Edits
  are `Op::SetClip` with the new comp (`comp::swipe` normalises: first at
  0, no repeats, a one-take comp becomes `take`). Audio comps are expanded
  in `engine::program` into one `PClip` per section reaching half the
  crossfade (`XFADE_S` 10 ms) into each neighbour with linear fades that
  sum to one, so the audio thread reads them like any clip: no RT change,
  nothing allocated there. MIDI comps go through `Clip::played_midi`
  (`comp::comp_midi`, notes cut at the section end, controllers carried
  in). Left trims shift the comp (`comp::shift`), splits cut it
  (`comp::split` in `split_clip`). The Record view's comp lanes are a view
  state (`comp_open`, `Alt+T`); the row grows to 22 px per take (8 at
  most) without touching the track's saved height.
* **Slow shapes** (`ui/shapes.rs`): `points(shape, a, b, v0, v1, period,
  seed)` in normalised values; a sine gets 16 points per period, a drift
  eases (cosine) between seeded random levels once per period. The Record
  view snaps the span to whole bars, converts with `lane_value` and writes
  one `Op::SetLane` (`shapes::replace` drops the points under it).

Worker threads for tracks, built for 1.2.0 on the branch `w2-perf` but
not shipped then, came in 1.3.0 with a switch on the single-thread time
and the 1.2.0 features folded into the per-track step (section 4,
"Worker threads").

## 18. Groove: QUANTIZE AUDIO and TEMPO FROM PLAYING (1.5.0)

Both live in `src/groove.rs` (pure functions, tests in `src/groove/tests.rs`
and `src/engine/groove_tests.rs`) and in two PROCESS dialogs of
`ui/cliptools.rs` (`Tool::Quantize`, `Tool::Beats`). Nothing new in the
model or the protocol: APPLY sends one `Op::Batch`.

**Hits.** `groove::hits` finds attacks on a 1 ms peak envelope (a jump of
12 dB over the 20 ms before at SENSITIVITY 50 %, 6 dB at 100 %) plus the
spectral flux onsets of `audiotools::transients` that stand 6 dB over what
was before them (a note over a ringing one). Each is set on its first
sample at 30 % of the peak after it (`groove::attack`). The flux alone
misses attacks after silence (its window reaches about two frames ahead)
and puts the others about 12 ms early.

**Slices.** `groove::slices(frames, attacks, cuts, moves, xf)`: hit k is
cut at a zero crossing about 1 ms before its attack and moves by d[k]. The
join between k-1 and k sits at cut + min(d[k-1], d[k]): piece k-1 never
plays past its cut (so never into attack k) and piece k fills backwards
from the ring of hit k-1, never earlier than three crossfades (at least 5 ms) after attack k-1 (else a
short silence with fades). Each piece starts `xf` frames before its join
with a fade in, and the piece before fades out over the same frames, so
the crossfade is wholly before the attack. Moves that would put two joins
closer than two crossfades are made equal (the hits move together). The
part before the first hit stays; the last piece ends with the clip and
never reads past its end. A selection adds an unmoved stop at its end.

**Groups.** The dialog reads the clip and its exact group partners
(`groups::partner`) and sums them for the attacks. The ops are made for
the clip alone (RemoveClips + AddClip per piece, `ext.xfade = Some(0)` on
every piece after the first so AUTO CROSSFADES does not add a second fade);
`groups::expand` makes the same pieces on every partner with its own
files at the same frames (`follow` moves `src` by as much), so the mics
keep their delay to the sample (engine test: 37 samples before and after).
With group edit off (Ctrl+Alt+G) only the clip moves.

**Beats.** `groove::track_beats(feat, mono, prior)`: an onset envelope
(flux over its 200 ms mean, unit spread), a global period by weighted
autocorrelation (40-220 BPM around 120, or within 1.45x of TEMPO NEAR), a
local period from 4 s windows every 0.5 s (median of three, within 1.4x of
the global one), then Ellis' dynamic programming with the local period
(penalty 80 ln(tau/P)^2) and a backtrace from the best score in the last
period. Beats with no onset at either end are dropped; each beat is set on
its attack (`attack`, 15 ms back, 30 ms ahead).

**The map.** `groove::tempo_points(times, counts, q, downbeat, smooth,
tol)`: counts per bar and q quarter notes per count from the meter at the
clip; whole counts before the first beat (the downbeat on a bar line)
at the tempo closest to the first one if within 20 %, else at the first
tempo with `Map::shift` seconds added to everything (`keep_time_ops(p,
time, shift)`); then greedy segments,
each one tempo as long as every beat in it stays within `tol` (2 ms) of
where it was played. `keep_time_ops(project, time)` converts every clip
start, MIDI note start/end, CC point and comp offset, automation point,
marker and lyric through old map -> samples -> new map, then `SetTime`.
Parts, songs, loop and punch keep their beats. The ops are not group
ops, so `groups::expand` passes the batch through as it is.
**1.5.1: over the take only.** `groove::span::span_map` replaces the
whole-map APPLY: old points before the origin (an old bar line, never
before the last old tempo/meter point or song boundary before the take;
the lead-in tempo within 20 %, else up to x2) stay bit for bit; the take
gets greedy points; when anything (clip, marker, lyric, automation
point, part or song end, tempo/meter point) follows, the last beat leads
with whole counts into a new bar line `E` that sounds when old bar line
`E_old` did (the nearest one within 25 % of the last tempo), a point at
`E` restores the old tempo (and signature), and every old point from
`E_old` moves by exactly `delta = E - E_old`. `SpanMap::conv` maps an
old beat exactly before the origin and after `E_old` (bit-identical
positions) and by its seconds in between; `span_ops` adds SetParts,
SetSongs, SetLoop and SetPunch for edges after `E_old`. A take across a
song boundary is refused. QUANTIZE AUDIO's PREVIEW renders the planned
slices from the dialog's mono sum (`groove::render_slices`, linear
fades) into a temp WAV and plays it through `ToEngine::Audition`; the
dialog queues engine messages (`Dialog::take_sends`) and `Dialog::stop`
ends the audition and removes the files when it closes.

## 19. Media tools and the 1.4.2 leftovers (1.5.0)

* **DISK** (`mediatools::disk_report`, `ToEngine::Disk` ->
  `FromEngine::Disk`): `tree_size` of the folder; per track the bytes of
  the files of takes that play (`taketools::used_takes`) and of the others;
  every `media/**.wav` the project does not use goes through
  `taketools::classify`, so the panel and DELETE UNUSED TAKES agree on what
  keeps a file. Version counts come from `project::versions`. The engine
  broadcasts a fresh report after COLLECT and `DeleteMedia`. The panel is
  `PanelKind::Disk` (`Panels::draw_disk`, words in `ui/diskpanel.rs`).
* **DELETE UNUSED TAKES and versions**: `MediaReport` gained `saved` and
  `saved_files` (serde default). `classify` checks the `project-*` versions
  first: a file one of them names is in `saved` and in no choice.
  `forget_versions` only ever deletes `auto-*` files. The confirm menu
  (`ui/taketools::media_menu`) is also `MediaConfirm` for views without a
  clip menu (Mix, Live), opened when the engine's answer arrives while that
  view is drawn.
* **COLLECT** (`mediatools::collect`): plugin text slots
  (`string.KEY = "VALUE"` header lines of a state) whose value is an
  absolute or `~/` path to a file outside the folder are copied to
  `media/collected/` (one copy per file, an identical file of the same
  name is reused, another gets `name-2.ext`), and the line is rewritten
  with `niruaudio::preset`'s quoting to the copy's absolute path. A path to
  a file that is gone but has a same-named copy in `media/collected/` is
  pointed at it (the folder moved). The edits are one `Op::Batch` of
  `SetSlotState`; the engine sets `need_sync`, so `Host::sync` loads the
  new state into the running plugins (a same file at a new path sounds the
  same).
* **ARCHIVE** (`mediatools::archive`, a worker thread): `needed_files` (every
  media file `taketools::project_uses`), each read through `Media`; a file
  whose every sample is exactly int16 or int24 over 2^15 or 2^23 and comes
  back to the same float bits (`flac::int_grid`; -0.0, +1.0 and processed
  audio fail) is written with `flac.rs` and decoded again with claxon to
  compare; anything else is copied as it is. `project.json` is written with
  `project::save_plain` (no versions, no autosave), the list goes in
  `ARCHIVE.json`. The folder is made as `.NAME.part` and renamed when
  complete. `project::load` calls `mediatools::restore` when `ARCHIVE.json`
  is there: every FLAC is decoded to a 44-byte-header float WAV, checked
  against the frame count, then the FLAC files and the marker go; a missing
  or wrong FLAC fails the open and leaves the archive as it was. Renders of
  the restored project are bit-identical (samples are the same floats; the
  header may differ from a recording's).
* **FLAC encoder** (`flac.rs`): blocks of 4096, fixed predictors 0 to 4 with
  partitioned Rice (RICE2, partition order up to 8 chosen from summed
  residuals), constant and verbatim subframes, the cheapest of independent,
  left/side, side/right and mid/side, CRC-8/16, STREAMINFO with the MD5 of
  the samples. Tests: RFC MD5 vectors, a decode round trip of every block
  kind (24-bit stereo, silence, full-scale extremes, odd last block, 16-bit
  mono shorter than a block), UTF-8 frame numbers.
* **Edit's comp strip** (`ui/edit_comp.rs`): `COMP_H` 26 px at the bottom
  of the audio editor for a clip with a comp; sections from
  `comp::sections`, boxes drawn by `ui/xfbox.rs` (shared with Record's comp
  lanes); a drag is `AudioEdit::xf` (`XfDrag`) and ends in one `SetClip`
  through `comp::move_boundary`/`set_xf`, so `groups::expand` mirrors it.
* **Clip marks**: `recsafety::prev_mark`, `clip_marks`, `step_mark`; the
  clip menu's CLIP MARKS row (`ClipAct::Mark(MarkAct)`), `Alt+Shift+K`
  (`prev_clip_mark`). CLEAR empties every `TakeInfo::clips` (one SetClip).
* **Group tags**: COMPACT draws `w::group_tag` beside the BUS tag under the
  name, CONSOLE at the left of the scribble strip (the name shrinks).
## 20. Linked parts (1.5.0)

* **Model**: `Project.links: Vec<(part id, set)>` (serde default, left out
  when empty, so older files read and write as before). The set is the
  first part's id. `links::tidy` (run after part and time ops) drops
  entries of parts that are gone and sets of one part.
* **Ops**: `Op::LinkParts { from, starts }` (join `from`'s set; the parts'
  music is replaced by `from`'s where it differs; `from` 0 unlinks) and
  `Op::FillPart { start, end, remove, add, lanes }` (a part's clips wholly
  inside and automation points in `start..end` replaced, ids given). Both
  are plain ops the UI applies like the engine. `copy_time` links a copy
  of a linked part and gives it its set's automation points
  (`links::same_lanes`), so CHORUS 3 from Ctrl+D is linked at once; move
  keeps ids and therefore links.
* **The hook**: `Engine::apply` calls `link_hook` first whenever the
  project has links. It applies the op to a copy (`ops::apply` on Arc'd
  tracks is cheap), then `links::hook(pre, post, op, live)`:
  - ops that change parts, time or tracks: the sets are checked
    (`misfits`: length, tempo and meter shape, music, overlaps) and a
    `LinkParts { from: 0 }` for the misfits is added, with a message;
  - music ops (clips, lanes): each set's `Content` (clips wholly inside
    with id 0 and start from the part, pieces of clips across the edges,
    automation points in `start..end`) before and after. One part changed
    (or several the same way): a `FillPart` per other part, ids of
    untouched copies kept (paired by order, which is the same because the
    contents were equal). Parts changed in different ways, or a piece
    across an edge changed: refused. `live` (recording, captured phrases,
    retro capture, written automation via `apply_live`): the changed
    parts are unlinked, nothing is copied. A set that was not equal
    before the edit is not copied into either (its changed parts leave).
  - The op and its additions go out as one `Op::Batch` (one undo step;
    `merge_key` of such a batch is the edit's, so a lane drag still merges).
    A follower of a mirroring leader applies the leader's batch as it is
    (`link_skip`).
* **UI**: the part menu (`songform.rs` `link_items`/`link_menu`, through
  `StackAct::PartLinks`) and a chain badge with the set's size on PARTS and
  FORM tiles; the set's other parts are outlined while one is selected.
* **Part clipboard on disk**: `part_copy` writes `part-clipboard.json`
  (`ClipFile { dir, section }`, written to a temporary file and renamed)
  in the settings folder; the first paste offer of a session reads it.
  A copy read from disk pastes as a section (`ToEngine::PasteSection`) even
  into its own project. `missing_media` (UI) and `copy_section_media`
  (engine) refuse a section whose recordings are gone, naming the file.

## 21. KEEP DI and SOUNDCHECK (1.5.1)

- **KEEP DI** (`src/keepdi.rs`): a recording's input taps (`RecordSet::inputs`)
  always take the device input before the track's chain, so a normal take
  is the DI and nothing extra is written. Live recording (`live_record_start`)
  taps each track's output after the fader; for a track where
  `keepdi::keeps_di` holds (audio, an effect that is on and not in
  `LEAVES_THE_SOUND` = nirutuner/niruutil/niruref, `TrackX::no_di` false,
  not frozen) it also opens `NN-NAME-DI.wav` and pushes a tap on
  `RecordSet::inputs` of the Live set. `rt.rs mix_track` pushes the input
  of those taps in the same call that pushes the track's output, so both
  files get exactly the same blocks; a missing device channel is pushed
  as silence (`StreamTap::push_silence`) to keep the lengths equal.
  `TrackX::no_di` (serde default false, skipped) is `TrackField::KeepDi`
  inverted. SWAP AMP in the track menu opens `PanelKind::Presets` for
  `keepdi::amp_slot` (NIRUNAM first).
- **SOUNDCHECK** (`src/soundcheck.rs`, `ui/panels/soundcheck_page.rs`):
  `ToEngine::Soundcheck { tracks: Some(ids) }` checks those tracks plus the
  armed audio tracks (no input chosen is input 1, `keepdi::inputs`), None
  stops. The engine sends `Cmd::Soundcheck(Some(tap))`, a `TunerTap` (the
  header tuner's lock-free rings, one per input channel, at most 8 tracks);
  the RT thread pushes the device inputs into it at the top of each block,
  playing or not. `Check::tick` (housekeeping, 50 ms poll while it runs)
  feeds a `Meter` per track: sample peak, `engine::dsp::TruePeak`, RMS over
  100 ms windows above -50 dBFS (pauses do not pull the average down) and
  samples at full scale. `FromEngine::Soundcheck` goes out 5 times a second
  and when the time is up (`CHECK_SECS` 10, `NIRUDAW_SOUNDCHECK_SECS` for
  tests); the end also sets the status line. `advise` aims the true peak at
  -12 dBFS (good -15..-9), rounds the change to whole dB, says CLIPPED (at
  least -12 dB) on any sample at full scale, NO SIGNAL below -60 dBFS.
## 22. TUNING CHECK (1.5.1)

- `src/tuning.rs`. The pitch comes from NIRUTUNER's detector
  (`nirutuner::detect::Detector`, the header tuner's), about 50 readings a
  second. Each reading is the mean of a window that ends at it, so it
  lags by part of the window; `read` runs the detector forward and over
  the reversed take, and `check` puts an edge found by both passes
  halfway between them (the lag cancels; no window length is assumed).
  Where sound begins after silence only the forward pass's level reading
  is on time, where it ends only the backward one's, so those edges come
  from that pass alone.
- `check`: MIDI from Hz at A4, vibrato averaged over `smooth_ms` (only
  readings within 0.6 semitone of each other), a run is a stretch past
  the tolerance on one note and one side with dropouts of up to two
  readings bridged; its edges are where a lightly smoothed (50 ms) pitch
  crosses halfway between the stretch and the pitch around it on the
  same note. Measured on synthetic sung tones (6 partials, 5 Hz vibrato):
  a 35-cent stretch between in-tune parts within 1 ms, a flat note after
  silence within 10 ms, +-20 cent vibrato not flagged, 3 minutes read in
  1.3 to 1.5 s (two passes, a loaded othala) and checked in 1 ms.
- Chords: the detector reads one pitch; a chord reads unvoiced, so it is
  not checked (`Found::unchecked`, shown in the summary).
- Cache: `pitch_of` keeps the last 16 reads keyed by path, size, mtime and
  the frames read; the dialog's settings only re-run `check`.
- Model: `TakeInfo::tune: Vec<TuneMark{a, b, note, cents}>`, frames of the
  take's file like `TakeInfo::clips` (serde default and skipped when
  empty: older projects are byte-identical); `taketools::clip_info` gives
  clip frames, `tuning::timeline` beats.
- UI: `cliptools::Tool::Tuning` (PROCESS, PROCESS SELECTION), SOURCE sets
  TOLERANCE and MIN LENGTH (`Source::check`); APPLY is one `Op::SetClip`
  replacing the marks inside the range on the take that plays or every
  take. Record draws an amber strip and a tooltip (`RecordView::tune_tip`);
  the clip menu's CLIP MARKS row has the TUNING rows (`MarkAct::Tune*`).
- BEST TAKE: `taketools::suggest` subtracts `TUNE_POINTS` (1.5) per second
  marked inside a phrase, at most `TUNE_MAX` (4.5).
- Not grouped: tuning is per take (a DI and its amp mic would get the same
  marks, which says nothing new).
## 23. Align tools: VOCAL ALIGN, TIGHTEN DOUBLES, ALIGN PHASE (1.5.1)

`align.rs` holds the method, `ui/aligntools.rs` the dialogs inside the
PROCESS dialog of `ui/cliptools.rs`, and `ToEngine::AlignTakes` the
render (`control.rs`, `render_align`).

- Matching (VOCAL ALIGN, TIGHTEN DOUBLES): both sounds become 16 log
  band energies every 5 ms (`bands`), normalised per frame, plus their
  spectral flux. A dynamic time warp in a band of +-150 ms (`dtw`, a
  side step costs 0.15) gives the path, smoothed over +-4 frames.
  Anchors are the moving sound's attacks (`onsets`: `audiotools`
  transients refined by `groove::hits`) and its phrase ends; an attack
  that has an attack of the guide within 25 ms of where the path puts
  it takes that attack's place exactly (sure, green), else the path's
  place (warning colour). An anchor that disagrees with both neighbours by more
  than 40 ms is dropped.
- The warp (`warp_plan`): every attack is an island from 20 ms before
  to 50 ms after it (less when attacks are close) that moves by a whole
  number of samples and is copied verbatim. Between islands the sound
  is stretched, at most 0.5x to 2x; a move that would need more is made
  smaller, sweeping forward and back four times. The moves fade to
  nothing at the edges of the range, so PROCESS SELECTION changes only
  the range. `render_warp` copies constant-offset stretches sample for
  sample, runs the phase vocoder of STRETCH TO TEMPO
  (`clipfx::vocoder_map_win`, 2048 window, identity phase locking) only
  where the sound is stretched, and joins them with 2 ms crossfades.
  The vocoder's frame `j` reads the input from `map(j * win / 4) - win
  / 4`, so the map is offset by half a window to centre each output
  frame on its input.
- ALIGN PHASE (`find_lag`): a generalised cross correlation with a
  partial PHAT weight (magnitude^-0.75, robust for both broad and
  tonal sources) over up to 2^19 samples where the reference is
  loudest. The peak must stand 8 times out of the rest of the lag
  window, else the track is left alone. It is refined to a fraction of
  a sample by a golden section search on the band-limited correlation
  evaluated from the spectrum at fractional lags (exact, no parabola
  bias). The polarity is the sign of the peak. The move is
  `frac_delay`: a 128 tap Kaiser (beta 9) windowed sinc normalised to
  unity at DC; a whole sample move is an exact copy.
- Why a new take and no fractional clip offset: the clip already has a
  take per file with its own first frame, so a whole sample move is a
  take on the same file (lossless, no new audio), and a fractional one
  or a flip is rendered once at high quality. The real-time engine and
  the project format stay as they were, so old projects load and play
  bit for bit, and the moved sound is the same in every render, freeze
  and bounce. Each new take keeps a second of handle on both sides.
- Pitch alignment of harmonies is not part of VOCAL ALIGN (deferred).
## 24. Vocal tools (1.5.1)

TAME ESSES, TAME PLOSIVES, REMOVE CLICKS and CLEAN VOCAL are PROCESS
dialogs (`ui/cliptools.rs`, the `Tool::TameEss` ... `Tool::CleanVocal`
blocks marked `1.5.1 vocal`) over `src/vocal.rs`. The DSP is the plugins'
own, shared and not copied:

- `niruvoc::deess::DeEss` is the de-esser the chain always had, moved out
  of `Chain::process` into a struct (the detector `high` and `detect`,
  the shelf coefficients `shelf`, the shelf `tick`) with the same float
  operations in the same order. NIRUVOC's golden renders match.
- NIRUREPAIR's de-plosive is its STFT `Denoise` with the noise reduction
  off (`floor` 1.0), and its de-click is `Restorer`. Two hooks were added,
  both off in the plugin, so its sound and its real-time safety are
  unchanged: `Restorer::log` (None: no allocation) records each click
  redrawn, `Denoise::plosive_hold` holds the de-plosive gain of the next
  frames (a skipped pop runs with 1.0).

`vocal::run(chans, rate, &VocalFx)` is deterministic and returns the
audio and the hits (`Hit { kind, start, end, db, skip }`). The dialog runs
it on a worker thread (one run at a time; a change while one runs starts
the next when it is in) for its marks and for PLAY, and the engine runs
it again on the same frames for the take, so the marks the user saw are
the hits that are rendered. A skipped hit is named by its kind and first
frame (`VocalFx::skip`, a 2 ms slack for a step before it that moved
it a little).

**Esses.** The detector runs over the whole range first and gives a
reduction per sample; the plugin's 1 ms look-ahead becomes an exact
alignment (sample `m` gets the reduction found at `m + la`). A hit is a
run where the reduction is over 0.05 dB (runs closer than 10 ms join).
Outside the hits, and in a skipped one, the reduction is 0 and the
sample is copied, so the output is the input bit for bit there. LISTEN
plays `input - output`, the plugin's "heard" signal.

**Plosives.** The STFT runs over the range padded with zeros so every
frame is whole; a frame whose de-plosive gain is under 0.97 (a cut of
more than 0.26 dB) is part of a pop, and a pop's samples are the frames'
windows: the pop and most of the plugin's 60 ms release, about 250 ms.
Only those samples take the STFT's output, crossfaded in and out over
5 ms; the rest is copied. A vowel under about 320 Hz is lowered with the
pop there (the de-plosive's gain fades over the octave above 160 Hz), as
in the plugin. With a skipped pop a second pass
holds that pop's frames at no cut.

**Clicks.** One `Restorer` per channel, primed on an odd mirror of the
first 2048 samples (its running level settles there and the clip's
first sample is not taken for a click; a repair inside the mirror is
dropped). The logged runs of both channels merge into one hit when they
are within 1 ms. In dense hiss (an S) the plugin's detector also fires
on the hiss itself, so a run is only kept when its peak second
difference stands 6 times over the RMS of the 5 ms around it; the rest
get their input back and are not shown. A skipped click gets the input
samples back.

**CLEAN VOCAL** runs clicks, plosives, breaths, esses, then the level.
LOWER BREATHS and EVEN OUT VOCALS are `audiotools::breaths`/`dips` and
`audiotools::ride`, and their gain curves are rendered into the take
(not written to the clip's envelope as their own dialogs do), so the
whole clean-up is one take and one undo step; the clip's own envelope
stays on top.

**Engine.** `ToEngine::VocalFx { clip, f0, f1, fx }` renders on a worker
thread (`Controller::vocal_fx`, `render_vocal`, the WAV written by
`write_take`, shared with the clip effects) and `vocal_tick` applies it
through `range_fx_ops`: the whole clip is one `SetClip` with a new take,
a selection is cut into pieces and the middle one gets the take, one
`Op::Batch`, one undo step. It is applied with `apply`, not
`apply_grouped`: the tools work on the chosen clip only, since each mic
of an edit group has its own esses, pops and clicks. Comped and looped
clips are refused (as QUANTIZE AUDIO does). The dialog's PLAY writes the
view (at most 30 s) to a WAV in the temp folder and sends
`ToEngine::Audition`; the frame (`App::tool_sends`) takes the dialog's
sends while it is open and stops the audition when it closes.

**Cost.** On othala (Xeon W-1250, other builds running), three minutes
of stereo vocal: TAME ESSES 0.5 s, TAME PLOSIVES 2.3 s, REMOVE CLICKS
0.2 s, CLEAN VOCAL 5.0 s (`cargo test --release --lib vocal_time -- --ignored --nocapture`).

### DENOISE and REMOVE HUM (1.10.0)

`Tool::Denoise` and `Tool::Hum` are vocal-style dialogs (`is_vocal`):
`VocalFx` got `denoise` and `hum`, `vocal::run` runs them first (hum,
then noise, then the vocal steps) and `vocal::Done` carries their
reports. Both change the whole range, so `vocal::edge_fade` fades their
result in from the original over 10 ms at each edge (the first and last
samples are the original's: a selection's new take joins the clip without
a step). The engine path is the vocal tools' (`ToEngine::VocalFx`,
`render_vocal`, one undo step).

- `src/denoise.rs`: NIRUREPAIR's gain law (power subtraction, floored at
  AMOUNT) offline. Frame 4096 at up to 50 kHz, 8192 up to 100 kHz, hop a
  quarter, Hann in and out (sum 1.5: perfect reconstruction, zero delay,
  the signal padded by a frame on each side). Two channels share one
  complex FFT (left real, right imaginary; one real gain for bins k and
  n - k keeps them apart), so the gain is linked. The power is smoothed
  over 2 w + 1 bins and three frames, the gains over five frames (non
  causal, from a ring of eight frames, so memory does not grow with the
  clip). The over-subtraction grows with AMOUNT (`over`) so the noise's
  own peaks reach the floor. The noise is a `Profile` (power density per
  bin in dB, with its rate and frame, interpolated to another grid) from
  `quietest` (the quietest 0.5 s of 10 ms blocks, digital silence left
  out) or from `Project::noise`, set by `Op::SetNoise` from
  `RangeFx::LearnNoise` (`control::learn_noise`, at most 30 s).
- `src/dehum.rs`: no filter. Each harmonic is mixed down along a
  frequency track (`Phase`, f64), through two running means of one mains
  period (zeros at the other harmonics) and kept every half period
  (`Bands`). The fundamental: a grid search within 0.4 Hz on 4 s Hann
  windows, each harmonic and window counted as ln(1 + energy / floor),
  the floor the median of the energy 1 to 6 Hz either side (so a bass
  partial near the hum is not the floor). The track: the same search on
  each 4 s window every second (within 0.2 Hz), a median of three, then
  `refine` twice (how fast each strong harmonic's smoothed phasor still
  turns, weighed by level and number, averaged over 3 s). The amplitude
  of each harmonic: four centred running means (2 s for the first two
  harmonics, 1.5 s up to the eighth, 1 s above), weighed again twice
  against the median residual (Cauchy weights), so a note in the band
  counts little. The hum is synthesised along the track and AMOUNT of it
  subtracted. AUTO measures 50 and 60 and takes the clearer; without a
  clear hum (two harmonics 8 dB over their floor or one 15 dB) it leaves
  the audio as it is.
- Measured (`cargo test --release --lib denoise:: dehum:: vocal:: --
  --nocapture`): DENOISE takes white noise down by AMOUNT within 0.1 dB
  (6, 12, 20 and 30 dB), and at 12 dB lifts a plucked guitar's SNR from
  22 to 32 to 34 dB, correlation with the clean guitar 0.9997, at 44.1,
  48 and 96 kHz, mono and stereo; with no reduction the output is the
  input within 2e-6. REMOVE HUM on a hum drifting 49.9 to 50.1 Hz: 46 to
  57 dB down per harmonic alone, 27 to 51 dB under a guitar; under a bass
  playing 49 and 55 Hz (26 dB over the hum) the harmonics 2 to 8 come
  down 32 to 40 dB and the fundamental 17 dB, the bass notes change by
  -0.15 and -0.02 dB. BUZZ (30 harmonics): 29 to 65 dB.
- Cost (othala, test profile, other builds running): five minutes of mono,
  REMOVE HUM 6.3 s, DENOISE 3.0 s; a stereo clip's channels are dehummed
  on two threads.

## 25. LYRICS SYNC (1.5.2)

`lyricsync.rs`, `cliptools::Tool::Lyrics`, the lyrics lane and the comp
lanes.

- Speech recognition: only NIRUDICTATE's installed engine (whisper.cpp
  through whisper-rs, its own models in ~/.local/share/nirudictate,
  KB-Whisper for Swedish), started as `nirudictate transcribe FILE
  --model ID`; no model is vendored and nothing leaves the machine. When
  its daemon runs the model is already loaded. The program is found by
  `NIRUDAW_NIRUDICTATE` (a path, or `none`), PATH, then ~/.local/bin; the
  models by `nirudictate models list --json` (the biggest installed one
  per language).
- No word times: that CLI gives text only (its engine runs with
  timestamps off), so the times are NIRUDAW's own. The take is cut into
  phrases with `audiotools::strip` (30 dB under the loudest, 350 ms gaps,
  at least 200 ms), each phrase is written as 16 kHz mono 16-bit WAV with
  250 ms of silence around it to a temp folder (removed afterwards) and
  heard on its own. A line therefore starts where its phrase starts.
- Words inside a phrase: syllable nuclei are level peaks (15 ms smoothed
  RMS, at least 3 dB over the dip before, 70 ms apart, within 20 dB of the
  phrase's loudest), the start of each is the rise before it. Each word
  is placed on the nucleus of its first syllable, the syllables counted
  as vowel groups (Swedish and English vowels), at least 40 ms apart.
- Alignment of the lane's own text: Needleman-Wunsch over normalised
  words (lower case, letters and digits), substitution cost 1.2 x (1 -
  normalised Levenshtein), gap 0.7; a pair counts as a match at likeness
  0.5 or more; a number the recognizer wrote in digits (0 to 20) also
  matches its English and Swedish words, and punctuation inside a token
  splits it ("5.8.7.8"). A line whose first word matched nothing starts
  at the free phrase start nearest to where the words around it put it.
  Other unmatched words are spread by syllables between the matched
  words around them; missed words at the end of a line stay inside the
  phrase of the word before. Texts stay as typed. English counts a silent
  final e as no syllable ("one", not "little"); Swedish sings them.
- Model: `LyricItem::words: Vec<f64>`, each word's start in beats from
  the line (serde default and skipped when empty: older projects load and
  save byte-identically). Moving a line moves its words; an edit keeps
  them when the word count stays (`lyrics_lane::words_after_edit`).
- APPLY: one `Op::SetLyrics` (`lyricsync::lane_after`) replacing the
  lines it worked with, keeping their ids.
- Comp per line: `lyricsync::line_spans` gives each lyric line's span on
  an audio clip in comp units (frames), from 80 ms before it
  (`LINE_PRE_S`) to 80 ms before the next line; `comp_line` is
  `comp::swipe` over it (crossfades as any swipe), sent as one
  `Op::SetClip`. Menus: `ClipAct::LyricLine{number, a, b, take}`, the
  clip menu's LYRIC LINES submenu and a right-click on a comp lane
  (`clipmenu::line_take_rows`, titled `line_label`).
- Lane: synced lines draw each word at its time when all fit before the
  next item, else the line as one text; later words are their own hit
  boxes (`lyrics_lane::Hit::Word`, `Drag::LyricWord`, kept between its
  neighbours).
- Tests: alignment against a hand-written fixture of heard words and
  times (`tests/fixtures/lyrics-heard.json`, Swedish, with a wrong, a
  missing and an extra word), phrases and syllable starts in a synthetic
  sung take, the WAV format, the model list, the lane after a sync and
  its undo, line 3 from take 1 and its undo. One ignored test runs the
  real engine on NIRUDAW's own formant voice (no recording of anyone).

## 26. DRUMS TO MIDI (1.5.2)

- `src/drumsmidi.rs` (pure, tested) and `ui/cliptools/drums.rs` (the
  dialog: `cliptools::Tool::Drums`, PROCESS and PROCESS SELECTION).
- Hits: 1 ms peak envelopes of the whole sound and of the sound above
  1.2 kHz (two 2-pole highpasses); a hit where either rises 3 dB (at 50 %
  SENSITIVITY; 6 dB at 0, 0 dB at 100) over the loudest of the 20 ms
  before, louder than the noise floor (10th percentile plus 10 dB) and
  the 90th percentile of the rough hits minus 24 + 30 * SENSITIVITY dB.
  The high band finds a stroke on a ringing tom that meets the tail out
  of phase. MIN GAP merges hits (the retrigger hold).
- Onset: the first sample of the window (5 ms before the rough hit to
  10 ms after) above three times the peak of the 20 ms before it (or 1 %
  of the hit's peak); over a loud tail the same in the high band; else
  half way from the tail to the peak. `OFFSET_MS` is 0: NIRUDRUMS starts
  a sample at its note and reports its 25 ms look-ahead, which the
  engine's latency compensation lines up. Measured on synthetic kits
  (kick, snare with ghost notes, a tom fill ringing into itself, with
  bleed): 21 of 21 snare hits, 14 of 14 kicks, 8 of 8 toms, no false
  hits, timing mean 0.003 ms, max 0.021 ms (one sample).
- Bleed (`find`): for each other close mic's hit 5 ms before to 2 ms
  after, each level against its own mic's loud hits (90th percentile of
  the peaks); held back when the other is louder by more than 14 - 12 *
  BLEED dB, unless a band's measured leak (`Mic::leak`, the 25th
  percentile of this mic's level less the other's over the other's loud
  hits, a band only when the median is within 4 dB of it) is exceeded by
  6 + margin / 2 dB. Levels are rises (peak after less peak of the 10 ms
  before), so a mic's own tail is not counted.
- Velocity: `1 + 126 * clamp((dB - top + DYNAMICS) / DYNAMICS)`, top the
  95th percentile of the kept hits' peaks.
- Apply: one `Op::Batch`. NEW TRACK: `AddTrack` (nirudrums, after the
  source) and `SetSlotState` with Humanize 0 (only when the slot id is
  unique), found on a cloned project like import MIDI. A MIDI clip
  covering the range (`TempoMap::sample_to_beat` of the clip start plus
  the range), notes on channel 10, 1/16 beat long or up to the next hit;
  on the drum track a clip with the same start and length is merged
  (that key's notes replaced). REPLACE: `SplitClips` at the range's ends
  and `SetClip` mute on the part.
- Reading: this clip's file and every other close mic's file at the same
  moment (frame offsets may start before a file: silence there); only
  the main mic's bands are kept (about 100 MB for 3 minutes); nothing is
  cached between dialogs.
- Nothing is saved in the model: older projects load and render as
  before.

Groups and linked parts (integration): `groups::expand` leaves a batch
alone when it adds or rewrites a MIDI clip on a track outside the
groups and adds no clip to a grouped track, so REPLACE's split and mute
stay on the converted mic. `links::hook` treats a batch whose only form
edits are `AddTrack` (always empty) as a music edit, so NEW TRACK's
notes are mirrored into the linked parts instead of unlinking them.
Synced lyric lines (`LyricItem.words` not empty) move with the audio in
`retime` and keep their words' seconds in `groove::keep_time_with`.

## 27. CLEAN TOMS (1.5.2)

Merge note: numbered 23 in the toms branch; renumber if another 1.5.2
section lands first.

- What: the bleed between a close mic's own hits turned down with the
  clip's gain envelope (`AudioExt::env`), every hit's tail kept. It is
  non-destructive (no take, no render), so the result stays editable in
  F2 and Record.
- `cleanmic::levels`: 1 ms frames of the SOURCE band's peak (RBJ high
  pass and low pass from `niruaudio::dsp::Biquad`: TOM 55 to 450 Hz, KICK
  30 to 160, SNARE 150 to 6000, OTHER 40 to 12000) and the full-band mean
  square; the same band peaks for each reference (the edit group's other
  mics, `groups::partner`, read in the dialog's worker thread). 3 minutes
  with one reference: about 140 ms on othala.
- `cleanmic::find`: a candidate is a band peak 10 dB above a peak hold
  that falls 0.3 dB per ms (a tone's own wobble is never a rise), 25 ms
  dead time; its attack is the first sample at a quarter of the peak that
  follows. Hit or bleed: a 1-D 2-means split of the candidates' peaks
  (threshold midway when the groups are at least 6 dB apart),
  SENSITIVITY moving it up to 10 dB either way; with references, a
  candidate whose lead over the loudest reference is more than 9 dB below
  the hits' median lead is bleed. A click sets `Cand::forced` (kept by
  attack, within 5 ms, while the settings change).
- Floor: the median 10 ms power outside the open hits' first 150 ms.
- Tail: a least-squares line on the 10 ms power in dB (an exponential
  decay) from 5 ms after the tail's top while it is more than 6 dB above
  the floor; the envelope closes where the line reaches the floor, at
  least 30 ms after the attack and never past the next hit. No clean
  decay: the first point where the level stays within 1 dB of the floor
  for 20 ms.
- `cleanmic::envelope`: per hit (floor, open - 1 ms), (0 dB, attack -
  LOOKAHEAD), (0 dB, close), (floor, close + FADE); a hit that opens
  before the last one's fade ends extends it. Linear in dB between
  points, which is an exponential fade in gain.
- Op: `Op::SetGainEnv { clip, env }`, its own op and not `SetClip`,
  because `groups::expand` copies a changed envelope to the group's
  partners (right for LOWER BREATHS on doubled vocals, wrong here: every
  mic needs its own hits). It is not in `groups::allowed`, so it is never
  mirrored; `links::edits_music` lists it so linked parts follow. One
  undo step. A selection merges with `merge_env` (an empty envelope
  counts as 0 dB outside the range).
- Measured (synthetic 48 kHz tom, 95 to 115 Hz falling, tau 250 ms, three
  hits, a snare every 0.5 s bleeding at about -26 dB plus a noise wash,
  the snare mic as reference): every tail kept within 0.02 dB down to
  where it meets the bleed, bleed between hits -40 dB (FLOOR -40), no
  sample step larger than the input's own. A gate at -24 dBFS with 50 ms
  hold and release on the same mic loses 15.4 dB of the last third of
  the audible tail (closed 369 ms before the tail meets the bleed).
- UI: `cliptools::Tool::Toms` in PROCESS and PROCESS SELECTION,
  `Preview::Toms(env, Found)`, `Hit::Mark(i)`; the band levels are cached
  per SOURCE (`Dialog::toms`), so the other settings only re-run `find`
  and `envelope`.

## 28. Anticipative processing (design for 1.6, not built)

1.15 measured it again with `nirudaw rtbench` and still did not build it
(section 33, "Anticipative processing").

1.5.2 measured anticipative processing and did not ship it. The probe
`engine::ahead_tests::ahead_probe` (`#[ignore]`, run by hand) plays a
project block by block and splits each block's DSP time into what could be
rendered ahead and what must stay on the audio thread. The numbers are in
the 1.5.2 perf report. This section is the plan for 1.6.

**Why it was not built in 1.5.2.** The requirement is output that is the
same bit for bit with it on and off. Steady playback can meet that. The
events that end a track's run ahead cannot, with the plugins as they are:

- A seek, a loop jump and a part jump keep every plugin's state (`Rt::jump`
  only flushes notes, so tails ring on across the jump). A worker that has
  rendered `d` frames ahead has fed its plugins audio the normal path never
  feeds them. When the jump comes, the worker's state is `d` frames past
  the jump point and there is no way back. The first block after the jump
  is then not the normal path's.
- A track that becomes live (armed, monitored, touched) at block `T` must
  continue from its plugin state at `T`. The worker holds the state at
  `T + d`.
- `Slot` (and `niruaudio::plugin::Plugin`) has no real-time-safe state
  snapshot. `save` is a JSON string of the parameters, not the DSP state
  (delay lines, envelopes, filter memories, voices).

Deferring the switch by the ring depth would keep the output exact in
itself. But an arm would then act `d` frames later than with it off, so
the result is not the normal path either.

**What 1.6 needs, in order.**

1. *Checkpointable DSP.* `Plugin::checkpoint(&self, &mut Arena)` and
   `restore(&mut self, &Arena)` copy the DSP state into preallocated
   memory, with no allocation. The memory is sized at `instantiate` by
   `Plugin::checkpoint_size()`. A plugin without it (third party, or the
   `LOADS_IN_BACKGROUND` plugins, whose state also depends on their loader
   thread) keeps its track live always. The engine's own per-track state
   joins it: `TrackRt` gain ramps `gl`/`gr`, the PDC delay line, HEAT
   channel, `held` notes, `quiet`, `chase`. A proptest proves restore,
   then a render, equals an uninterrupted render, bit for bit, for every
   built-in plugin.
2. *Live set.* `program.rs` computes `PTrack::live` at `sync`: armed,
   monitoring (`Monitor::On`, or `Auto` with arm), the input track when
   instruments are not armed, any slot with a held parameter (`touched`),
   tape punch monitoring, and every track that hears a live track. That
   last case is the closure over sends and outputs to busses, and over
   track inputs (`route_out`, resampling). Busses and the master always
   run on the audio thread. Clock follow (`follow_clock`), nudge, Live
   mode and the heat compare mode make every track live: their timing
   cannot be known ahead.
3. *Block plan.* The worker renders the same slices the audio thread will
   have. Those slices are the device block cut by `BLOCK` and
   `limit_len`: the loop end, parts, the record start and the cue. The
   plan is a pure function of (pos, device block, Program, transport
   state) and is computed on both sides from the same code. The audio
   thread checks at every slice that its (pos, len, pass) is the head of
   the ring. Any mismatch counts as a miss: live fallback from the
   checkpoint (5).
4. *Rings.* Per track, preallocated at `sync`: post-fader `l`/`r`,
   pre-fader `pl`/`pr` when it has pre sends, peaks, `track_ns`, and the
   (pos, len, pass) of each slice. `mix_track` reads the ring instead of
   `trt.l`/`trt.r`. Sends and the mix stay on the audio thread in track
   order, so the sums are the same. Depth is 4096 frames by default
   (about 85 ms at 48 kHz). The worker stops at the depth or at the next
   known discontinuity (loop end), whichever comes first.
5. *Checkpoints and switching.* The worker writes a checkpoint at every
   ring slice the audio thread may switch at. To keep the copy cost
   bounded it writes one every `K` slices and keeps the inputs of the
   slices between. To switch at `T` (a jump, a track becoming live, a
   parameter change, an edit through `sync`), the audio thread restores
   the newest checkpoint at or before `T` and replays up to `K` slices.
   The inputs are known: clips, automation and notes. Then it runs the
   track live. The replay is the one cost spike, so `K` is chosen against
   the measured per-track cost (`K = 1` for heavy tracks, a copy each
   slice). Re-entry into ahead mode is free: the worker takes the state at
   a slice boundary and starts at depth 0.
6. *Ownership.* A track's slots belong to the worker or to the audio
   thread, never both. The handover is an atomic state word per track
   (`Ahead`, `Handing`, `Live`), flipped only at slice boundaries.
   `Pool` (`engine/pool.rs`) is not used for ahead work. A separate
   low-priority worker set renders ahead, so a late ahead worker never
   delays the audio thread, which only reads rings.
7. *Counters and setting.* `Status::ahead_depth` (the shallowest ring,
   frames) and `Status::ahead_miss`, shown in the CPU popover. Settings,
   PERFORMANCE: ANTICIPATIVE, off until the gates below pass.

**Gates before it may be on by default.** For each case, the master and
every track are rendered with it on and off and compared sample for
sample:

- NIRUX TEST (copy) without the `LOADS_IN_BACKGROUND` plugins;
- synthetic projects: automation ramps, tempo ramps, a loop, sends, pre
  sends, busses into busses, frozen tracks;
- arm, monitor and touch toggled mid-play at random slices;
- a seek storm (a jump every 1 to 20 blocks);
- block sizes 32, 64, 128, 480 and 1024;
- `the_audio_thread_never_allocates` with it on;
- zero xruns in 10 minutes on the simulated X240 at 64 frames.
## 29. A responsive UI on weak machines, the waveform cache and the machine profile (1.5.2)

The goal: NIRUDAW feels as quick as REAPER on any NIRUX machine, down to
the owner's ThinkPad X240 (Haswell, 2 cores and 4 threads, AVX2, 1366x768
or 1080p). Everything here is in the UI process and its files; the
engine's sound is not touched (the DSP side is the 1.5.2 SIMD work).

**Measuring.** `NIRUDAW_PROF=1` prints every 5 s: renders, full draws,
the wall time of drawing and flushing, and now the thread's CPU time of
whole renders and of the overlay's groups (`thread_cpu`, so a busy
machine does not make drawing look slower than it is), the time awake
outside drawing and the frame rate. `nirudaw --bench` (`ui::bench`)
draws Record, Edit, Mix and Live offscreen at 1920x1080 and 1366x768, 31
frames each while the playhead moves, and reports the 50th and 95th
percentile and the worst of a whole frame (what scrolling, zooming or an
edit costs) and of the playing overlay; plus the processor, a DSP load
per kind of track (four tracks of a kind rendered offline, 8 s at 48 kHz
in 256-frame blocks, the best of three, less an empty project), the
offscreen start and the project load. `--json` prints the same.

**Why Live cost more in 1.5.1.** The overlay draws two groups that move
on their own: the views' moving parts and the frame's (the LCD and the
status corner). The frame group changed with every frame while playing
(the counter's ticks), so the whole status corner (a 760 px gradient and
every chip, which 1.5.1 grew with LOOP and PUNCH lengths and the clip
readouts) and the LCD's second line (the other unit, new in 1.5.1) were
drawn 30 times a second, and every seven-segment digit was 7 separate
path fills. Now the status corner is its own group (`status_chips` and
`chips_look`: drawn again only when a chip's text, colour or light
changes), and `seg::text` gathers the segments per colour into three
paths (`Canvas::polygons`). The frame group's CPU while playing fell from
about 12 ms a second to about 5.

**Filling.** tiny-skia rasterises every fill as an anti-aliased path,
which costs about 4 ns a pixel and over 100 us for a single 1 px line 900
px tall (Record's beat lines: about 9 ms of an 18 ms frame). `Canvas`
(niruaudio) now fills rectangles as spans: on whole pixels as they are,
with fractional edges at their exact coverage (the path rasteriser's was
quantised; within a few levels); rounded rectangles as three bands of
spans and four corner paths; vertical gradients one colour per row
written straight into the pixmap (they are opaque), the corners as
gradient paths. Alpha spans are blended two channels at a time with an
exact /255 (`span_fill`). `rect_tests` holds the new fills to the old
paths: the same pixels on whole pixels (within one level of rounding),
the corners and gradients within 2 and 3 levels. The costs
(`cargo test --release --lib prim_bench -- --ignored --nocapture` in
niruaudio): a 1 px line 900 px tall 116 us to 6, a 110x800 gradient 500
us to 37, a 110x800 alpha rectangle 320 us to 200.

**The waveform cache.** `engine::media::Peaks` has a mipmap: above the
finest level (a min and max every 256 frames) every level is 16 times
coarser, down to a few dozen points, and `Peaks::range` reads a span
from the coarsest levels that fit whole (the same values as reading
every point, `peak_levels_read_the_same_as_every_point`), so a song
zoomed out to a window reads a few points per pixel instead of hundreds.
It is cached in `.peaks/NAME.npk` beside the media file (`NPKC`, version
2, the source's size and modification time in nanoseconds, channels,
step, then each level), checked against the file when loaded and built
on the UI's peaks thread when it does not match (`for_file`). 1.5.1's
`NAME.peaks` beside the file is removed when the new cache is written;
deleting media removes both; DISK AND MEDIA counts both. A cache is
stamped with the file as it was when it was read (a file replaced while
its overview was built never gets that picture).

**The peaks thread (1.7.0).** `ui/peaks.rs` `PeakCache` is the frame's
(Record and Edit share it; an `EditView` made without one, in tests and
the bench, makes its own): nothing is ever read on the UI thread. A
request carries a generation and a stop flag and says who waits for it
(`SHARED` or `EDIT`); `get` while it is on its way only adds who waits,
so a file is built once. `invalidate` and `clear` stop what is on its
way and `collect` drops any answer whose generation is not the one
waited for (the file changed meanwhile). When the audio editor shows
another clip (or none), `cancel_for(file, EDIT)` stops a request only
Edit waited for: the worker skips it, or `Peaks::compute_until` stops
within 1024 points and nothing is cached. Edit draws the clip's centre
line and "Loading the waveform" until `collect` brings it in. Tests:
`ui/peaks_tests.rs`; `peak_probe` (ignored, `NIRUDAW_PEAK_PROBE=1`)
times opening a 10 minute stereo take.

**The machine profile.** `machine.rs`: `cpu()` (the model; physical
cores from sysfs topology over the CPUs this process may use, so a
`taskset` is honoured; threads; AVX2, FMA and AVX-512 from
`is_x86_feature_detected!`), `dsp_ns` (a stereo strip-like kernel, two
biquads, a soft clipper and a smoother, nanoseconds per sample on one
core, the best of three), `ui::bench::reference_frame_ms` (a busy Record
like frame at 1920x1080, the median of five) and `on_battery`
(`/sys/class/power_supply`: a discharging battery and no mains online).
`choose`: LIGHT for two cores or two threads, a kernel over 16 ns or a
frame over 60 ms; FULL for six cores with AVX2, under 12 ns and 40 ms;
STANDARD between (othala: about 7 ns and 28 ms, FULL). `tuning` gives the
suggestions. The UI measures 3 s after its first start (on a thread,
`Pace::measured`), stores the result in settings.json (`"machine"`,
`VERSION` 1; `Settings::save` keeps it when an older copy saves) and
shows `machine::line` in Settings > Device with RE-MEASURE. Applied: the
UI's frame rate, and a LIGHT machine starts a new device profile at a
512 buffer (`suggested_buffer`); a buffer the user chose, `dsp_threads`
and `NIRUDAW_FPS` are never changed. The worker suggestion is reported
only (the engine's thread count is the DSP work's).

**Adaptive frame rate.** `Pace`: the profile's rate (30, LIGHT 24), 20 on
battery (checked every 30 s), and while playing the drawing CPU per
frame smoothed: over half the frame time steps the rate down by a fifth,
under a fifth steps it back up by 2, at most once a second, never below
`machine::MIN_FPS` (20, what the meters and clip lamps need).
`NIRUDAW_FPS` fixes it. The engine's status arrives about 30 times a
second and every message used to draw the moving parts; now a render
that would only redraw them waits until the frame is due (`last_frame`,
and the poll's timeout wakes exactly then), while a full draw or input
(for 150 ms after it) draws at once.

**The local perf check.** `tools/perfcheck.sh [BIN] [--update]` runs
`nirudaw --bench --json` and compares it with this host's baseline,
`tools/perf-baseline-HOST.json` (written on the first run or with
`--update`): every view's p95 (whole frame and playing), each track's
DSP load, the start and the open may grow to 1.5 times the baseline
(`PERF_TOLERANCE`) plus a small slack (0.5 ms, 0.5 %, 40 ms) before it
fails. It belongs in the local gates on othala only, never in CI (shared
runners are too noisy to compare times); run it on an idle machine (it
prints the load).


## 30. ASSIST (1.6.0) architecture

ASSIST is the optional AI module for usage help, mixing and mastering.
It is off by default. While it is off, or on MANUAL, no network code runs,
no agent program is started and the UI is unchanged.

**Layout.**
- `crates/niruai` (shared, std only, also used by NIRUMIX): `json` (reader
  and writer), `http` (the API providers: Anthropic, OpenAI, Google,
  DeepSeek, Mistral, openai-compatible; curl with its config on standard
  input, so keys never reach argv; a 0600 body file), `models` (the model
  list), `exchange` (the provider-neutral request and answer, the `Client`
  trait, `SCHEMA_VERSION`), `mock` (scripted answers) and `net` (the one
  counter every network call goes through). NIRUMIX's ASK AI moved onto
  it unchanged: its own `ai.toml`, prompt and advice parsing stay in
  `plugins/nirumix/src/ai.rs`.
- `crates/nirudaw/src/assist/`: `mod.rs` (levels, settings, the privacy
  gate `outgoing`, `client_for`, `send`), `tools.rs` (the tool list and
  the proposal schema), `recipes.rs` (prompt files), `mcp.rs` (`nirudaw
  mcp`). Shipped data in `crates/nirudaw/assist/`: `models.default.toml`
  and `recipes/*.recipe`.

**Settings.** settings.json `assist` = `{enabled, level, allow, monthly_cap}`,
left out of the file while it is the default, so settings written by 1.6.0
for users who never turn ASSIST on are byte-identical with 1.5.x. Levels:
MANUAL (nothing), STEP (single tasks, one card at a time), FULL (a whole
mix setup proposed as a set of cards).

**Model list.** `$NIRUDAW_CONFIG/assist/models.toml`; the shipped list is
used until the user saves one. Entries: name, provider, model id, key file,
base URL, capabilities (text, audio in, image in, tools, context) and an
optional price per million tokens, plus a default per task (`help`, `mix`,
`master`). Model ids are data only; no code names a model. AGENT CLI
entries (`provider = "agent-cli"`, `program = "claude" | "opencode" |
"codex" | PATH`) run a coding agent the user is already logged in to;
they are offered only when the program is found, and NIRUDAW never reads
their credential files. With no API key and an agent installed, the agent
is suggested first (`ModelList::suggest`). The UI states plainly that an
agent entry uses the user's own subscription.

**Data flow.** A recipe (or a chat question) becomes an `Exchange`: task,
system text, messages, the tools on offer, a budget and the schema
version. `assist::send` refuses unless ASSIST is on and not MANUAL, checks
the model's capabilities against `Exchange::needs`, then hands it to the
entry's adapter (`client_for`). The adapter translates to its wire format
and back to a `Reply` (text, tool calls, usage, cost). Tool calls are
answered by `tools.rs` and the answers go back as `Role::Tool` messages.

**Privacy gate.** Every byte of project data that leaves the machine is
made by `assist::outgoing(scopes, project, caps) -> Outgoing {text,
bytes, preview_text, est_cost}`. Numbers always (levels, pans, sends,
plugin slugs, measurements); names, plugin settings and lyrics only when
the user allowed them (`allow`) or approved a recipe's scope for that
request. Audio excerpts are never in the text: they are a separate
attachment the user approves on each request, for audio-capable models
only. The preview shows the size, what is in it and the cost estimate
before SEND; the monthly cap stops a request that would pass it.

**Proposals and AI versions.** A model never edits the project. It calls
`propose_ops` with a `Proposal {schema_version, reason, ops}`; unknown
ops, unknown fields and other schema versions fail to parse, and
`Proposal::validate` rejects missing tracks or slots, values out of range,
instruments where an effect belongs and sends to non-busses. Only the
allow-listed ops map to real `Op`s (`ProposedOp::plan`; plugin parameters
go through the engine's plugin state). Applied cards land in their own
project version named "AI mix N" (the user's version is never touched),
as one undo step per card, and the result is measured again so the card
shows the change (for example masking 6 dB to 2 dB).

**Recipes.** Files with a small header (name, scope, task, output: answer,
advice or actions, variables) and the prompt after a `---` line. Built-in
ones ship in the binary; `$NIRUDAW_CONFIG/assist/recipes/` and
`PROJECT/assist/recipes/` add to them and win by file name.

**MCP.** `nirudaw mcp` serves the same tools over JSON-RPC on standard
input and output, on top of the `nirudaw ctl` socket, so an agent program
started by ASSIST (or by the user) can read and measure the project and
propose ops. Proposals from MCP become action cards like any other.

**Tests.** The mock provider and recorded fixtures stand in for every
API; `niruai::net::calls` proves that off and MANUAL never call out; the
proposal parser is fuzzed.

**Ownership in 1.6.0 (parallel forks).**
- assist-core: niruai adapters behind `Client` (HTTP with messages, tools
  and tool calls per provider; AGENT CLI for `claude -p`,
  `opencode run -m provider/model`, `codex exec`, each with `nirudaw mcp`
  attached), fetching a provider's model list and `opencode models`,
  "test this model", the cost cap and monthly ledger, the "what will be
  sent" preview data.
- assist-tools: the tool implementations (read_project through
  `outgoing`, measure, plugin params, render preview, compare versions),
  `nirudaw mcp` tools/call on the ctl socket, AI versions with apply,
  undo and re-measure, the rest of the built-in recipes, the style
  profile, mastering through NIRUMASTERLAB targets.
- assist-ui: the ASSIST panel (levels, chat, recipes, action cards with
  A/B), the model list in Settings (shown only when ASSIST is on), the
  preview before SEND, the manual chapter.

### 30.1 core: providers, agent programs, fetch, test, cost cap

**HTTP adapters** (`niruai::chat`). `exchange_request(cfg, ex)` writes an
`Exchange` in one of three wire families, and `parse_reply(api, status,
body)` reads the answer back as a `Reply` (text, tool calls with ids and
JSON arguments, usage):
- Anthropic messages: `system` on its own, tool calls as `tool_use`
  blocks, the results of one turn merged into one user message of
  `tool_result` blocks.
- OpenAI chat completions, also used by DeepSeek, Mistral and
  openai-compatible servers: a system message, `tool_calls` with the
  arguments as JSON text, `role: tool` results. OpenAI itself takes
  `max_completion_tokens`, the others `max_tokens`. A key is optional
  for openai-compatible.
- Google generateContent: `systemInstruction`, `functionCall` and
  `functionResponse` parts. Google has no call ids, so a result names
  the function of the call it answers. Schemas lose `$schema`,
  `additionalProperties` and `$ref`.

The output limit is the smaller of the entry's `max_tokens` and the
exchange's budget. HTTP 401 and 403 give `ErrorKind::Key`, a refusal
gives `Refused`, and other errors keep the provider's own message, cut
short and with no key in it.

`ApiClient` sends through `http::send` (curl, key on standard input).
Tests give it a transport that replays recorded answers. It prices each
answer from the entry's `price_in` and `price_out`, and it refuses before
sending when the estimate passes the exchange's own `max_cost`.
NIRUMIX's `build_request`, `extract_text` and `send` are unchanged.

**Agent programs** (`niruai::agent`). `invocation(setup, prompt, dir)`
builds the run, and the prompt never goes in argv:
- Claude Code:
  `claude -p --output-format stream-json --verbose --no-session-persistence --tools "" --mcp-config DIR/mcp.json --strict-mcp-config --allowedTools mcp__nirudaw [--model ID]`,
  with the prompt on standard input. There are no built-in tools and no
  other MCP servers, and only the nirudaw tools are allowed. No flag
  skips the permission checks.
- OpenCode:
  `opencode run --format json [-m provider/model] --dir DIR -f DIR/prompt.md -- "Follow the instructions in the attached file prompt.md exactly."`,
  with `OPENCODE_CONFIG=DIR/opencode.json`. That file holds the nirudaw
  MCP server and denies edit, bash and webfetch.
- Codex:
  `codex exec --json --skip-git-repo-check --sandbox read-only -C DIR -c mcp_servers.nirudaw.command=... -c mcp_servers.nirudaw.args=[...] [-m ID] -`,
  with the prompt on standard input. This is built from Codex's
  documented flags and events and has not been run live, because Codex
  is not installed.
- Any other program gets the prompt on standard input, and its standard
  output is the answer.

`render_prompt` turns the system text and the conversation into one
text, since agents take text and get their tools through MCP.

Each run happens in its own directory, `RunDir`: mode 0700 under
`$XDG_RUNTIME_DIR`, with its config files at mode 0600, removed
afterwards. `run_program` has a time limit (`AGENT_TIMEOUT`, 300 s) and a
cancel flag (`AgentClient::cancel_flag`). It kills only the child it
started. Pipes are read on their own threads, so a grandchild that keeps
a pipe open cannot hold a request up.

The output parsers:
- `parse_claude_stream`: `assistant` events give text and tool calls,
  `result` gives the answer and usage, and `is_error` becomes an error.
- `parse_opencode_events`: `text` and `tool` parts, and the
  `step_finish` token counts. It is checked against a recorded run.
- `parse_codex_events`: `item.completed` with `agent_message` or
  `mcp_tool_call`, and `turn.completed` usage.

Tool names come back plain: `mcp__nirudaw__X` and `nirudaw_X` both give
`X`. An agent's answer has no cost, because the user's subscription pays.

The adapters start programs and nothing else. No source line names an
agent's own files, and a test enforces that.

**Clients** (`niruai::connect`). `client(entry, base, mcp)` returns:
- for API models, an `ApiClient`. The key is read from its 0600 file at
  this point and kept only in the client.
- for agents, an `AgentClient`. The `mcp` command is this nirudaw binary
  with `mcp`.
- the mock.

NIRUDAW's `assist::client_for` is that call with `mcp_command()`.

**Fetch models.** `connect::fetch_models(entry, base)` asks the provider
for its list:
- Anthropic: `/v1/models`.
- OpenAI, DeepSeek, Mistral and openai-compatible: `/models`.
- Google: `/models`, keeping only models that support generateContent.
- OpenCode: runs `opencode models`.

It drops models that are not chat models, such as embeddings, speech and
images. The new entries copy the template entry's provider, key file,
address and capabilities, but never its price or context size.
OpenCode entries are named "OpenCode provider/model" and pass that id
with `-m`.

`fetch::merge` adds only models the list does not have yet, matched by
provider, model id and address, or by name. Existing entries, and so
every user edit, stay as they are.

The GET uses `http::get`, with the key on standard input as for POST.
Claude Code and Codex have no list, so their model id is typed in.

**Test this model** (`niruai::probe`). One fixed request with a 300-token
budget. API models are offered a tool, `ready`, and asked to call it.
Agents are asked to call the nirudaw MCP tool `read_project` once, where
an error answer still counts as a call, and then to say READY. The report
gives OK or failed, the time in ms, whether tool calls work, the start of
the answer, tokens and cost. `assist::test_model` needs ASSIST turned on,
at any level, because it is the user's own action. A paid model is held
to the cap like any request.

**Cost cap** (`niruai::ledger`). The ledger is
`$NIRUDAW_CONFIG/assist/spend.tsv`, mode 0600, with one line per paid
request: `YYYY-MM<TAB>cost<TAB>model<TAB>task`, months in UTC.

`assist::send` and `test_model` run `Ledger::check(monthly_cap,
estimate, month)` before the adapter is made, so a refused request never
reads its key. Two things refuse:
- an estimate, meaning the outgoing bytes / 4 as input plus the whole
  output budget, that would take the month past the cap;
- any request once the cap is reached.

After the answer, its cost is recorded. Agent programs and the mock are
not paid per request and are never counted (`assist::is_paid`). Without
a cap there is no limit; the UI asks before each paid request.

**CLI.** `nirudaw assist models | test NAME | fetch NAME | spend` gives
the model list from a terminal: which entries can be used now, a test,
a fetch and this month's spend. Each command that can reach a model
needs `assist.enabled`. Keys are never printed.

**Live tests on othala (1.6.0).**
- `nirudaw assist test "Claude Code Haiku"` (claude-haiku-5-5): OK in
  3.8 s, with the MCP tool call made.
- `nirudaw assist test "OpenCode opencode/deepseek-v4.1-flash-free"`: OK
  in 6.4 s, with the MCP tool call made.
- The API providers are tested only against recorded answers, since no
  keys exist.

### 30.2 tools (assist-tools)

**Where.** `assist/run.rs` answers the six tools for a `Ctx {project,
dir, scopes}`; `assist/measure.rs` measures; `assist/cards.rs` holds the
action cards and the AI versions; `assist/style.rs` the style profile;
`assist/wire.rs` the socket messages; `control/assist_engine.rs` the
engine's side. The engine keeps `Engine::assist: Option<Box<AssistState>>`,
None until the first `ToEngine::Assist`: with ASSIST off nothing is
allocated, no thread starts and every command is refused (settings.json
is read at each command, so the panel's switch counts at once).

**Socket.** `ToEngine::Assist {cmd}` with `AssistCmd::{Tool {call, name,
args, source, model}, Cards, Apply {card}, ApplyAll, Dismiss {card},
UserMix}`; answers `FromEngine::Assist {ev}` with `AssistEvent::{Result
{call, ok, json}, Cards {list, ai_mix, user_mix}}`. Tool answers go to the
caller only; cards go to every client, so a card an agent program proposed
shows in the panel. The UI keeps them in `EngineState::assist`
(`wire::Inbox`, `result(call)` takes an answer).

**The tools.**
- `read_project`: the privacy gate's text (`assist::outgoing`) plus the
  song's end, the mastering target names and the style profile (numbers).
- `measure {tracks, from_beat, to_beat, target}`: the mix and up to 16
  stems rendered offline (`export::render_range`, nothing written) over at
  most 240 s, analysed with NIRUMASTERLAB's `analysis::analyze`: LUFS,
  true peak, crest, LRA, correlation, low side, sibilance and eight bands
  (sub 20-60, bass 60-150, low mid 150-400, mid 400-1k, upper mid 1-2.5k,
  presence 2.5-6k, brilliance 6-12k, air 12-20k Hz, power sums of the
  third octaves). Masking between two stems: in the bands within 18 dB of
  each track's loudest, 12 dB minus their level difference (0 to 12; 12 is
  equally loud there); pairs of 3 dB and more, worst first, busses left
  out. `target` (a streaming platform from `deliver::STREAMING`, CD,
  Vinyl) adds NIRUMASTERLAB's level checks and what the platform does to
  the master.
- `get_plugin_params {slot}`: the automatable parameters (key, name,
  range, default, unit, choices); the values only with the plugin settings
  scope.
- `propose_ops`: parsed and validated (`Proposal::parse`, `validate`); an
  invalid one comes back as an error the model can read and correct, a
  valid one becomes a pending card (its id). From an agent program
  (`source = "mcp"`) on FULL it is applied at once.
- `render_preview {proposal, from_beat, to_beat}`: the card rendered before
  and after over at most 30 s, the after level matched to the before (the
  gain is in the answer), written to `PROJECT/assist/preview-N-before.wav`
  and `-after.wav` for the panel's A/B; the model gets the numbers.
- `compare_versions {a, b}`: "current", "AI mix N" or a version file;
  both mixes measured, and the change.

Rendering tools run on a thread named `nirudaw-assist` and answer when
done; the others answer at once.

**Proposals.** `add_plugin` takes `params {key: value}` (plain values,
checked against the plugin's ranges) on top of the plugin's defaults.
`cards::resolve` turns a proposal into real ops on a scratch copy, in
order: a plugin parameter is a `SetSlotState` made from the slot's state
as it is after the ops before (`Entry::with_values`), so several changes
to one plugin add up, and every op is applied to the copy, so what the
real apply gets has been applied once already.

**AI versions.** The first APPLY keeps the user's mix as a version (the
newest version file when it is the same) and picks the next free N. Every
applied card is one undo step (`Op::Batch`), and the project after it is
written as `versions/ai-mix-N-STAMP.json`, listed as "AI mix N"
(`VersionInfo::label`), kept like a save and never thinned out. Undo, or
`AssistCmd::UserMix` (restores the kept version, itself an undo step),
gives the user's mix back exactly. After APPLY the before and after
projects are measured on a thread (the mix and the tracks the card
touches) and the card gets `before`, `after` and `change`
(`measure::diff`: loudness, peak, crest, LRA, correlation, bands, the
masking of the pairs measured). Cards of another project are dropped;
pending cards that no longer validate become stale.

**Second opinion.** `run::second_opinion(settings, entry, card)` sends the
card's reason, ops and before/after numbers (no names) to another model
entry through `assist::send`, so it is refused while ASSIST is off.

**The loop.** `run::drive(client, exchange, tool, max_turns)` sends, answers
the model's tool calls with `tool`, sends again until the model answers
without tool calls; it returns the reply and every call made.

**Recipes.** Built in: mix check, vocal placement, low end, gain staging,
harshness, mono and width, prepare for mastering, master for a target,
dark ambient mix, compare to a reference, explain a plugin, how do I,
session cleanup, and full mix setup (FULL: one proposal per concern, in
order).

**Style profile.** `style::rebuild()` measures the newest mix export
(`PROJECT/export/*.wav|flac`, not region or stem exports) of every project
in `~/Music/NIRUDAW` and keeps the mean loudness and its spread, true peak,
crest, LRA, correlation, low side and the eight-band balance relative to
the mid band in `$NIRUDAW_CONFIG/assist/style.json`. read_project sends it
as numbers (no names, no paths).

**nirudaw mcp.** `tools/call` sends `AssistCmd::Tool` (source "mcp") to the
running engine and waits for its answer (at most 600 s). With no engine,
the read-only tools (read_project, measure, get_plugin_params,
compare_versions) answer from `--project DIR` or `NIRUDAW_PROJECT`;
`--model NAME` names the cards. Every call is refused while ASSIST is off
or on MANUAL.

**Tests.** `assist::tools_tests`: bands, masking, a measured project with a
master check, targets, scopes in read_project and plugin params, parameter
resolution adding up, add_plugin with settings, cards going stale, AI
version names, listing and thinning, propose, preview and compare, the
style profile, the second opinion through the mock and refused while off,
`drive`, and 10,000 random proposals (random ops, ids, edge values, wrong
types, unknown ops and fields, other schema versions, mangled text) that
never panic and never plan a value out of range, a send to a non-bus, an
instrument where an effect belongs or a routing cycle. `tests/assist.rs`
(engine process, null audio): a FULL mix from a scripted model through the
engine's tools lands in AI mix 1 with three measured cards and three undos
give the user's mix back byte for byte; STEP cards wait, are turned down
or applied, USER MIX restores; ASSIST off refuses every tool, starts no
thread and writes no settings; `nirudaw mcp` over standard input and
output against the engine and from a folder. `NIRUDAW_ASSIST_E2E_PROJECT`
runs the FULL mix on a copy of a real project (ignored test).

Audio excerpts: `assist::excerpt::render` renders the mix over the loop
(or the song from its start), at most 15 s, in memory with
`export::render_range`, as a 16-bit stereo WAV at 22.05 kHz. It is
attached with `Exchange::with_audio` only after the user approves it for
that one request; `needs()` then asks for `audio_in`, so a model without
it is refused before any adapter is made. OpenAI-family adapters send
`input_audio` parts, Google `inline_data`; Anthropic and agent programs refuse.

### 30.3 ui: the ASSIST panel and Settings > ASSIST

`ui/assist_ui.rs` holds the state and logic (tested without a window,
`ui/assist_ui_tests.rs`); `ui/panels/assist_page.rs` draws it. `Panels`
owns one `AssistUi`; the app calls `load` at start, which reads only
settings.json's `assist`. The model list, the recipes and the spend
ledger are read when ASSIST is turned on or the panel opens, never while
it is off.

- **Off is invisible.** Off, the only change in the window is Settings'
  sixth tab, ASSIST, with OFF/ON. `busy()` is false, so the frame loop
  never wakes for ASSIST; `Ctrl+Alt+A` opens Settings at that tab. Every
  view draws pixel for pixel as 1.5.2 (checked with screenshots).
- **The panel** (`PanelKind::Assist`, the wide panel width): the level
  and the model that answers, then ASK, RECIPES and CARDS. Opening it on
  STEP or FULL asks the engine for its cards (`AssistCmd::Cards`).
- **Preview first.** `prepare` builds the `Exchange` (the base system
  text, then the manual excerpt for help, the project from
  `assist::outgoing`, the recipe's filled prompt; the tool specs for
  advice and actions) and shows it; nothing is sent there. `exact_text`
  is what the preview shows (attachments as a line with their size) and
  `Exchange::outgoing_bytes` its size. WITH AUDIO EXCERPT
  (`toggle_audio`, audio models only) renders `assist::excerpt` and
  attaches it to this one request.
- **The request** (`assist::request`, on a `nirudaw-assist` thread): the
  same checks as `assist::send` (off or MANUAL, capabilities, the
  monthly cap before any key is read). An HTTP model runs `run::drive`:
  its tool calls go to the engine as `AssistCmd::Tool` with source
  "assist" over a ctl connection of their own (`request::engine_tool`,
  the same call as `nirudaw mcp`), and the results go back to the model
  until it answers without one (at most 16 turns). An agent program gets
  `nirudaw mcp --model NAME --source assist` and makes the calls itself.
  Every turn's cost is summed and written to the ledger. A model that
  wrote proposals as text, and made none through the tools, has them
  sent as `propose_ops` too, so they are validated the same way.
- **Cards are the engine's** (`EngineState::assist`, section 30.2). The
  panel draws them and turns clicks into `AssistCmd`: APPLY (`Apply`),
  SKIP (`Dismiss`), UNDO (`Undo`, refused unless the card's step is the
  newest), APPLY ALL INTO AI MIX N on FULL (`ApplyAll`), USER MIX
  (`UserMix`) and AI MIX N (`RestoreVersion` of the newest AI version
  file). A card shows its lines, its model, the re-measured change
  (`change_text` of `Card::change`) and `Card::check` when the meters
  disagree. Proposals from the panel's own requests always wait as
  pending cards; only an agent the user started (source "mcp") is applied
  at once on FULL.
- **Level-matched A/B** (kept in the UI, `Ab` per card id). B is the
  card's ops from `cards::resolve` as one plain `Op::Batch`; A takes it
  back with `UndoSteps -1`. While playing, each side's short-term loudness
  counts after 3 s (`SETTLE`); once both are known, B is heard again with
  `change_master_volume` of A minus B (at most 12 dB) added to the same
  batch, and the card says LEVEL MATCHED. APPLY and SKIP take a B back
  first, so the trim never stays; closing the panel goes back to A.
- **Help from the manual.** `MANUAL` is docs/NIRUDAW.md built in;
  `manual_excerpt` scores its `##`/`###` sections by the question's words
  (a heading hit counts more, long sections less) and sends the best whole
  sections up to 9000 bytes.
- **Cost.** `estimate` is `niruai::chat::estimate_cost` for the entry;
  `blocked` refuses SEND when this month's ledger total plus the estimate
  passes `monthly_cap`. Agent programs are never counted.
- **Models in Settings.** Every API entry is listed; an AGENT CLI entry
  only when `ModelEntry::available` finds its program. `agent_suggestion`
  offers an installed agent first when no API entry has its key file (USE
  ...). TEST THIS MODEL is `assist::test_model_in` (the probe: answer,
  time, tool call, tokens); FETCH MODELS is `assist::fetch_models_in`
  (new entries merged into models.toml, then the list is read again);
  FOR HELP/MIX/MASTER write `[defaults]` to models.toml.
- **Recipes.** EDIT copies a built-in recipe to the user's folder (it
  then replaces the built-in) and opens the file in NIRUNOTE or the
  desktop's editor; NEW RECIPE writes a template; RELOAD reads them again.

## 31. New tracks from the empty room, quick track rows, inserts and sends on every look (1.6.6)

- `ui/newtrack.rs` builds new tracks as plain ops, one `Op::Batch` each
  (one undo step): `like` (a track like the selected one: kind,
  instrument with its state, effects with their state but never the
  console's NIRUSTRIP, colour, a numbered name, the next free input
  after the selected track's), `fresh` (audio, MIDI with NIRUSYNTH,
  audio with NIRURIG, bus, folder) and `paste_strip` (a new audio track
  with a NIRUSTRIP from the strip clipboard). The new track's id is
  `next_id + 1`, known before the op is applied, so the view selects it
  and `record::reveal_later` scrolls to it on the next draw. Nothing new
  is stored in the project file.
- Record's empty room below the last track: a double-click (the
  selection is remembered on the first click, which deselects in the
  headers) calls `like` at the end; a right click opens the plain list
  menu with `MenuAct::NewTrack`, `FromTemplate` (the NEW TRACK panel on
  its TEMPLATE kind through `panels::new_track_tab`) and `PasteStrip`
  (only when `console::copied_strip` has one).
- The track menu's quick rows (`TrackMenu::with_quick`): INSERT TRACK
  BELOW (`like` at `subtree_end`), ADD EFFECT... (the picker),
  SHOW IN MIXER (`mix::reveal_later`) and ARM (a plain `SetTrack`, not
  an undo step, as the arm button). RENDER, RENDER DRY and EXPORT TRACK
  moved to a RENDER / EXPORT page so the menu fits a laptop.
- `ui/inserts.rs` is the inserts and sends logic every Mix look shares:
  the kind of an effect (`kind_of`, a colour mark), the short bus name
  for a send (`short_bus`), the insert chip menu (`chip_menu`: OPEN,
  BYPASS, REPLACE..., REMOVE, COPY TO SELECTED CHANNELS) and the empty
  send menu (`send_menu`: NEW REVERB RETURN, NEW DELAY RETURN, the
  busses). REPLACE remembers the slot in a thread-local that the picker
  takes: the pick becomes `Batch[RemoveSlot, AddSlot at the index]`. A
  new return is `Batch[AddTrack Bus, AddSlot wet preset, AddSend -12 dB]`.
  CONSOLE hands its menus to the Mix view (`Console::menu_req`), which
  draws them over everything and routes the mouse and keys to them.
- Recording right after a change (1.6.6 fix): `record_as` syncs the
  program before it sends `Cmd::Record` when a change is waiting. Before,
  an arm made just before REC reached the audio thread after the record
  command at the next housekeeping; when a block ran in between, the
  armed track missed the first block and the take landed one buffer
  early. That was the occasional RECORD ALIGNMENT -480 frames failure of
  the loopback test in CI.

## 32. Drum kits from tracks and folders (1.7.0)

- `src/drumkit.rs` (tested in `drumkit/tests.rs`): the GM keys
  (`guess`, `assign_keys`: toms ordered by NIRUDRUMS' `tom_rank`, keys
  never given twice, free keys from 60), the merge (`merge_clips`:
  `Clip::played_midi` of every unmuted clip, notes clipped to their clip,
  one clip per run of overlapping spans), the kit file (`sfz_text`) and
  the two Batches (`kit_ops`, `folder_ops`). The ids the Batch's AddTrack
  and NewFolder give out are found by applying it to a copy of the
  project first, so the Batch is one undo step and every mirror makes
  the same tracks.
- The pieces are rendered by NIRUSAMPLE itself (`render_hit`: the
  plugin instantiated in the engine process from the track's state after
  `flush_states`, a quarter second of silence so its smoothed level
  settles, one note at velocity 1 on the root key or C4 with the Drum
  trigger, until 0.25 s below -120 dB, at most 30 s; a held Keys note is
  let go after 10 s) at the engine's rate, so NIRUDRUMS reads them
  without resampling. They are written as 32-bit float WAVs with an SFZ
  in `media/kits/NAME/` (`write_kit`), synchronously in the engine like
  SampleTrack's decode (a few one-shots take milliseconds).
- NIRUDRUMS reads the SFZ with its own key map (`key_map`), so Mapping
  is set to Kit: a key plays its region's instrument directly, also on
  keys GM does not name. `region_label` names the instrument (and its
  piece and mixer channel through `art_from_name`, else the GM key).
  `volume` is the track's fader plus gain, `pan` its pan (both are a
  balance on stereo), `amp_veltrack` comes from NIRUSAMPLE's Velocity:
  NIRUSAMPLE plays `1 - s + s v^2`, NIRUDRUMS' ranged layers `v^(2 t)` at
  Dynamics 60 %; `veltrack_for` fits `t` in dB (exact at s = 0 and 1).
  `made_kit_state` sets Humanize, Variation, Look-ahead and every piece's
  Room to 0 and every channel's pan to the middle: with those, the kit's
  render equals the sum of the tracks' renders within -60 dB in the unit
  test and -50 dB through the engine's export.
- NIRUDAW has no routing of an instrument's aux outputs to tracks, so the
  kit plays on its main output; its fifteen channels are NIRUDRUMS' own.
- NEW KIT FROM FOLDER: `folder_kit` copies a WAV folder outside the
  project of at most 64 MB (its audio files, two levels deep, as
  NIRUDRUMS reads them) into `media/kits/`; `folder_rows` loads the
  folder's description with `nirudrums::formats::folder`, orders the toms
  and takes the first GM key of each articulation (`art_key`) for the
  row names.
- Media: `taketools::project_uses` counts a file under
  `media/kits/NAME/` as used when a plugin state names the folder or a
  file in it (DISK, CLEAN UP UNUSED AUDIO, ARCHIVE), and COLLECT
  (`mediatools::kit_copy`) points a missing `.../media/kits/...` path at
  the project's own copy after the folder moved.
- UI: `trackmenu::Item::MakeKit` (with two or more picked NIRUSAMPLE
  tracks, before NEW FOLDER FROM n TRACKS) sends `ToEngine::MakeKit`;
  the sample panel's NEW KIT button and a right click on a folder send
  `ToEngine::KitFromFolder`.

## 33. Recording at small buffers (1.15)

The goal: record guitar and vocals at 128 frames (2.7 ms at 48 kHz)
through plugins as safely as REAPER does, on every NIRUX machine. 1.15
measures the engine at the device block and fixes what the measurements
point at.

### The real-time benchmark

`engine::bench` (`nirudaw rtbench`) plays a generated project through the
real engine with no device: busses DRUMS (NIRUCOMP), MUSIC (NIRUEQ), VERB
(NIRUVERB) and DELAY (NIRUDELAY); `--armed` input tracks (default 8) that
monitor and record through NIRURIG or NIRUSTRIP plus NIRUSTRIP with a
send to VERB; `--tracks` playing tracks (default 40) of generated stems
(drums, bass, chords, voice) with NIRUSTRIP and NIRUCOMP, NIRUTAPE on
every fourth, a DELAY send on every third. The stems are made at the run
and never clip.

A driver thread "rtbench-audio" stands in for the device: SCHED_FIFO at
`--prio` (83, othala's PipeWire data loop), `clock_nanosleep` to absolute
block deadlines, so it wakes as a device callback does. It counts the
blocks whose DSP ran past the deadline (misses) and how late each wake
was. `--load N` adds N threads that stream 16 MB through the caches, and
`--jack` drives the engine from a JACK server (PipeWire's libjack with
`NIRUDAW_LIBJACK`) instead. Recording (on by default) writes the armed
inputs through the normal ring and `StreamWriter` threads and checks that
no frame was dropped.

The report, as text or `--json`: per phase (playing, then stopped after
a one second rest) the DSP time against the block (mean, p50, p99,
p99.9, max, blocks over 100 %), misses, the wake latency (p50, p99, max),
CPU and context switches per second per thread group (audio thread, DSP
workers, plugins and other, engine main, prefetch, writers, read from
`/proc/self/task`), minor faults on the audio thread, the heaviest tracks
playing and stopped, the plugins' cost per instance, how much of the
tracks' time could be rendered ahead (not armed, not monitored, not
busses) and must run live, resident and peak memory, and the time to
load the project. `--frames`, `--rate`, `--secs`, `--warm`, `--idle`,
`--workers`, `--cpu-wake` and `--no-record` set the run.

`--rig` (1.15.1) builds a recording project instead: busses DRUMS
(NIRUCOMP) and GIT (NIRUVERB), `--armed` inputs through a guitar
NIRURIG, GIT L and GIT R (a chord stem) through the same rig and BASS
through a bass rig (a fuzz, a NAM amp, the bass cab), all three playing
8 s and resting 8 s, and eight NIRUSAMPLE drum tracks with generated hits
and sixteenth patterns. The NAM captures are generated standard WaveNets
(13802 weights, random: the cost of a real capture, none of its sound)
and the user IR is decaying noise. Each phase also reports the slowest
1 % of blocks against the middle tenth, the tracks in them (mean slow
against typical), the engine time outside the tracks and the commonest
gaps between slow blocks: a gap of 25 is the sleep check below.
The driver sets `SCHED_FIFO|SCHED_RESET_ON_FORK`, as PipeWire does.

### The sample rate guard (1.17)

`control::rate_engine`. The engine reads one file frame of an audio
clip per device frame, and its Rt, plugins and tempo map run at the
device's rate (`host.rate`); MIDI is in beats and stays in time at any
rate. A device at another rate than `project.sample_rate` therefore
plays audio clips slower or faster than the MIDI beside them (seen on
othala: NPLAY left PipeWire's graph at 44.1 kHz, `clock.allowed-rates`
is `[48000, 44100]`, and the engine's JACK client opened at 44.1 kHz
under a 48 kHz project). The engine does not resample the timeline;
it keeps the device at the project's rate or refuses:

- `open_audio` opens JACK at the project's rate (`rate_for_open`);
  niruio sets `PIPEWIRE_RATE=1/RATE` (`node.rate`) next to
  `PIPEWIRE_LATENCY`, so PipeWire switches the graph when nothing holds
  another rate. The first open still takes the server's rate when it
  differs (the old "start over at it" rule);
- every `niructl studio buffer` ask carries `NIRUX_BUFFER_RATE` (the
  project's rate); NIRUWM 0.60 forces `clock.force-rate` while NIRUDAW
  holds the buffer and restores it on release, when the holder's
  process is gone, at studio off and at logout;
- `rate_tick` (housekeeping): the JACK client's rate (live, from the
  sample-rate callback) differs from `host.rate`: the DSP runs at the
  wrong rate, so the transport stops and the device opens again (at
  most every 3 s). A project with another rate under JACK opens the
  device again once to ask for it;
- `rate_refuses`: PLAY refuses while the project has audio (an unmuted
  audio clip or a frozen track), RECORD while an audio track is armed,
  with `gap_words` as an error message. `Status::rate_off` carries the
  device's rate (0: the same) for the CPU popover, TOOLS and `nirux audio
  check`; the status line gets "(project 48 kHz: FIX RATE)";
- `ToEngine::FixRate` (`nirudaw ctl fix-rate`): under JACK studio mode's
  hold with the rate, else `pw-metadata -n settings 0 clock.force-rate`
  by the engine itself, the value before kept in a static and put back
  at quit (also by the quit watchdogs, `let_go_now`) unless someone
  changed it; ALSA and the null device open again at the project's rate
  and keep it in the profile.

Tests: the unit tests in `rate_engine` and the e2e test
`a_sound_card_at_another_rate_never_plays_audio_out_of_time` (the null
device at 44.1 kHz under a 48 kHz project: MIDI plays, RECORD and then
PLAY with a recorded clip refuse with the banner, FIX RATE brings 48 kHz
and recording and playing work).

### The perf gate (1.17)

`engine::perfgate` (`nirudaw perf-gate`) is the release gate on top of
`rtbench`: recording must stay free of dropouts while the desktop is
busy, for NIRUDAW and for a REAPER-like client, at 128 frames
(recording) and 256 (mixing). Each case is a child process, so each
JACK client opens with its own `PIPEWIRE_LATENCY` and `PIPEWIRE_QUANTUM`
(the graph runs exactly that size while it plays, as studio mode forces
it) and nothing of one run is left in the next:

- `engine`: `rtbench --json` (the 40 track project, 8 armed inputs
  recording), on the built-in driver or with `--jack`;
- `plain` (`--child-plain`): one callback thread with fixed plain DSP
  (16 channels of biquad stages), the way REAPER or any JACK program on
  PipeWire's JACK looks to the system. The stage count is calibrated in
  the gate process before any load runs, to `--plain-share` (35 %) of
  the block at each size, so its tail is what the system and the
  desktop add. Both modes report the same numbers.

The desktop load (`--child-load`, started with argv[0]
`nirux-deskload` so NIRUWM's shield sees a desktop program, not
NIRUDAW) is a separate normal-class process: one thread per CPU, bursts
of 30 to 250 ms busy and 20 to 300 ms idle from a seeded generator,
random reads and writes through a shared 64 MB buffer (the last-level
cache is thrashed), a 16 MB page-fault storm in 30 % of the bursts and,
with `--io`, a thread writing, syncing and reading 32 MB files. It is
harsher than a browser and a mail program together, on purpose.
`--baseline` also runs every case without it; `--shield` runs `niructl
studio shield apply` on it (limited to the gate's own children with
`NIRUWM_SHIELD_ONLY_UNDER`) and `restore` after, so the shield is
measured with its real code and no other process is touched.

Each run reports the callback's p50, p99, p99.9 and max (shares of the
block), the callbacks longer than the block, the misses (the built-in
driver's late blocks, or the JACK client's xruns, which include the
driver's), the audio thread's real-time priority and, with the built-in
driver, the wake latency. `gate/perf-gate.txt` (built in, `--gate FILE`
for another) holds the limits as `MODE.FRAMES.NAME = VALUE` lines; the
most specific line wins and counts are per minute of playing. The text
report ends with `perf gate: PASS` or `FAIL` and the broken limits per
run; `--json FILE` writes everything, with the host, the CPU plan and the
governor and energy preference (a CPU that clocks down makes a run
without the load look worse than one with it). Exit 0 passes, 1 fails,
2 is a usage error. Run it on the computers that record: binaries in
`/dev/shm` and a private `HOME` are enough, and over SSH `systemd-run
--user --wait --pipe` gives it the session's real-time limits where the
SSH login has none (othala).

1.17 also makes `rtbench --jack` silent (the outputs are zeroed after
the engine ran): a benchmark never plays through the speakers. And
`topo::leave_shield`, first in `main`: a NIRUDAW started from a
shielded program (a terminal, the launcher) inherited nice 10 and the
desktop's CPUs; when `$XDG_RUNTIME_DIR/nirux-shield` says those are the
shield's values, it takes every online CPU and nice 0 back before any
thread starts, so its plan sees the whole machine.

### Sleeping plugins and their checks (1.15.1)

A plugin that says it is silent sleeps: it is not called while its
input is silent, no notes or events reach it and it was not woken. It
is still called every `SLEEP_CHECK` (24) blocks, or `SLEEP_DEEP` (240)
when stopped with no edit since it fell asleep, so that an edit that
makes sound is heard. In 1.15.0 every plugin's counter started at 0
when it fell asleep, so plugins that fell asleep in the same block
(the transport stops, a part where the guitars rest) were checked in
the same block for good. A check of a NIRURIG that slept is cold
(its weights and state left the caches): a quarter of a 128-frame block
against 8 % warm. Two guitars and a bass made a block of 113 % every
25 blocks: 92 misses in 20 s with `--rig`. Each slot now gets its own
phase (`SLEEP_STAGGER`, 7 blocks apart, from a global counter) that
seeds the counter when it falls asleep, and an effect (no instrument,
no note output) that fell asleep while playing uses `SLEEP_DEEP` while
the transport keeps playing and its edit generation stands still (its
input, an edit, an automation event or a wake wakes it at once): 4
misses, the slowest 1 % 66 %. What was left, tracks whose clips start
in the same block waking together, is the next section.

### Waking ahead of the timeline (1.16.0)

`rtbench --rig` now says where the slow blocks fall against the guitar
and bass clip starts (bins of blocks before and after, for the slowest
1 % and for the blocks over the budget) and the mean and worst block
from 20 blocks before a start to 10 after. On urdr (FIFO 83, the
balanced power preference) the 1.15.1 engine ran at 47 % before the
start and 138 to 144 % in its first block at 128 frames, then 114, 114,
110 and back to the 49 % of all three rigs playing over about eight
blocks (20 ms). Every miss of the playing phase was in the first blocks
after a start. That the extra cost lasts 20 ms, and that three rigs
playing cost no more than three asleep once it has passed, says it is
only partly the caches: most of it is the core's clock, which drops while
the load is low and takes about 20 ms to rise when it jumps. Three cold
rigs in one block is both at once.

`Rt::prewake` runs before the tracks each block. A track that is not
live (armed, monitoring or a bus) whose chain has a sleeping plugin
(`Slot::asleep`), and whose timeline brings sound within the horizon
(`PREWAKE_BLOCKS` blocks or `PREWAKE_SECS`, 150 ms, if longer), starts
warming: its sleeping plugins are called on the silence before the
sound (`Slot::warm` sets the flag a preview sets, so the next block
runs), every block until the sound reaches them. A plugin that stays
silent goes on counting as asleep, so the sleep savings stay
everywhere else. `onset_ahead` finds the sound: the first clip start
(`track_onset`, a scan of the track's clips) or note (a binary search in
the sorted notes) after this block; when the loop end comes first, the
search goes on from the loop start (a clip that plays through it counts
as starting there) from the block the engine wraps in. A seek or a
jump needs nothing of its own: each block looks from where it is, and a
track whose sound is no longer near stops warming. Live parts' jumps are
not foreseen.

The starts are spread (`WakePlan`): at most `PREWAKE_NEW` (1) track
starts warming in a block, and the next one only `PREWAKE_GAP_SECS`
(10 ms) later, so each cold block is alone and the load rises in steps
the clock follows. A track that does not get its turn before its sound
wakes with it, as before. The audio thread allocates nothing for it:
`TrackRt::warming`, `Rt::prewake_since` and `Status::prewakes` (the
starts, a counter rtbench reports per phase). Playing a clip that
starts within a block of the transport starting, or of a seek, still
wakes cold: nothing is ahead to see.

`rtbench --rig --armed 1 --secs 20`, two runs each, 1.15.1 against
1.16.0 taken in turns on a quiet urdr (misses, the worst block):

| Block | 1.15.1 | 1.16.0 |
| --- | --- | --- |
| 64 frames | 4 and 6, 131 and 141 % | 0 and 0, 91 and 92 % |
| 128 frames | 5 and 5, 138 and 144 % | 1 and 0, 103 and 98 % |
| 256 frames | 19 and 31, 120 and 124 % | 0 and 0, 99 and 97 % |

With it the blocks around a start stay at the level of the rest (45 to
52 % at 128 frames), and the mean and p99 do not move (47.5 to 48 %,
52.5 % at 128 frames). The one miss came more than 16 blocks before a
start; four more runs at 128 frames had none, worst blocks 96 to 97 %.
What is left in the slowest 1 % are the rests' own sleep checks (gaps
of 7 blocks: the three rigs' staggered checks), one cold rig at a time.

### The audio thread's class (1.15.1)

`pool::this_thread_priority` asks the kernel (`sched_getscheduler`,
`sched_getparam`), not glibc: `pthread_getschedparam` keeps the policy
it read first in the thread descriptor, so a class rtkit or PipeWire's
module-rt sets later is never seen, and the kernel reports
`SCHED_FIFO|SCHED_RESET_ON_FORK` for PipeWire's data loop, which 1.15.0
compared with `SCHED_FIFO` as it was. `Rt::process_io` checks again every
100 ms until the thread is real time and every 2 s after (one syscall
pair, on the audio thread, rate-limited by the block clock), and calls
`Pool::follow` when the priority changed; `set_pool` (a device opened
again) checks at the next block.

`NIRUDAW_DSP_PRIO` (0 to 99) fixes the workers' priority (1.14 used 9)
and `--cpu-wake 0` leaves the CPUs alone, which is how the before column
below was measured.

### Waking in time

With the CPUs idle between blocks the kernel puts them into their deepest
C-state. urdr's (an i7-11700K) takes 1048 us to leave; the measured wake
of the audio thread was 100 to 170 us late at p50 and 230 us at worst,
9 % of a 128 frame block lost before any DSP ran, and one block in 20 s
went over. A PM QoS request (`/dev/cpu_dma_latency`, the same file
`cyclictest` and JACK2's `-R` setups use) for any value from 1 to 200 us
keeps the cores in shallow states: p50 9 us, worst 20 to 25 us.

`cpuwake::CpuWake` holds the request while sound runs: the device is open
and the transport moves, or a track is armed, or a track monitors. The
request is the file's open descriptor; closing it drops it, so a crash
cannot leave it behind. `cpu_wake_us` in settings.json (absent: 50; 0:
off) and `NIRUDAW_CPU_WAKE_US` set the limit. 0 us (polling) is not used:
it costs a whole core per CPU and measured no better than 50.

The file is root only on most systems. When opening it is refused the
engine notes it once (`Status::cpu_wake` -1) and the CPU popover says so;
`nirux audio check` gives the udev rule
`KERNEL=="cpu_dma_latency", GROUP="audio", MODE="0660"` that lets the
audio group make the request. The cost is power: the cores do not reach
their deepest sleep while a project plays, records or monitors, about
what a playing video costs; stopped and unarmed it is released.

### No page faults on the audio thread

`vec![0.0; n]` of a few hundred kB is mapped lazily as zero pages: the
first write to each 4 kB page faults on the audio thread. `perf` put all
of them in NIRUDELAY's echo line: 234 minor faults in 5 s at 128 frames,
each a few microseconds on a lightly loaded machine and much more under
memory pressure. `niruaudio::dsp::touched_zeros(n)` (and `prefault`)
writes each page once when the buffer is made, on the control thread; the
echo engine and NIRURIG's delays and time effects use it. Playing, the
audio thread now takes 2 to 15 faults per run (the first blocks).
`mlockall` was not used: the engine maps 300 MB of virtual memory for 62
MB resident, and media files are mapped read-only.

### Worker priority

1.14 made the workers SCHED_FIFO at 9. An interrupt thread (threadirqs
runs them at 50) or any FIFO task between 10 and the audio thread's
priority preempted them while the audio thread waited for their tracks:
with a FIFO 50 load of 25 % on every CPU the benchmark's 92 track project
missed 370 blocks in 20 s (p99 150 %). Now the audio thread reads its own
class and priority with `pthread_getschedparam` at its first block
(`Status::audio_prio`), and the workers follow it at one under
(`pool::worker_priority`, at least 1 and at most `RLIMIT_RTPRIO`), as
REAPER's and JACK2's do. The audio thread asks once (`Pool::follow`),
each worker changes its own class at its next wake and tries each value
once (`tried`), so a refused change never spins. The same load now
misses nothing (p99 21.5 %). `Status::worker_prio` is the lowest worker's
priority, and the popover shows both ("Real time: audio thread 83,
workers 82.").

### Clock speed

On intel_pstate with the balanced energy preference, a project spread
over the workers ran each core at 0.9 GHz (each was busy in short
bursts), the 92 track project at 75 % of the block; with the performance
preference the same cores ran at 3.6 to 3.8 GHz and the project at 20 %.
The audio thread of a single threaded project at 57 % ran at 4.3 GHz
on the balanced preference. NIRUDAW does not change the power profile itself: studio
mode does (NIRUWM counts the `nirudaw` window class as a DAW), and `nirux
audio check` reports the governor, preference and profile.

### Measured (urdr, i7-11700K, 48 kHz, 20 s playing, 8 inputs recording)

DSP time as % of the block (p99 / max), misses, wake latency (p50 / max):

| Case | 1.14 behaviour | 1.15 |
| --- | --- | --- |
| 128 frames, 52 tracks | 66.5 / 138.9 %, 1 miss, 168 / 228 us | 59.0 / 77.3 %, 0, 10 / 25 us |
| 64 frames, 52 tracks | 65.5 / 68.2 %, 0, 10 / 21 us | 68.5 / 71.0 %, 0, 10 / 21 us |
| 256 frames, 52 tracks | 59.5 / 62.6 %, 0, 151 / 230 us | 57.0 / 60.2 %, 0, 9 / 31 us |
| 128 frames, 92 tracks (workers on) | 87.0 / 92.7 %, 0, 10 / 172 us | 86.0 / 91.3 %, 0, 10 / 74 us |
| 128 frames, 52 tracks, 14 CPU and 2 memory hogs | 26.5 / 91.5 %, 0 | 19.5 / 81.8 %, 0 |
| 128 frames, 92 tracks, hogs | 26.0 / 29.7 %, 0 | 27.5 / 29.5 %, 0 |
| 128 frames, 92 tracks, FIFO 50 load 25 % on all CPUs | 150.5 / 216.9 %, 370 misses | 21.5 / 25.1 %, 0 |

At 64 frames the blocks come every 1.3 ms and the CPUs never reach the
deep state, so the wake hold changes nothing there. Under the hogs the
cores run at full clock, which is why those loads are lower. Recording
dropped no frame in any run. Resident memory 64 MB (76 MB with 92
tracks), peak 99 to 194 MB; the project loads in 0.15 s.

The engine at rest (null device, the synth template, the window on Xvfb):
engine 1.2 % of a core and 145 switches a second stopped (the null
device's 100 blocks a second), UI 0 % and 0 switches; playing, engine
2.5 % and UI 1.7 % (60 switches a second); the window opens in 0.5 s.

### Anticipative processing (section 28), measured again

In the benchmark project 35 % of a core of the tracks' 56 % could be
rendered ahead; the rest (inputs that monitor through NIRURIG and
NIRUSTRIP, the busses) must run at the device block. With the wake hold
and the priorities above, the 128 frame project already plays at p99
59 % on one thread, and the 92 track one at 21.5 % under interference.
The requirements of section 28 (checkpointable DSP, exact replay) are
unchanged, so 1.15 does not build it: the gain is real only for projects
that one thread cannot carry and whose workers lose to other real-time
work, and the risk (a plugin whose state cannot be restored makes a
different sound after a seek) is the kind REAPER accepts and NIRUDAW
does not. The order stays as section 28 lists it, starting with
`Plugin::checkpoint`.

### Already in place

FTZ and DAZ are on in the audio thread and every worker
(`DenormalGuard`), the prefetch thread reads from disk ahead of the
audio thread, recording goes through a lock-free ring to writer threads,
and recorded audio is moved by the measured round trip (section 4).

## 34. FEEL: the band's performance feel (1.16)

FEEL makes programmed MIDI sound played by a band: velocities, timing and
lengths move the way a drummer, a bassist and a keys player move them. It
is for music that should live (doom, funeral doom, black, death, ambient
and ritual), not for tight, straight music. It never moves a stored note.

### Model

- `Project::feel` (`feel::Feel`, boxed, None in older projects): `on`,
  `style` (`feel::STYLES`), `amount` (0..1, each style has its default),
  `energy` (0..1, 0.5 neutral), `part_energy` (part id, value: Energy
  follows the arrangement), `energy_points` (a curve that wins over the
  parts), `seed`, `more` (accent, push, drift, length, keys spread, top
  voice), `breathe` (tempo breathing, off by default), `locked`.
- `TrackX::feel` (`feel::TrackFeel`): the role (`Role`: kick, snare,
  hi-hat, ride, toms, cymbals, a whole kit by GM key, bass, keys, pad),
  the track's amount (0..1.5) and on. A track without it is not in the
  band.
- `ClipX::feel_off` (FEEL leaves the clip alone: baked, or turned off for
  it) and `ClipX::pre_feel` (the whole clip as it was before BAKE).
- `NOTE_PIN` (bit 15 of a note's channel word): FEEL plays the note as
  written. Older versions ignore the bit.
- Every field is a serde default and skipped when empty, so a project
  without FEEL saves byte for byte as before and the format string stays
  `nirudaw-project 1` (the repository's convention: additive fields, no
  new format). Older NIRUDAW versions open a project with FEEL and play it
  as written.
- Ops: `SetFeel` (a drag merges into one undo step), `SetTrack` with
  `TrackField::Feel`, `BakeFeel`, `RestoreFeel`, `DiscardPreFeel`,
  `ClipFeel`. LOCK FEEL refuses `SetFeel` changes to the sound and
  `TrackField::Feel` until it is unlocked. `ToEngine::FeelAb` is the A/B
  (not an Op, never saved).

### Where it is applied

`feel::project_map(&Project)` is a pure function: for every MIDI clip of
every track in the band it returns the take as it plays (loops and comps
written out) with the feel applied, in beats, and the breathing curve.
`engine::program::compile` calls it once and compiles that take
(`clip_midi_take`) instead of the stored one. So:

- the audio thread does nothing new: the events are in the program like
  any others (the only addition is `Program::click_warp`, read only when
  breathing is on), and nothing allocates there (the no-allocation test
  plays a band with breathing and the click on);
- every instrument gets the same notes: NIRUSAMPLE, NIRUBASS, any other
  plugin, MIDI out; layered instruments stay in phase;
- live input and monitoring never pass through it;
- an export is the same compile as playback (`render` makes a fresh
  host, so A/B never reaches an export);
- the cost is on the control thread at each compile, proportional to the
  notes of the band.

`Resolve::feel_b` (the host's `feel_b`, set by `ToEngine::FeelAb`) makes
the compile skip FEEL: the B of A/B.

### Early notes, loops and locates

Notes may move earlier than written. A note keeps its end after its own
written place (`len` grows by the move), so a start, a locate or a loop
pass that begins at the written place finds it held and the engine's
chase plays it at once (the existing chase of held notes). With a loop on,
no note moves into the loop from outside it or out past its end
(`LOOP_GUARD`, 1/960 beat). Notes stay inside their clip (a clip's first
note cannot rush before the clip starts).

### The models

All randomness is hashed from the seed, the track and the note's place
(beat in 1/3840 and key), so editing one note does not reshuffle the
others, and the same seed gives the same take on any machine. NEW TAKE
changes the seed.

- **Accents by place**: the downbeat 1.0, the middle count 0.78, other
  counts 0.6, the "and" 0.4, triplets 0.3, 16ths 0.2, scaled by the
  style's accent, Energy and density. The hi-hat is lighter on the
  backbeat (2 and 4), the ride a little, the snare's backbeat a little
  stronger.
- **Band stream**: two-octave smooth (C1) value noise at the style's rate
  that every track of the band shares, so the band leans together; each
  track adds its own smooth drift and a small per-note part.
- **Density**: the rate of the role's notes (per second, through the
  tempo map) gives `fast` (4 to 12 notes a second): fast notes are lower
  (`fast_drop`) and their range narrower; slow notes get the full range.
- **Fatigue**: per role stream, exertion grows with fast notes (5 to 14 a
  second) and decays (6 s while playing, 2 s in a break of 0.45 s or
  more): velocity sinks up to 12 % and timing wobbles up to 2.5 times.
- **Limbs**: in runs faster than 7 a second, every second hit is the weak
  limb (the left foot in double kick, the other hand in rolls and
  blasts): softer, a little late, more wobble. A pause of 0.3 s starts
  again on the strong limb.
- **Ghosts and fills**: snare and tom notes under velocity 50 stay ghosts
  (little change, never above 49). Runs of three or more notes within half
  a beat rise across the run on toms (fills), and on the snare when it is
  four or more fast notes. Cymbals speak at part starts and every fourth
  bar line.
- **Timing as a fraction**: the per-note part is a fraction of the local
  note step (clamped to 1/24 to 1/4 beat) and never more than 0.45 of the
  step, so notes never swap places; everything is within 0.08 beats.
- **Bass**: locks to a kick at the same place (within 1/32 beat) by the
  style's `lock` (death tight 1.0, funeral doom 0.3), lays back by `lay`,
  and its lengths lean legato in doom and shorter in tight styles, with
  variation, never into the next note when it was not legato before.
- **Keys**: notes starting within 0.03 beats are a chord: one timing for
  the hand, rolled upwards by the style's spread, the top voice louder,
  inner voices softer; with two hands (notes below G3 and above C4) the
  left hand is softer and a little later; lengths vary; slow rubato over
  four beats. Pads vary less (timing 0.3, spread 0.5, length 0.4).
- **Energy** scales velocity (0.86 to 1.14), accents and rush (black and
  death rush at high Energy, doom drags).
- **Played-in MIDI**: when most notes are off the 1/32 grid, the track's
  amount is halved (it already has a feel).
- **Tempo breathing** (off by default): a slow band-wide curve (eight
  beat knots) added to every track of the band; `Program::click_warp`
  holds it in samples and the click counts where the band's beat is
  (`rt::click_warped`, continuous, so a count is never doubled or lost).
  Audio clips do not move, which is why LOCK FEEL is offered when audio is
  in the project.

### Bake and restore

`feel::bake` replaces each clip with the take FEEL plays (one take, no
loop, no comp, FEEL off for it) and keeps the whole clip as it was in
`pre_feel`. A baked clip's notes from before still give the band its
context (density, fatigue, the kicks the bass locks to), so baking one
clip changes nothing else: bake equals playback sample for sample, events
and velocities (`feel_tests::bake_plays_exactly...`, the engine test
renders bit for bit). Undo works as for any Op; RESTORE PRE-FEEL works
later from the saved project; DISCARD PRE-FEEL forgets the kept notes.

### UI

- Top bar: the FEEL chip after CLICK (OFF, the style's first word, B while
  A/B is on B). A click opens the chooser, a right click is A/B while FEEL
  plays. `Ctrl+Alt+Shift+F` opens it too.
- `ui::feelui::FeelPanel`: every instrument track with its suggested role
  (`feel::suggest_role`: the track name, the NIRUSAMPLE sample or pack
  (NIRU-DS and NIRU-INST names), the folder, NIRUDRUMS as a kit, NIRUBASS
  as bass, synths as pads), all unticked the first time. While FEEL is off
  nothing is sent until START FEEL (one undo step); while it runs every
  change is an Op at once.
- Record: the header chip ("HH 70%", faint when off) opens the chooser
  on that track. Track menu: FEEL..., BAKE FEEL INTO CLIPS. Clip menu:
  BAKE FEEL INTO CLIP, FEEL OFF/ON FOR CLIP, RESTORE PRE-FEEL, DISCARD
  PRE-FEEL. Note menu and `Shift+P`: PIN (FEEL).
- Edit: shadows of where FEEL plays the notes (their strength is the
  velocity) under the notes as written (`feelui::ghost`, worked out once
  per change of the project); a pinned note has a small mark.
- `F` while FEEL is on and the transport runs is A/B; otherwise `F` does
  what it did before (the instrument window, FOLLOW in Edit).

Owner decisions for 1.16: `F` stays the A/B key; one global ENERGY (with
the part values and the curve) for v1, no per-role energy; played-in MIDI
keeps half the amount (`live_factor`). Kit tracks give each note the role
of its drum grid row's name (`feel::kit_key_role`, a layered kit's own
keys), else its GM key.

## 35. Layered drum pieces and KIT TO TRACKS (1.16)

Owner requirement: a layered drum pack (several velocity layers and round
robins per drum, several articulations per hi-hat or ride) must play as
one channel per drum, not one per hit, and every future pack must work,
not only the first one. The format is versioned: NIRU-DS layered drum
pack v1 (`docs/DRUMPACK.md`), checked by `nirudaw pack-check DIR`.

### Where it lives

NIRUSAMPLE plays a drum piece (`plugins/nirusample/src/multi/drumpack.rs`,
NOTES.md "Drum pieces"); NIRUDRUMS stays the whole-kit drummer. A piece is
a MULTI instrument with one combined art and a `Drum` beside it, so the
streaming, the resampling, the loader thread, the project slots and the
no-allocation path are MULTI's. Picking a piece loads only its files.

- Names: `GROUP_Name[_Variant][_Art]_vN_rrN`, read from the end, with a
  keyword table for groups and articulations; unknown groups load as
  plain layered pieces. Pieces up to four folders deep, kit maps (CSV of
  any header with a key and a name column, SFZ) in the top folder and its
  folders (an add-on folder with its own maps is a valid shape).
- `pack.toml` (`[drums]`, `[piece.ID]`) overrides names, roles, layer
  ranges, crossfade, velocity, round robin order, keys and chokes. Ranges:
  pack.toml, then a kit SFZ's `lovel`/`hivel`, then an even split.
- Playing: velocity curve, layer by range with an optional equal power
  crossfade, round robin random without repeat (xorshift, repeatable) or
  in turn per key, `v^(2 * Velocity)` as NIRUDRUMS' `amp_veltrack`, 4
  voices per articulation (6 for cymbals), chokes (closing hat
  articulations, SFZ `group`/`off_by`, CC4 closing, aftertouch).

### KIT TO TRACKS

`drumkit::totracks`. `plan` follows every key the NIRUDRUMS track's clips
play through its Mapping (`nirudrums::mapping::resolve`) to the kit's
instrument and its SFZ key, groups the keys by the piece their files name
(all hi-hats are one piece, they choke each other), and gives each piece
an `sfz:FILE:src>dst` spec (the SFZ's regions exactly, on the played
keys), a Velocity of `amp_veltrack * Dynamics / 60`, round robins in turn,
and a fader and balance from the NIRUDRUMS gains: the mono Direct channel
(`pan_gains(region pan)`, -3 dB each side in the middle), the piece level,
the mixer channel's fader, mute, solo, to-main and pan, the output, and
the track's own fader and pan (`fader_pan`: the near side at the fader,
the far side by the balance, exact for NIRUDAW's stereo balance). A pack
folder kit uses the pack's pieces with an `Art=key` map, a kit map file
its rows.

`ops` is one `Op::Batch`. ONE MIDI TRACK: the piece tracks after the
source with `TrackX::midi_from = Some(source)`, the source's instrument
bypassed and renamed `... MIDI`, its drum grid rows named after the
pieces (for FEEL), all in a folder. SPLIT CLIPS: each piece track gets
copies of the source's MIDI clips with only its keys (CC lanes only on
the hi-hat), FEEL roles from the pieces with the source's amount, the
source muted and out of the band.

`midi_from` (`TrackField::MidiFrom`, None in older projects) is compiled
in `engine::program::compile`: the source's unmuted MIDI clips are added
to the track's events with the source's FEEL takes and TIME OFFSET, so
FEEL, chance and ratchets play the same on every piece. It is one level
(a source cannot itself play another track's MIDI), never the track
itself, and RemoveTrack clears it. Live input still reaches only the
armed track (a follow-up).

### Tests

- NIRUSAMPLE `tests_drums.rs`: generated packs shaped like the owner's
  first one, a minimal one, an odd one (FLAC, unknown groups, pack.toml),
  an add-on folder with its own CSV (`MIDI,Ride`) and SFZ; names, ranges,
  kit maps, layers and crossfade, round robin, chokes, CC4, aftertouch,
  SFZ pieces, a streamed piece that never allocates.
- NIRUDAW `drumkit/totracks/tests.rs`: the plan (pieces, keys, levels,
  pans, roles), one undo step in both ways, `midi_from` rules, FEEL roles
  from rows and ghosts in the soft layers, and the tracks rendered against
  the NIRUDRUMS track through the engine (`host::render`) within -60 dB
  in both ways. `the_audio_thread_never_allocates` has a drum piece track
  fed through `midi_from` with CC4 on.

## 36. DRUMMER: FIT TO KIT by itself and LIMB CHECK per track (1.16)

Owner decisions for 1.16.0:

- LIMB CHECK is a view setting of the drum track, saved in the project
  as `DrumView::limb_off` (written only when it is off). New tracks and
  projects from before have it on; `Shift+B` toggles it for the shown
  track with `SetTrack(Drum)`, like the drum grid's other settings.
- FIT TO KIT runs by itself (`drummer::autofit::hook`). The engine runs
  the hook on every `SetSlotState` and `SetPreset` (in `Engine::apply`
  and in `flush_states`, so a kit change read before a sync is caught
  too). The slot is the instrument of a track whose part DRUMMER wrote
  (`DrumView::roles` not empty), or of a piece track whose `midi_from`
  track is one. When `kit_of` gives another kit after the change, every
  MIDI take of the part track is retargeted from `written_kit` to the
  new kit (`retarget_report`). With hits moved, the op becomes one Batch:
  the state change, a `SetClip` per changed clip and the new roles, so a
  single `Ctrl+Z` brings back both the kit and the part. With no hit
  moved nothing but the state change is applied. Roles the new kit has
  no key for keep their notes, and the status line names them: "Moved 12
  hits to the new kit (Ctrl+Z undoes); no china in this kit: 4 hits kept
  on key 52". Mirror followers (`link_skip`) take the leader's Batch as
  it is. FIT TO KIT in the DRUMMER menu stays for kits that change some
  other way (row names, an older project without roles).
- Tests: `drummer/tests.rs` (the flag through JSON and a project, the
  fit with its undo step, the missing role, the no-change cases) and
  `ui/edit_drummer_tests.rs` (`Shift+B` kept with the track).

## 37. Anticipative rendering (1.18, off by default)

REAPER renders the tracks nothing live reaches about 200 ms ahead of the
playhead on worker threads, so the audio thread only mixes them and a
heavy project costs the device block little. NIRUDAW 1.18 does the same
(`engine/ahead.rs`). It is opt-in (`"anticipative": true` in
`settings.json`, or `NIRUDAW_ANTICIPATIVE=1`) until its hardware runs pass.

**What is rendered ahead.** `program::mark_ahead` sets `PTrack::ahead_ok`
for audio and instrument tracks that are not a bus, not armed, not
monitored, not live armed, have no key input or key tap, no follower, no
morph parameters, no Param modulators and no hardware insert. A kit output
(`aux_src`) goes with its root instrument (`ahead_root`). At play time the
audio thread also keeps an instrument live while it takes live MIDI. The
feature is off as a whole offline (bounce and export are unchanged), in
live mode, while following a MIDI clock, during heat compare and with
`prog.only`.

**What is rendered where.** The producer renders a track up to its fader:
input, clips, notes, plugins and delay compensation (`rt::pre_fader`). The
audio thread does the rest at play time (`rt::post_fader`, `mix_track`):
fader, pan, automation of both, mute, solo, meters, sends and the mix. A
mix edit therefore acts at once and exactly as live, and the meters show
what plays now.

**The ring.** One lockstep ring of chunks (`Desc`: position, length, loop
pass, set of tracks, serial) and per track a frame buffer the producer
allocates on its thread the first time. A chunk is one device block long
(cut at the loop end), so the plugins see the same block lengths and the
same transport as live and a track ahead nulls with the engine without it
(`antic_tests`). The depth is `render_ahead_ms` (200 by default).

**Ownership.** A track's plugins and pre-fader state belong to the
producer while it is ahead and to the audio thread while it is live,
never both. Whoever renders a chunk holds `Shared::lock` (a compare and
swap; the audio thread only ever tries it). Structural commands
(a program, a slot, a track) wait in `cmd_pending` while the producer is
inside a chunk and tracks are ahead, and are applied at the next block
the audio thread gets the lock.

- **Joining** happens only at priming: play, locate, or the start of a
  recording pass before it rolls. The audio thread holds the transport
  (runs the block stopped) until the ring is deep enough
  (`min(target, max(4 blocks, 1024 frames))`), at most 250 ms. A track is
  never added during a take.
- **Leaving** (armed, monitored, a key added) happens by drain: the
  producer stops rendering the track, the audio thread plays the chunks
  that still hold it and runs it live from the first chunk without it.
  Its plugins go on from where the producer left them, with no seam and
  nothing played twice.
- **Stop** gives every track back (under the lock). A chunk that does not
  match the transport (a jump the producer did not see) makes the audio
  thread prime again, or give the tracks back while recording.
- **Underrun.** The ring ran empty: the audio thread renders the chunk
  itself with its worker pool (`render_now`, counted as
  `ahead_inline`). If the producer is inside exactly that chunk it waits a
  third of a block for it; otherwise those tracks are silent for the slice
  (`ahead_underruns`, never expected; the perf gate fails on it).
- **Plugin edits** are seen as a change of the plugins' parameter
  generation between chunks. The producer then keeps the ring at
  `edit_ms` (30 ms) for 1.5 s, so a turned knob follows within that. Live
  MIDI notes to a track ahead, touch and panic go to the producer through
  a queue.

**Threads.** One producer thread (`nirudaw-ahead`, SCHED_FIFO 20 by
default, under the audio thread's workers) plus `ahead_threads - 1`
helpers (`nirudaw-ahd`) that render the tracks of a chunk in parallel. The
audio thread never allocates for it (`tests::the_audio_thread_never_
allocates_with_anticipative_rendering`).

**Limits.** After a locate or stop a plugin's tail may hold up to one
depth of sound not heard. A track disarmed while playing rejoins at the
next start. Busses are always live (their subtree is not pre-rendered);
a track with a key, a follower, morph parameters, Param modulators or a
hardware insert stays live.

**Measuring.** `nirudaw rtbench --anticipative [--ahead-ms MS]` and
`nirudaw perf-gate --anticipative` print the tracks ahead, the renderer's
CPU, the shallowest depth and the counters `ahead_underruns` and
`inline_fallbacks` (also in the JSON, `playing.ahead`).
`gate/perf-gate.txt` has `engine.*.ahead_underruns = 0`.

**Settings.** `settings.json`: `anticipative` (false), `render_ahead_ms`
(200), `ahead_threads` (2). Environment for one run: `NIRUDAW_ANTICIPATIVE`,
`NIRUDAW_AHEAD_MS`, `NIRUDAW_AHEAD_THREADS`, `NIRUDAW_AHEAD_PRIO`.
