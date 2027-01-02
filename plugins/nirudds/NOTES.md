# NIRUDDS notes

NIRUDDS is a dungeon synth ROMpler: sixteen multitimbral parts playing a
ROM of its own, an era engine that plays the ROM the way 80s and 90s
machines did, a master of dark 90s effects and a cassette, and per part
the player's own SFZ, SoundFont, WAV or FLAC. CLAP and VST3 instrument
(no LV2, as every instrument of the suite), an output per part, built
into NIRUDAW. Editor 980 x 650 logical pixels. Latency 0.

## Architecture

| File | Contents |
| --- | --- |
| `src/bank.rs` | `VoiceDef` (recipe, key range and step, hold, loop, layers, TVA/TVF/LFO defaults), the twelve categories |
| `src/voices.rs` | The 153 factory voices, append only (index = Voice value, key = stable id) |
| `src/rom.rs` | ROM rendering (the suite's engines at 32 kHz, offline and deterministic), loops, loudness match, the disk cache and its format, the process-wide cache |
| `src/voice.rs` | One ROM voice: zone playback with era interpolation and word, pitch, glide, TVF (TPT state variable), TVA, vibrato and tremolo per control step |
| `src/era.rs` | The eras (rate, word, companding, interpolation, DAC filter, noise, output stage) and the stage that brings a part from its era rate to the host rate |
| `src/part.rs` | A part: MIDI state, poly/mono/legato, sustain, the layer, LFOs, the era stage, insert EQ and drive, pan and level |
| `src/fx.rs` | The master: reverb (NIRUVERB's engine with a 90s input), chorus (NIRUFX), tape delay (NIRUDELAY), cassette (NIRUTAPE plus flutter, generation loss, hiss), EQ, glue, limiter; the macros |
| `src/atmos.rs` | The ATMOS part: the suite's ambience layers and a fire of its own |
| `src/engine.rs` | MIDI routing (CHANNELS, KEYBOARD, SELECTED), program change, block splitting at events, outputs, sends, the scope the editor reads |
| `src/loader.rs` | The loader thread: ROM voices and own samples handed over with `try_lock`, freed off the audio thread, offline renders wait for them |
| `src/user.rs`, `src/sf2.rs` | Own samples: SFZ (niruaudio's parser), SoundFont 2 (a reader of its own), WAV `smpl`, FLAC, AIFF, Ogg, folders named by notes |
| `src/params.rs` | The parameter table: 42 globals and 16 parts of 34 (append only) |
| `src/layout.rs`, `src/ui.rs` | The editor: MAIN, PARTS (a page per part), FX, ERA; the LCD, the part cells, the voice list, the pixel scene |
| `src/presets.rs`, `presets/` | 59 factory presets |
| `src/tests.rs` | The tests (table, bank, presets, ROM determinism and format, every voice, routing, splits, outputs, eras, own samples, CC0 pack links, the song kits' channels, layout) and two run by hand: `survey` (levels and loop joins) and `cpu_sixteen_parts` |

## The ROM

Each voice is a recipe for one of the suite's engines: NIRUSYNTH
(`Src::Synth`), NIRUSOUNDSCAPES' dry ensembles (`Src::Ensemble`) or
NIRUKEYS (`Src::Keys`, never its sampled grand). `rom::render` plays one
note per root (every `step` semitones from `lo` to `hi`) and velocity
layer at 32 kHz, offline, with the engine's own reverb, delay and limiter
off; a held voice is looped over whole periods near the end of its hold
(the end crossfaded into the frames before the start), a struck voice is
kept whole and trimmed below -80 dB. The ROM is 16 bit, normalised, with
a gain per voice that brings a middle note to the bank's loudness.

Rendering is deterministic (the same bits every time, `rom_rendering_is_deterministic`),
so the cache is only a cache: `~/.cache/nirux-audio/nirudds/rom-VERSION-FORMAT/KEY-RECIPEPRINT.rom`.
A changed recipe or a new version renders again; files are written next
to their place and renamed. All 153 voices render in about 35 s on one
core (about 0.2 s a voice; FUNERAL BELL is the slowest at 2.3 s); only the
voices the parts play are made, on the loader thread. In memory about
2 MB a held voice, 370 MB for the whole bank, shared by every instance in
a process.

The cache need not follow the owner between computers (NIRUVAULT): it is
made again on first use. The user sample folder
`~/.local/share/nirux-audio/nirudds/samples` holds the owner's own files
and may be synced like the other sample libraries. The loader links
every `NIRU-CC0-*` pack of `~/Music/Instruments/CC0 Instruments/` into
it (a symbolic link per pack, once, never over the player's own file),
so the Own sample browser's Library shows the CC0 dungeon pack; its SFZ
files load like any other.

## Channel layout

INIT and the three song kits follow NIRUOMEN's DUNGEON channels: melody
1, chords 2, bass 3, pedal or drone 4, fanfare brass 5, second lead 6,
and drums on 10, where parts 10 to 14 share channel 10 by key range
(war drums 35 and 36, snare 38, timpani 41 to 43, crash 49, gong 52).
Parts 7 to 9, 15 and 16 are extras on their own channels. The other
performances are KEYBOARD patches (one track plays them all).

## Stable ids for other tracks

Voices are chosen by name in presets and states (`p01_voice = "CRYPT
CHOIR"`) and by index in the Voice parameter; both are append only. A
program change N plays voice N.

| Index | Key | Name | Category |
| --- | --- | --- | --- |
| 0 | `crypt_organ` | CRYPT ORGAN | ORGAN |
| 1 | `cathedral_organ` | CATHEDRAL ORGAN | ORGAN |
| 2 | `castle_organ` | CASTLE ORGAN | ORGAN |
| 3 | `flute_stop` | FLUTE STOP | ORGAN |
| 4 | `reed_organ` | REED ORGAN | ORGAN |
| 5 | `funeral_organ` | FUNERAL ORGAN | ORGAN |
| 6 | `chapel_organ` | CHAPEL ORGAN | ORGAN |
| 7 | `tower_pipes` | TOWER PIPES | ORGAN |
| 8 | `plenum` | PLENUM | ORGAN |
| 9 | `ghost_organ` | GHOST ORGAN | ORGAN |
| 10 | `vox_humana` | VOX HUMANA | ORGAN |
| 11 | `rotor_dirge` | ROTOR DIRGE | ORGAN |
| 12 | `crypt_choir` | CRYPT CHOIR | CHOIR |
| 13 | `monk_chant` | MONK CHANT | CHOIR |
| 14 | `ghost_choir` | GHOST CHOIR | CHOIR |
| 15 | `abbey_aah` | ABBEY AAH | CHOIR |
| 16 | `frost_maidens` | FROST MAIDENS | CHOIR |
| 17 | `deep_oohs` | DEEP OOHS | CHOIR |
| 18 | `throat_singers` | THROAT SINGERS | CHOIR |
| 19 | `overtone_chant` | OVERTONE CHANT | CHOIR |
| 20 | `tape_choir` | TAPE CHOIR | CHOIR |
| 21 | `ash_choir` | ASH CHOIR | CHOIR |
| 22 | `whispers` | WHISPERS | CHOIR |
| 23 | `cold_vox` | COLD VOX | CHOIR |
| 24 | `lament_sopranos` | LAMENT SOPRANOS | CHOIR |
| 25 | `hall_of_voices` | HALL OF VOICES | CHOIR |
| 26 | `dungeon_strings` | DUNGEON STRINGS | STRINGS |
| 27 | `cello_lament` | CELLO LAMENT | STRINGS |
| 28 | `low_section` | LOW SECTION | STRINGS |
| 29 | `tremolo_strings` | TREMOLO STRINGS | STRINGS |
| 30 | `sul_pont_frost` | SUL PONT FROST | STRINGS |
| 31 | `frozen_viols` | FROZEN VIOLS | STRINGS |
| 32 | `kingdom_strings` | KINGDOM STRINGS | STRINGS |
| 33 | `string_machine` | STRING MACHINE | STRINGS |
| 34 | `marcato_low` | MARCATO LOW | STRINGS |
| 35 | `pizzicato` | PIZZICATO SHADOWS | STRINGS |
| 36 | `gothic_strings` | GOTHIC STRINGS | STRINGS |
| 37 | `mist_violas` | MIST VIOLAS | STRINGS |
| 38 | `bowed_gloom` | BOWED GLOOM | STRINGS |
| 39 | `tagelharpa` | TAGELHARPA | STRINGS |
| 40 | `north_horn` | NORTH HORN | BRASS |
| 41 | `bronze_lur` | BRONZE LUR | BRASS |
| 42 | `low_horns` | LOW HORNS | BRASS |
| 43 | `war_brass` | WAR BRASS | BRASS |
| 44 | `obsidian_brass` | OBSIDIAN BRASS | BRASS |
| 45 | `dark_horizon` | DARK HORIZON | BRASS |
| 46 | `funeral_trombones` | FUNERAL TROMBONES | BRASS |
| 47 | `tuba_dirge` | TUBA DIRGE | BRASS |
| 48 | `muted_horns` | MUTED HORNS | BRASS |
| 49 | `castle_fanfare` | CASTLE FANFARE | BRASS |
| 50 | `analog_brass` | ANALOG BRASS | BRASS |
| 51 | `herald_trumpet` | HERALD TRUMPET | BRASS |
| 52 | `wizard_flute` | WIZARD FLUTE | WINDS |
| 53 | `bone_flute` | BONE FLUTE | WINDS |
| 54 | `ether_flute` | ETHER FLUTE | WINDS |
| 55 | `crypt_recorder` | CRYPT RECORDER | WINDS |
| 56 | `shawm` | SHAWM | WINDS |
| 57 | `bone_bassoon` | BONE BASSOON | WINDS |
| 58 | `wind_pipes` | WIND PIPES | WINDS |
| 59 | `black_clarinet` | BLACK CLARINET | WINDS |
| 60 | `pipe_drone` | PIPE DRONE | WINDS |
| 61 | `sorrow_oboe` | SORROW OBOE | WINDS |
| 62 | `ocarina` | OCARINA | WINDS |
| 63 | `breath_pipe` | BREATH PIPE | WINDS |
| 64 | `crypt_harpsichord` | CRYPT HARPSICHORD | PLUCKED |
| 65 | `gothic_harpsichord` | GOTHIC HARPSICHORD | PLUCKED |
| 66 | `minstrel_lute` | MINSTREL LUTE | PLUCKED |
| 67 | `dark_harp` | DARK HARP | PLUCKED |
| 68 | `hammer_dulcimer` | HAMMER DULCIMER | PLUCKED |
| 69 | `kantele` | KANTELE | PLUCKED |
| 70 | `night_nylon` | NIGHT NYLON | PLUCKED |
| 71 | `psaltery` | PSALTERY | PLUCKED |
| 72 | `clavichord` | CLAVICHORD | PLUCKED |
| 73 | `frost_zither` | FROST ZITHER | PLUCKED |
| 74 | `harp_of_ash` | HARP OF ASH | PLUCKED |
| 75 | `jaw_harp` | JAW HARP | PLUCKED |
| 76 | `dungeon_bell_keys` | DUNGEON BELL KEYS | KEYS |
| 77 | `music_box` | MUSIC BOX | KEYS |
| 78 | `celesta_of_dust` | CELESTA OF DUST | KEYS |
| 79 | `felt_grand` | FELT GRAND | KEYS |
| 80 | `worn_upright` | WORN UPRIGHT | KEYS |
| 81 | `frozen_tines` | FROZEN TINES | KEYS |
| 82 | `smoky_reed` | SMOKY REED | KEYS |
| 83 | `glass_keys` | GLASS KEYS | KEYS |
| 84 | `tolling_bells` | TOLLING BELLS | BELLS |
| 85 | `iron_gong` | IRON GONG | BELLS |
| 86 | `chapel_bell` | CHAPEL BELL | BELLS |
| 87 | `tubular_bells` | TUBULAR BELLS | BELLS |
| 88 | `glass_chimes` | GLASS CHIMES | BELLS |
| 89 | `rusted_chimes` | RUSTED CHIMES | BELLS |
| 90 | `frost_crotales` | FROST CROTALES | BELLS |
| 91 | `singing_bowl` | SINGING BOWL | BELLS |
| 92 | `handbells` | HANDBELLS | BELLS |
| 93 | `carillon` | CARILLON | BELLS |
| 94 | `temple_gong` | TEMPLE GONG | BELLS |
| 95 | `noir_vibes` | NOIR VIBES | BELLS |
| 96 | `timpani` | TIMPANI | DRUMS |
| 97 | `frame_drum` | FRAME DRUM | DRUMS |
| 98 | `deep_skin` | DEEP SKIN DRUM | DRUMS |
| 99 | `barrow_tom` | BARROW TOM | DRUMS |
| 100 | `thunder_drum` | THUNDER DRUM | DRUMS |
| 101 | `skin_drum` | SKIN DRUM | DRUMS |
| 102 | `march_snare` | MARCH SNARE | DRUMS |
| 103 | `bone_rattle` | BONE RATTLE | DRUMS |
| 104 | `slit_log` | SLIT LOG | DRUMS |
| 105 | `dark_cymbal` | DARK CYMBAL | DRUMS |
| 106 | `anvil` | ANVIL | DRUMS |
| 107 | `tam_tam` | TAM TAM | DRUMS |
| 108 | `cathedral_drone` | CATHEDRAL DRONE | PADS |
| 109 | `eclipse_pad` | ECLIPSE PAD | PADS |
| 110 | `mourning_veil` | MOURNING VEIL | PADS |
| 111 | `frozen_steppe` | FROZEN STEPPE | PADS |
| 112 | `glacial_halo` | GLACIAL HALO | PADS |
| 113 | `winter_pad_93` | WINTER PAD 93 | PADS |
| 114 | `black_ice` | BLACK ICE | PADS |
| 115 | `ossuary_drone` | OSSUARY DRONE | PADS |
| 116 | `hearth_pad` | HEARTH PAD | PADS |
| 117 | `candlelight` | CANDLELIGHT | PADS |
| 118 | `night_sky` | NIGHT SKY | PADS |
| 119 | `hollow_pad` | HOLLOW PAD | PADS |
| 120 | `sorrow_pad` | SORROW PAD | PADS |
| 121 | `earth_throat` | EARTH THROAT | PADS |
| 122 | `shortwave_requiem` | SHORTWAVE REQUIEM | PADS |
| 123 | `pale_moon` | PALE MOON | PADS |
| 124 | `necropolis_wind` | NECROPOLIS WIND | ATMOS |
| 125 | `cavern_breath` | CAVERN BREATH | ATMOS |
| 126 | `ghost_signal` | GHOST SIGNAL | ATMOS |
| 127 | `static_storm` | STATIC STORM | ATMOS |
| 128 | `wasteland_wind` | WASTELAND WIND | ATMOS |
| 129 | `crypt_air` | CRYPT AIR | ATMOS |
| 130 | `ice_wind` | ICE WIND | ATMOS |
| 131 | `distant_thunder` | DISTANT THUNDER | ATMOS |
| 132 | `bowed_cymbal` | BOWED CYMBAL | ATMOS |
| 133 | `iron_rod` | IRON ROD | ATMOS |
| 134 | `ghost_whistle` | GHOST WHISTLE | ATMOS |
| 135 | `spectral_haze` | SPECTRAL HAZE | ATMOS |
| 136 | `abyss_organ` | ABYSS ORGAN | HEAVY |
| 137 | `sub_choir` | SUB CHOIR | HEAVY |
| 138 | `doom_brass` | DOOM BRASS | HEAVY |
| 139 | `war_drums` | WAR DRUMS | HEAVY |
| 140 | `iron_drone` | IRON DRONE | HEAVY |
| 141 | `black_mass` | BLACK MASS | HEAVY |
| 142 | `funeral_bell` | FUNERAL BELL | HEAVY |
| 143 | `tar_pit` | TAR PIT | HEAVY |
| 144 | `leviathan` | LEVIATHAN | HEAVY |
| 145 | `burning_drone` | BURNING DRONE | HEAVY |
| 146 | `abyss_bass` | ABYSS BASS | HEAVY |
| 147 | `black_monolith` | BLACK MONOLITH | HEAVY |
| 148 | `doom_sub` | DOOM SUB | HEAVY |
| 149 | `hell_choir` | HELL CHOIR | HEAVY |
| 150 | `grave_strings` | GRAVE STRINGS | HEAVY |
| 151 | `titan_horns` | TITAN HORNS | HEAVY |
| 152 | `cursed_pipes` | CURSED PIPES | HEAVY |
| 153 | | USER SAMPLE | the part's own sample |

Performances and voice presets (factory preset names):

| File | Name | Category |
| --- | --- | --- |
| `01-init.toml` | Init | Init |
| `02-crypt-of-the-old-king.toml` | Crypt Of The Old King | Classic Dungeon |
| `03-torchlit-corridor.toml` | Torchlit Corridor | Classic Dungeon |
| `04-throne-of-dust.toml` | Throne Of Dust | Classic Dungeon |
| `05-the-wizards-tower.toml` | The Wizard's Tower | Classic Dungeon |
| `06-forgotten-kingdom.toml` | Forgotten Kingdom | Classic Dungeon |
| `07-moonlit-battlements.toml` | Moonlit Battlements | Classic Dungeon |
| `08-frozen-steppe.toml` | Frozen Steppe | Winter |
| `09-ice-crown.toml` | Ice Crown | Winter |
| `10-white-silence.toml` | White Silence | Winter |
| `11-long-winter-night.toml` | Long Winter Night | Winter |
| `12-hearth-and-hall.toml` | Hearth And Hall | Comfy |
| `13-tavern-at-dusk.toml` | Tavern At Dusk | Comfy |
| `14-candlelit-study.toml` | Candlelit Study | Comfy |
| `15-burrow-by-the-fire.toml` | Burrow By The Fire | Comfy |
| `16-blackened-intro.toml` | Blackened Intro | Black Metal Intro |
| `17-under-the-pale-moon.toml` | Under The Pale Moon | Black Metal Intro |
| `18-cold-stone-prelude.toml` | Cold Stone Prelude | Black Metal Intro |
| `19-ossuary-rite.toml` | Ossuary Rite | Crypt And Ritual |
| `20-black-mass.toml` | Black Mass | Crypt And Ritual |
| `21-catacomb-procession.toml` | Catacomb Procession | Crypt And Ritual |
| `22-necropolis.toml` | Necropolis | Crypt And Ritual |
| `23-doom-procession.toml` | Doom Procession | Doom Intro |
| `24-leviathan-rising.toml` | Leviathan Rising | Doom Intro |
| `25-funeral-of-giants.toml` | Funeral Of Giants | Doom Intro |
| `26-iron-foundry.toml` | Iron Foundry | Death Industrial |
| `27-black-monolith.toml` | Black Monolith | Death Industrial |
| `28-tar-pit.toml` | Tar Pit | Death Industrial |
| `29-abyss-throne.toml` | Abyss Throne | Heavy |
| `30-burning-cathedral.toml` | Burning Cathedral | Heavy |
| `31-song-kit-dungeon.toml` | Song Kit: Dungeon | Song Kit |
| `32-song-kit-winter.toml` | Song Kit: Winter | Song Kit |
| `33-song-kit-doom.toml` | Song Kit: Doom | Song Kit |
| `34-voice-crypt-choir.toml` | Crypt Choir | Voice |
| `35-voice-monk-chant.toml` | Monk Chant | Voice |
| `36-voice-abbey-aah.toml` | Abbey Aah | Voice |
| `37-voice-cello-lament.toml` | Cello Lament | Voice |
| `38-voice-tremolo-strings.toml` | Tremolo Strings | Voice |
| `39-voice-tagelharpa.toml` | Tagelharpa | Voice |
| `40-voice-bronze-lur.toml` | Bronze Lur | Voice |
| `41-voice-obsidian-brass.toml` | Obsidian Brass | Voice |
| `42-voice-shawm.toml` | Shawm | Voice |
| `43-voice-ocarina.toml` | Ocarina | Voice |
| `44-voice-gothic-harpsichord.toml` | Gothic Harpsichord | Voice |
| `45-voice-dark-harp.toml` | Dark Harp | Voice |
| `46-voice-psaltery.toml` | Psaltery | Voice |
| `47-voice-felt-grand.toml` | Felt Grand | Voice |
| `48-voice-carillon.toml` | Carillon | Voice |
| `49-voice-temple-gong.toml` | Temple Gong | Voice |
| `50-voice-thunder-drum.toml` | Thunder Drum | Voice |
| `51-voice-tam-tam.toml` | Tam Tam | Voice |
| `52-voice-eclipse-pad.toml` | Eclipse Pad | Voice |
| `53-voice-mourning-veil.toml` | Mourning Veil | Voice |
| `54-voice-earth-throat.toml` | Earth Throat | Voice |
| `55-voice-ghost-signal.toml` | Ghost Signal | Voice |
| `56-voice-bowed-cymbal.toml` | Bowed Cymbal | Voice |
| `57-voice-leviathan.toml` | Leviathan | Voice |
| `58-voice-hell-choir.toml` | Hell Choir | Voice |
| `59-voice-abyss-bass.toml` | Abyss Bass | Voice |

Text slots (`Plugin::strings`): `p01_sample` .. `p16_sample` (a part's own
sample: a path, `file.sf2#N` for a SoundFont preset), `outputs_used` (the
parts a track per part takes, written by NIRUDDS, read by NIRUDAW's PART
OUTPUTS). Outputs: "Part 1" .. "Part 16".

## Real time

The audio thread never allocates or locks: ROMs arrive through the
loader's inbox (`try_lock`), the ones replaced go back through a trash
the loader empties, voices that play a ROM being replaced stop first.
Offline (a render or an export) the first block waits until every voice
the parts play is there (`settle::wait`). Nothing plays: no work and
exact silence (the master sleeps two seconds after the last sound, unless
the reverb is frozen).
