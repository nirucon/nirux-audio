//! The factory voices (`bank::VoiceDef`). Append only: a voice's index is
//! its value in the Voice parameter, its key its stable id.
//!
//! Recipes are the engine's preset lines separated by `;` (see
//! `rom::render`): NIRUSYNTH (`Src::Synth`), NIRUSOUNDSCAPES' dry ensembles
//! (`Src::Ensemble`) and NIRUKEYS (`Src::Keys`). Slow attacks and releases
//! belong to the patch (`env`), not the recipe: the ROM holds the steady
//! sound, as a sample ROM did.
use crate::bank::*;

use Src::{Ensemble as E, Keys as K, Synth as S};

const fn h(key: &'static str, name: &'static str, cat: u8, src: Src, r: &'static str) -> VoiceDef {
    VoiceDef::held(key, name, cat, src, r)
}
const fn st(
    key: &'static str,
    name: &'static str,
    cat: u8,
    src: Src,
    r: &'static str,
    tail: f32,
) -> VoiceDef {
    VoiceDef::struck(key, name, cat, src, r, tail)
}

pub const COUNT: usize = 153;

#[allow(clippy::large_const_arrays)]
pub const VOICES: [VoiceDef; COUNT] = [
    // ---- ORGAN ------------------------------------------------------------
    h("crypt_organ", "CRYPT ORGAN", ORGAN, K,
      "db16=8;db513=0;db8=8;db4=6;db223=0;db2=4;db135=0;db113=0;db1=0;vibrato=C3;click=15;leakage=30;drive=15;tone=-35")
        .env(6.0, 300.0, 1.0, 380.0).info("Stopped pipes and a slow chorus in a cold vault"),
    h("cathedral_organ", "CATHEDRAL ORGAN", ORGAN, S,
      "o1_wave=Organ;o1_shape=85;o1_level=70;o2_wave=Organ;o2_shape=45;o2_oct=-1;o2_level=55;o3_wave=Organ;o3_shape=15;o3_oct=+1;o3_level=25;f1_cutoff=5000;lfo1_shape=Sine;lfo1_rate=6.5;m1_src=LFO 1;m1_dst=Amp;m1_amount=6;drift=10")
        .env(15.0, 300.0, 1.0, 900.0).stereo().info("Full plenum with reeds and a tremulant"),
    h("castle_organ", "CASTLE ORGAN", ORGAN, S,
      "o1_wave=Organ;o1_shape=40;o1_level=70;o2_wave=PCM;o2_shape=60;o2_level=30;f1_cutoff=2800;f1_reso=10;f1_key=20;drift=15;tape_age=45;tape_wow=20")
        .env(30.0, 300.0, 1.0, 600.0).info("A worn castle hall organ on an old tape"),
    h("flute_stop", "FLUTE STOP", ORGAN, K,
      "db16=0;db513=0;db8=8;db4=3;db223=0;db2=0;db135=0;db113=0;db1=0;vibrato=V1;click=0;leakage=10;tone=-20")
        .env(10.0, 300.0, 1.0, 300.0).info("One soft flute stop, the quiet manual"),
    h("reed_organ", "REED ORGAN", ORGAN, S,
      "o1_wave=Saw;o1_level=60;o2_wave=Square;o2_shape=60;o2_level=40;f1_cutoff=1800;f1_reso=10;f1_key=40;lfo1_shape=Sine;lfo1_rate=5;m1_src=LFO 1;m1_dst=Amp;m1_amount=4;drift=18")
        .env(40.0, 300.0, 1.0, 250.0).info("A parlour harmonium, pumped by hand"),
    h("funeral_organ", "FUNERAL ORGAN", ORGAN, K,
      "db16=8;db513=4;db8=6;db4=3;db223=0;db2=0;db135=0;db113=0;db1=0;vibrato=V2;click=10;leakage=40;drive=20;tone=-50")
        .env(20.0, 300.0, 1.0, 700.0).info("Sixteen foot and a dark fifth, slow vibrato"),
    h("chapel_organ", "CHAPEL ORGAN", ORGAN, S,
      "o1_wave=Organ;o1_shape=55;o1_level=70;o2_wave=Organ;o2_shape=25;o2_oct=+1;o2_level=20;f1_cutoff=3500;f1_key=20;drift=8")
        .env(20.0, 300.0, 1.0, 800.0).info("A small chapel positive organ"),
    h("tower_pipes", "TOWER PIPES", ORGAN, S,
      "o1_wave=Organ;o1_shape=85;o1_level=65;o2_wave=Organ;o2_shape=70;o2_oct=-1;o2_level=45;o3_wave=Organ;o3_shape=60;o3_oct=+1;o3_level=25;f1_cutoff=6000;drift=6")
        .env(25.0, 300.0, 1.0, 1200.0).stereo().info("Bright mixtures high in a stone tower"),
    h("plenum", "PLENUM", ORGAN, S,
      "o1_wave=Plenum;o1_shape=50;o1_level=70;o2_wave=Plenum;o2_shape=20;o2_oct=-1;o2_level=40;f1_cutoff=4500;drift=10")
        .env(20.0, 300.0, 1.0, 900.0).info("Every stop drawn: the organ's full chorus"),
    h("ghost_organ", "GHOST ORGAN", ORGAN, K,
      "db16=0;db513=0;db8=8;db4=4;db223=0;db2=2;db135=0;db113=0;db1=0;rotary=Slow;click=5;leakage=50;tone=-20;tape_age=60;tape_wow=45")
        .env(15.0, 300.0, 1.0, 600.0).info("An organ heard through a wall, on warped tape"),
    h("vox_humana", "VOX HUMANA", ORGAN, S,
      "o1_wave=Organ;o1_shape=30;o1_level=60;o2_wave=Choir;o2_shape=40;o2_level=45;f1_type=Formant;f1_cutoff=900;f1_reso=40;vowel=40;f2_type=Low;f2_cutoff=4000;lfo1_shape=Sine;lfo1_rate=5.5;m1_src=LFO 1;m1_dst=Amp;m1_amount=8;drift=12")
        .env(30.0, 300.0, 1.0, 700.0).info("The reed stop that sings like a voice"),
    h("rotor_dirge", "ROTOR DIRGE", ORGAN, K,
      "db16=8;db513=8;db8=8;db4=8;db223=6;db2=6;db135=0;db113=0;db1=4;rotary=Slow;drive=40;click=30;leakage=40;tone=-30")
        .env(8.0, 300.0, 1.0, 450.0).stereo().info("All drawbars through a slow rotor, driven"),
    // ---- CHOIR ------------------------------------------------------------
    h("crypt_choir", "CRYPT CHOIR", CHOIR, E,
      "choir=100;choir_type=Monks;vowel=10;darkness=40;vibrato=10;breath=15;ensemble=6;spread=30;scatter=30;motion=30")
        .env(500.0, 300.0, 1.0, 2500.0).stereo().info("Monks humming OO under a low vault"),
    h("monk_chant", "MONK CHANT", CHOIR, E,
      "choir=100;choir_type=Monks;vowel=30;throat=20;choir_oct=-1;darkness=30;vibrato=8;breath=15")
        .env(400.0, 300.0, 1.0, 2200.0).stereo().info("Low chant with a trace of throat"),
    h("ghost_choir", "GHOST CHOIR", CHOIR, E,
      "choir=100;choir_type=Ghost;vowel=50;breath=40;motion=60;darkness=25")
        .env(900.0, 300.0, 1.0, 3500.0).stereo().info("Voices that are not quite there"),
    h("abbey_aah", "ABBEY AAH", CHOIR, E,
      "choir=100;choir_type=Mixed;vowel=50;vibrato=25;darkness=20")
        .env(450.0, 300.0, 1.0, 2500.0).stereo().info("A mixed choir on AH, wide and cold"),
    h("frost_maidens", "FROST MAIDENS", CHOIR, E,
      "choir=100;choir_type=Female;vowel=60;vibrato=30;darkness=10")
        .env(500.0, 300.0, 1.0, 2800.0).stereo().info("High women's voices over snow"),
    h("deep_oohs", "DEEP OOHS", CHOIR, E,
      "choir=100;choir_type=Male;vowel=0;choir_oct=-1;darkness=50;vibrato=12")
        .env(600.0, 300.0, 1.0, 2500.0).stereo().info("Men an octave down on a closed OO"),
    h("throat_singers", "THROAT SINGERS", CHOIR, E,
      "choir=100;choir_type=Male;throat=70;vowel=20;choir_oct=-1;darkness=30")
        .env(500.0, 300.0, 1.0, 2000.0).stereo().info("Kargyraa undertones from the earth"),
    h("overtone_chant", "OVERTONE CHANT", CHOIR, E,
      "choir=100;choir_type=Male;overtone=60;vowel=40;darkness=10")
        .env(500.0, 300.0, 1.0, 2000.0).stereo().info("A whistling overtone above the drone"),
    h("tape_choir", "TAPE CHOIR", CHOIR, S,
      "o1_wave=Tape Vox;o1_shape=80;o1_level=70;o1_unison=3;o1_detune=25;o2_wave=Choir;o2_shape=30;o2_level=30;f1_cutoff=2500;f1_reso=10;drift=35;spread=50;tape_age=70;tape_wow=60")
        .env(500.0, 300.0, 1.0, 2000.0).stereo().info("The old tape choir, dull and wavering"),
    h("ash_choir", "ASH CHOIR", CHOIR, S,
      "o1_wave=Choir;o1_shape=35;o1_level=75;o1_unison=5;o1_detune=30;o2_wave=Choir;o2_shape=50;o2_oct=+1;o2_level=35;o2_unison=3;o2_detune=35;f1_type=Formant;f1_cutoff=900;f1_reso=50;vowel=30;f2_type=Low;f2_cutoff=4500;f2_reso=5;drift=40;spread=80;chorus_mode=Ensemble;chorus_rate=0.3;chorus_depth=50;chorus_mix=45")
        .env(1200.0, 300.0, 0.9, 3500.0).stereo().info("A synthetic choir of ash and breath"),
    h("whispers", "WHISPERS", CHOIR, E,
      "choir=100;choir_type=Ghost;breath=90;vowel=70;motion=50;darkness=20")
        .env(700.0, 300.0, 1.0, 2500.0).stereo().info("Breath without a voice, close and cold"),
    h("cold_vox", "COLD VOX", CHOIR, S,
      "o1_wave=Choir;o1_shape=50;o1_level=75;o1_unison=3;o1_detune=20;f1_type=Formant;f1_cutoff=1000;f1_reso=45;vowel=60;f2_type=Low;f2_cutoff=3000;drift=15;chorus_mode=Chorus;chorus_rate=0.4;chorus_depth=40;chorus_mix=30")
        .env(250.0, 300.0, 1.0, 1500.0).info("A cheap digital vocal, the 80s kind"),
    h("lament_sopranos", "LAMENT SOPRANOS", CHOIR, E,
      "choir=100;choir_type=Female;vowel=40;vibrato=40;vib_rate=5;darkness=15;choir_oct=+1")
        .env(450.0, 300.0, 1.0, 2800.0).stereo().info("A high lament, a slow wide vibrato"),
    h("hall_of_voices", "HALL OF VOICES", CHOIR, E,
      "choir=100;choir_type=Mixed;choir_oct=-1;cluster=20;vowel=35;darkness=35;ensemble=8;spread=50")
        .env(800.0, 300.0, 1.0, 3500.0).stereo().info("A great crowd of voices, clustered"),
    // ---- STRINGS ----------------------------------------------------------
    h("dungeon_strings", "DUNGEON STRINGS", STRINGS, E,
      "strings=100;str_tone=30;section=Oct Down;bow=20;vibrato=20;darkness=25")
        .env(350.0, 300.0, 1.0, 1800.0).stereo().info("The classic low string pad of the genre"),
    h("cello_lament", "CELLO LAMENT", STRINGS, S,
      "o1_wave=Cello;o1_shape=30;o1_level=75;o1_unison=2;o1_detune=10;f1_cutoff=3000;f1_reso=5;f1_key=40;drift=20")
        .env(200.0, 300.0, 1.0, 900.0).vib(14.0, 5.0, 350.0).info("A lone cello, bowed slow"),
    h("low_section", "LOW SECTION", STRINGS, E,
      "strings=100;str_oct=-1;str_tone=25;bow=25;vibrato=15;darkness=30")
        .env(300.0, 300.0, 1.0, 1600.0).stereo().info("Cellos and basses together"),
    h("tremolo_strings", "TREMOLO STRINGS", STRINGS, E,
      "strings=100;artic=Tremolo;str_tone=35;darkness=20")
        .env(150.0, 300.0, 1.0, 1200.0).stereo().info("Nervous tremolo, a storm far off"),
    h("sul_pont_frost", "SUL PONT FROST", STRINGS, E,
      "strings=100;ponti=70;str_tone=60;vibrato=5;darkness=10")
        .env(400.0, 300.0, 1.0, 1800.0).stereo().info("Glassy bowing near the bridge"),
    h("frozen_viols", "FROZEN VIOLS", STRINGS, E,
      "strings=100;vibrato=0;str_tone=40;cluster=10;bow=15")
        .env(500.0, 300.0, 1.0, 2000.0).stereo().info("Viols without vibrato, still as ice"),
    h("kingdom_strings", "KINGDOM STRINGS", STRINGS, S,
      "o1_wave=Drone;o1_shape=8;o1_level=70;o1_unison=3;o1_detune=18;o2_wave=Drone;o2_shape=35;o2_oct=-1;o2_level=30;f1_cutoff=1700;f1_reso=10;f1_key=40;drift=20;spread=70;tape_age=25;chorus_mode=Ensemble;chorus_rate=0.35;chorus_depth=45;chorus_mix=45")
        .env(900.0, 300.0, 1.0, 2200.0).stereo().info("A forest kingdom's string machine"),
    h("string_machine", "STRING MACHINE", STRINGS, S,
      "o1_wave=Saw;o1_level=70;o1_unison=5;o1_detune=20;f1_cutoff=3000;f1_key=40;drift=10;chorus_mode=Ensemble;chorus_rate=0.5;chorus_depth=60;chorus_mix=55")
        .env(250.0, 300.0, 1.0, 1200.0).stereo().info("A divide-down string machine with ensemble"),
    h("marcato_low", "MARCATO LOW", STRINGS, E,
      "strings=100;artic=Marcato;str_oct=-1;str_tone=40")
        .env(5.0, 400.0, 0.8, 600.0).stereo().vel(0.6, 0.8).info("Hard accented low strings"),
    st("pizzicato", "PIZZICATO SHADOWS", STRINGS, E,
      "strings=100;artic=Spiccato;str_tone=40;attack=5;release=600", 1.2)
        .env(0.5, 100.0, 1.0, 300.0).stereo().info("Short plucked strings in the dark"),
    h("gothic_strings", "GOTHIC STRINGS", STRINGS, S,
      "o1_wave=Cello;o1_shape=30;o1_level=70;o1_unison=5;o1_detune=25;o2_wave=Cello;o2_shape=20;o2_oct=+1;o2_level=30;o2_unison=3;o2_detune=30;o3_wave=Saw;o3_level=15;o3_unison=3;f1_cutoff=3500;f1_reso=5;f1_key=40;drift=30;spread=80;tape_age=12;chorus_mode=Ensemble;chorus_rate=0.3;chorus_depth=55;chorus_mix=50")
        .env(700.0, 300.0, 0.9, 2500.0).stereo().info("Lush wide strings for gothic halls"),
    h("mist_violas", "MIST VIOLAS", STRINGS, E,
      "strings=100;str_tone=20;section=Fifths;vibrato=18;darkness=30")
        .env(500.0, 300.0, 1.0, 2000.0).stereo().info("Violas in open fifths, in the mist"),
    h("bowed_gloom", "BOWED GLOOM", STRINGS, S,
      "o1_wave=Rosin;o1_shape=40;o1_level=75;o1_unison=3;o1_detune=14;f1_cutoff=2000;f1_key=30;drift=22")
        .env(350.0, 300.0, 1.0, 1400.0).info("Rosin and gut, a heavy bow"),
    h("tagelharpa", "TAGELHARPA", STRINGS, S,
      "o1_wave=Rosin;o1_shape=55;o1_level=80;o1_unison=2;o1_detune=8;o2_wave=Rosin;o2_shape=85;o2_oct=-1;o2_level=25;noise_level=4;noise_color=70;f1_cutoff=4500;f1_reso=5;f1_drive=10;f1_key=30;lfo2_shape=Smooth;lfo2_rate=0.3;m2_src=LFO 2;m2_dst=Shape 1;m2_amount=15;drift=30;tape_drive=12")
        .env(200.0, 300.0, 1.0, 1500.0).vib(10.0, 4.5, 200.0).info("The horsehair lyre of the north"),
    // ---- BRASS ------------------------------------------------------------
    h("north_horn", "NORTH HORN", BRASS, S,
      "o1_wave=Saw;o1_level=75;o1_unison=2;o1_detune=10;o3_wave=Saw;o3_oct=-1;o3_level=35;o3_detune=10;f1_type=Ladder;f1_cutoff=700;f1_reso=15;f1_key=60;f1_env=45;f1_drive=30;fenv_attack=150;fenv_decay=900;fenv_sustain=40;amp_attack=60;drift=25;tape_drive=25")
        .env(90.0, 400.0, 1.0, 700.0).vib(8.0, 4.0, 900.0).layers(2).vel(0.5, 1.0).info("A call from the ridge, brassy and raw"),
    h("bronze_lur", "BRONZE LUR", BRASS, S,
      "o1_wave=Horn;o1_shape=50;o1_level=75;o1_unison=2;o1_detune=6;o2_wave=Horn;o2_shape=45;o2_oct=-1;o2_level=40;f1_type=Ladder;f1_cutoff=2500;f1_reso=10;f1_drive=25;f1_key=40;f1_env=30;fenv_attack=400;fenv_decay=2000;fenv_sustain=50;drift=25;tape_drive=20")
        .env(150.0, 400.0, 1.0, 1100.0).vib(6.0, 0.2, 0.0).info("The bronze age horn, long and hollow"),
    h("low_horns", "LOW HORNS", BRASS, E,
      "brass=100;brass_tone=30;brass_oct=-1;darkness=20")
        .env(250.0, 300.0, 1.0, 1400.0).stereo().info("A section of low horns, mellow"),
    h("war_brass", "WAR BRASS", BRASS, E,
      "brass=100;brass_tone=80;brass_oct=0;darkness=10;drive=20")
        .env(120.0, 300.0, 1.0, 900.0).stereo().vel(0.6, 1.2).info("Blaring brass for the battle"),
    h("obsidian_brass", "OBSIDIAN BRASS", BRASS, S,
      "o1_wave=Saw;o1_fine=-7;o1_level=65;o2_wave=Saw;o2_fine=7;o2_level=65;f1_type=Ladder;f1_cutoff=520;f1_reso=20;f1_drive=25;f1_key=50;f1_env=60;fenv_attack=160;fenv_decay=1100;fenv_sustain=35;amp_attack=60;drift=35;spread=60;chorus_mode=Chorus;chorus_rate=0.35;chorus_depth=40;chorus_mix=35")
        .env(70.0, 900.0, 0.9, 650.0).layers(2).vel(0.5, 1.0).stereo().info("Analogue brass, black and glossy"),
    h("dark_horizon", "DARK HORIZON", BRASS, S,
      "o1_wave=Horn;o1_shape=85;o1_oct=-1;o1_level=70;o2_wave=Saw;o2_oct=-1;o2_level=40;o2_unison=3;o2_detune=15;f1_type=Ladder;f1_cutoff=350;f1_reso=15;f1_drive=40;f1_key=40;f1_env=55;fenv_attack=1200;fenv_decay=2000;fenv_sustain=80;amp_attack=200;m1_src=Amp Env;m1_dst=Shape 1;m1_amount=15;drift=20;spread=60;tape_drive=30")
        .render(2.8, 1.0).env(1200.0, 300.0, 1.0, 1500.0).stereo().info("A slow swell of low brass at dusk"),
    h("funeral_trombones", "FUNERAL TROMBONES", BRASS, S,
      "o1_wave=Saw;o1_oct=-1;o1_fine=-5;o1_level=65;o2_wave=Saw;o2_oct=-1;o2_fine=5;o2_level=60;f1_type=Ladder;f1_cutoff=500;f1_reso=15;f1_key=60;f1_env=50;f1_drive=20;fenv_attack=200;fenv_decay=1500;fenv_sustain=40;amp_attack=80;drift=20")
        .env(100.0, 300.0, 1.0, 900.0).layers(2).vel(0.5, 1.0).info("Trombones at the graveside"),
    h("tuba_dirge", "TUBA DIRGE", BRASS, S,
      "o1_wave=Horn;o1_shape=60;o1_oct=-2;o1_level=70;o2_wave=Sine;o2_oct=-2;o2_level=40;f1_type=Ladder;f1_cutoff=400;f1_reso=10;f1_key=50;f1_env=40;fenv_attack=150;fenv_decay=900;fenv_sustain=50;amp_attack=50;drift=15")
        .range(12, 72, 6).env(60.0, 300.0, 1.0, 600.0).info("A low tuba for slow marches"),
    h("muted_horns", "MUTED HORNS", BRASS, E,
      "brass=100;brass_tone=10;darkness=50;brass_oct=-1")
        .env(300.0, 300.0, 1.0, 1500.0).stereo().info("Horns behind a curtain of stone"),
    h("castle_fanfare", "CASTLE FANFARE", BRASS, S,
      "o1_wave=Saw;o1_level=70;o1_unison=3;o1_detune=10;f1_type=Ladder;f1_cutoff=1200;f1_reso=10;f1_key=50;f1_env=50;fenv_attack=10;fenv_decay=400;fenv_sustain=50;amp_attack=20;drift=10;chorus_mode=Chorus;chorus_rate=0.4;chorus_depth=30;chorus_mix=30")
        .env(20.0, 300.0, 1.0, 500.0).layers(2).vel(0.6, 1.0).info("Bright synth brass for the gate"),
    h("analog_brass", "ANALOG BRASS", BRASS, S,
      "o1_wave=Saw;o1_level=70;o2_wave=Saw;o2_fine=10;o2_level=60;f1_type=Ladder;f1_cutoff=900;f1_reso=25;f1_key=50;f1_env=60;fenv_attack=80;fenv_decay=700;fenv_sustain=45;amp_attack=30;drift=15")
        .env(30.0, 300.0, 1.0, 500.0).layers(2).vel(0.6, 1.0).info("The 80s poly brass, warm"),
    h("herald_trumpet", "HERALD TRUMPET", BRASS, S,
      "o1_wave=Horn;o1_shape=90;o1_level=75;f1_type=Ladder;f1_cutoff=2500;f1_reso=10;f1_key=50;f1_env=30;fenv_attack=40;fenv_decay=600;fenv_sustain=60;amp_attack=25;drift=12")
        .env(25.0, 300.0, 1.0, 500.0).vib(10.0, 5.5, 450.0).mono().info("A lone trumpet from the wall"),
    // ---- WINDS ------------------------------------------------------------
    h("wizard_flute", "WIZARD FLUTE", WINDS, S,
      "o1_wave=PCM;o1_shape=70;o1_oct=+1;o1_level=70;noise_level=10;noise_color=60;f1_cutoff=4000;f1_reso=10;f1_key=30;amp_attack=30;drift=10")
        .env(40.0, 300.0, 0.9, 350.0).vib(12.0, 5.5, 500.0).info("The tower's flute, early PCM"),
    h("bone_flute", "BONE FLUTE", WINDS, S,
      "o1_wave=Sine;o1_shape=25;o1_level=80;o2_wave=Sine;o2_oct=+1;o2_level=10;noise_level=18;noise_color=65;f1_cutoff=3000;f1_reso=10;f1_key=60;amp_attack=60;drift=35")
        .env(80.0, 400.0, 0.85, 250.0).vib(10.0, 4.8, 500.0).mono().info("A breathy flute carved from bone"),
    h("ether_flute", "ETHER FLUTE", WINDS, K,
      "instrument=Flute;tone=-20")
        .env(40.0, 300.0, 1.0, 300.0).vib(8.0, 5.0, 400.0).info("A soft modelled flute"),
    h("crypt_recorder", "CRYPT RECORDER", WINDS, S,
      "o1_wave=Square;o1_shape=20;o1_level=50;o2_wave=Sine;o2_level=50;noise_level=8;noise_color=70;f1_cutoff=2500;f1_key=50;amp_attack=25")
        .env(25.0, 300.0, 1.0, 200.0).vib(6.0, 5.0, 400.0).info("A wooden recorder, hollow"),
    h("shawm", "SHAWM", WINDS, S,
      "o1_wave=Saw;o1_level=60;o2_wave=Square;o2_level=40;f1_type=Band;f1_cutoff=1200;f1_reso=30;f1_drive=30;f1_key=50;f2_type=Low;f2_cutoff=4000;amp_attack=20")
        .env(20.0, 300.0, 1.0, 180.0).vib(6.0, 5.5, 300.0).info("A nasal medieval reed"),
    h("bone_bassoon", "BONE BASSOON", WINDS, S,
      "o1_wave=Square;o1_oct=-1;o1_level=60;o2_wave=Saw;o2_oct=-1;o2_level=40;f1_cutoff=900;f1_reso=20;f1_key=50;amp_attack=30")
        .range(12, 72, 6).env(30.0, 300.0, 1.0, 200.0).info("A low double reed, woody"),
    h("wind_pipes", "WIND PIPES", WINDS, S,
      "o1_wave=Sine;o1_level=70;noise_level=30;noise_color=60;f1_cutoff=4000;f1_key=40;amp_attack=60;drift=12")
        .env(80.0, 300.0, 1.0, 350.0).vib(5.0, 4.5, 600.0).info("Pan pipes in a mountain wind"),
    h("black_clarinet", "BLACK CLARINET", WINDS, S,
      "o1_wave=Square;o1_shape=50;o1_level=70;f1_cutoff=1600;f1_key=50;f1_reso=10;amp_attack=25")
        .env(25.0, 300.0, 1.0, 220.0).vib(5.0, 5.0, 500.0).info("A dark, hollow clarinet"),
    h("pipe_drone", "PIPE DRONE", WINDS, S,
      "o1_wave=Saw;o1_level=60;o2_wave=Square;o2_oct=+1;o2_level=30;f1_type=Band;f1_cutoff=1500;f1_reso=40;f1_drive=35;f1_key=40;f2_type=Low;f2_cutoff=5000;drift=8")
        .env(60.0, 300.0, 1.0, 250.0).info("Bagpipe chanter and drone"),
    h("sorrow_oboe", "SORROW OBOE", WINDS, S,
      "o1_wave=Saw;o1_level=70;f1_type=Band;f1_cutoff=900;f1_reso=50;f1_key=60;f2_type=Low;f2_cutoff=3500;amp_attack=25")
        .env(30.0, 300.0, 1.0, 220.0).vib(9.0, 5.2, 400.0).mono().info("A reedy oboe for laments"),
    h("ocarina", "OCARINA", WINDS, S,
      "o1_wave=Sine;o1_level=70;o2_wave=Triangle;o2_level=20;noise_level=5;noise_color=60;f1_cutoff=3500;f1_key=40;amp_attack=30")
        .env(30.0, 300.0, 1.0, 200.0).vib(6.0, 5.0, 350.0).info("A clay flute, round and pure"),
    h("breath_pipe", "BREATH PIPE", WINDS, S,
      "o1_wave=Sine;o1_level=55;noise_level=40;noise_color=40;f1_type=Band;f1_cutoff=800;f1_reso=40;f1_key=100;f2_type=Low;f2_cutoff=4000;drift=15")
        .env(120.0, 300.0, 1.0, 450.0).info("Mostly breath through a pipe"),
    // ---- PLUCKED ----------------------------------------------------------
    st("crypt_harpsichord", "CRYPT HARPSICHORD", PLUCKED, S,
       "o1_wave=Square;o1_shape=85;o1_level=60;o2_wave=Saw;o2_oct=+1;o2_level=35;f1_cutoff=3000;f1_reso=15;f1_key=60;f1_env=35;fenv_attack=0.5;fenv_decay=500;fenv_sustain=0;f2_type=High;f2_cutoff=220;f2_reso=5;amp_decay=2200;amp_curve=55;drift=5;spread=40;chorus_mode=Chorus;chorus_rate=0.5;chorus_depth=25;chorus_mix=25", 2.6)
        .env(0.5, 100.0, 1.0, 400.0).info("A plucked harpsichord deep in the crypt"),
    st("gothic_harpsichord", "GOTHIC HARPSICHORD", PLUCKED, S,
       "o1_wave=Square;o1_shape=55;o1_level=50;o2_wave=Square;o2_shape=72;o2_oct=+1;o2_fine=7;o2_level=40;o3_wave=Saw;o3_oct=-1;o3_level=25;f1_cutoff=2400;f1_reso=20;f1_key=70;f1_env=25;fenv_attack=0.5;fenv_decay=300;fenv_sustain=0;f2_type=High;f2_cutoff=90;f2_reso=5;amp_decay=4500;amp_curve=70;drift=8;spread=60;chorus_mode=Chorus;chorus_rate=0.35;chorus_depth=45;chorus_mix=40", 3.5)
        .env(0.5, 100.0, 1.0, 300.0).stereo().info("Two choirs of strings and a lute stop"),
    st("minstrel_lute", "MINSTREL LUTE", PLUCKED, S,
       "o1_wave=Saw;o1_level=60;o2_wave=Triangle;o2_level=40;f1_cutoff=2200;f1_key=50;f1_env=40;fenv_attack=0.5;fenv_decay=250;fenv_sustain=0;amp_decay=1800;amp_curve=60;drift=6", 2.0)
        .env(0.5, 100.0, 1.0, 300.0).info("A lute for the wandering minstrel"),
    st("dark_harp", "DARK HARP", PLUCKED, S,
       "o1_wave=Triangle;o1_level=70;o2_wave=Sine;o2_oct=+1;o2_level=30;f1_cutoff=3000;f1_key=40;f1_env=30;fenv_attack=0.5;fenv_decay=300;fenv_sustain=0;amp_decay=3500;amp_curve=65;drift=5", 3.5)
        .env(0.5, 100.0, 1.0, 700.0).info("A harp in a dark hall"),
    st("hammer_dulcimer", "HAMMER DULCIMER", PLUCKED, S,
       "o1_wave=Saw;o1_level=55;o2_wave=Saw;o2_fine=8;o2_level=55;f1_cutoff=3500;f1_key=50;f1_env=35;fenv_attack=0.5;fenv_decay=200;fenv_sustain=0;amp_decay=2500;amp_curve=60;drift=5", 2.6)
        .env(0.5, 100.0, 1.0, 500.0).info("Doubled strings struck with hammers"),
    st("kantele", "KANTELE", PLUCKED, S,
       "o1_wave=Triangle;o1_level=70;o2_wave=Square;o2_oct=+1;o2_level=20;f1_cutoff=2600;f1_key=40;f1_env=20;fenv_attack=0.5;fenv_decay=400;fenv_sustain=0;amp_decay=3000;amp_curve=60", 3.0)
        .env(0.5, 100.0, 1.0, 600.0).info("The old northern zither"),
    st("night_nylon", "NIGHT NYLON", PLUCKED, S,
       "o1_wave=Saw;o1_level=70;f1_cutoff=1800;f1_key=50;f1_env=30;fenv_attack=0.5;fenv_decay=150;fenv_sustain=0;amp_decay=1500;amp_curve=60", 1.8)
        .env(0.5, 100.0, 1.0, 300.0).info("Soft gut strings after midnight"),
    st("psaltery", "PSALTERY", PLUCKED, S,
       "o1_wave=Square;o1_shape=70;o1_level=55;o2_wave=Saw;o2_oct=+1;o2_level=30;f1_cutoff=5000;f1_key=40;amp_decay=2500;amp_curve=60;chorus_mode=Chorus;chorus_rate=0.5;chorus_depth=30;chorus_mix=30", 2.6)
        .env(0.5, 100.0, 1.0, 500.0).info("A bright plucked psaltery"),
    st("clavichord", "CLAVICHORD", PLUCKED, S,
       "o1_wave=Square;o1_shape=85;o1_level=65;f1_cutoff=2500;f1_reso=25;f1_key=60;f1_env=50;fenv_attack=0.5;fenv_decay=120;fenv_sustain=0;amp_decay=1200;amp_curve=55", 1.4)
        .env(0.5, 100.0, 1.0, 200.0).info("A small clavichord, intimate"),
    st("frost_zither", "FROST ZITHER", PLUCKED, S,
       "o1_wave=Saw;o1_level=60;o2_wave=Metal;o2_shape=20;o2_level=20;f1_cutoff=4000;f1_key=40;f1_env=20;fenv_attack=0.5;fenv_decay=300;fenv_sustain=0;amp_decay=3000;amp_curve=65", 3.0)
        .env(0.5, 100.0, 1.0, 600.0).info("A zither with a frozen metal ring"),
    st("harp_of_ash", "HARP OF ASH", PLUCKED, S,
       "o1_wave=Sine;o1_level=60;o2_wave=Triangle;o2_level=40;noise_level=6;noise_color=30;f1_cutoff=1800;f1_key=40;amp_decay=5000;amp_curve=70", 4.0)
        .env(0.5, 100.0, 1.0, 900.0).info("A dull, long-ringing harp"),
    st("jaw_harp", "JAW HARP", PLUCKED, S,
       "o1_wave=Saw;o1_oct=-1;o1_level=70;f1_type=Formant;f1_cutoff=800;f1_reso=70;vowel=20;lfo1_shape=Sine;lfo1_rate=2.2;m1_src=LFO 1;m1_dst=Vowel;m1_amount=45;amp_decay=1500;amp_curve=55", 1.6)
        .env(0.5, 100.0, 1.0, 300.0).info("The twanging mouth harp"),
    // ---- KEYS -------------------------------------------------------------
    st("dungeon_bell_keys", "DUNGEON BELL KEYS", KEYS, S,
       "o1_wave=Metal;o1_shape=0;o1_level=55;o2_wave=Sine;o2_level=50;f1_cutoff=4500;f1_reso=10;amp_decay=3500;amp_curve=75;drift=10;tape_age=50", 3.5)
        .env(0.5, 100.0, 1.0, 1500.0).info("Bell keys from a forgotten cellar"),
    st("music_box", "MUSIC BOX", KEYS, S,
       "o1_wave=Sine;o1_level=70;o2_wave=Metal;o2_shape=10;o2_oct=+2;o2_level=20;amp_decay=2000;amp_curve=70", 2.2)
        .range(48, 108, 6).env(0.5, 100.0, 1.0, 600.0).info("A tiny comb, plucked"),
    st("celesta_of_dust", "CELESTA OF DUST", KEYS, S,
       "o1_wave=Sine;o1_level=70;o2_wave=Sine;o2_oct=+2;o2_level=20;amp_decay=2500;amp_curve=70;tape_age=30", 2.6)
        .range(36, 108, 6).env(0.5, 100.0, 1.0, 900.0).info("A celesta in a dusty attic"),
    st("felt_grand", "FELT GRAND", KEYS, K,
       "instrument=Grand;felt=80;tone=-40", 3.0)
        .env(0.5, 100.0, 1.0, 500.0).layers(3).info("A grand with felt on the strings"),
    st("worn_upright", "WORN UPRIGHT", KEYS, K,
       "instrument=Upright;tone=-20", 2.8)
        .env(0.5, 100.0, 1.0, 450.0).layers(3).info("The upright in the old tavern"),
    st("frozen_tines", "FROZEN TINES", KEYS, K,
       "instrument=Tine EP;tone=-30", 3.0)
        .env(0.5, 100.0, 1.0, 500.0).layers(2).info("An electric piano, cold tines"),
    st("smoky_reed", "SMOKY REED", KEYS, K,
       "instrument=Reed EP;tone=-20", 2.4)
        .env(0.5, 100.0, 1.0, 400.0).layers(2).info("A reed electric piano in smoke"),
    st("glass_keys", "GLASS KEYS", KEYS, S,
       "o1_wave=Glass;o1_shape=50;o1_level=70;f1_cutoff=5000;amp_decay=3000;amp_curve=65", 3.0)
        .env(0.5, 100.0, 1.0, 900.0).info("Keys of thin glass"),
    // ---- BELLS ------------------------------------------------------------
    st("tolling_bells", "TOLLING BELLS", BELLS, S,
       "o1_wave=Metal;o1_shape=0;o1_level=80;o2_wave=Metal;o2_shape=0;o2_oct=-1;o2_level=35;o2_fine=-8;f1_cutoff=5000;f1_reso=5;f1_key=40;f1_env=30;fenv_attack=1;fenv_decay=3000;fenv_sustain=0;amp_decay=9000;amp_curve=70;drift=10", 5.0)
        .range(24, 96, 6).layers(1).env(0.5, 100.0, 1.0, 3000.0).info("Bells that toll for the dead"),
    st("iron_gong", "IRON GONG", BELLS, S,
       "o1_wave=Metal;o1_shape=40;o1_oct=-1;o1_level=70;o3_wave=Sine;o3_oct=+1;o3_semi=7;o3_level=0;fm_source=Osc 3;fm_amount=25;f1_cutoff=5000;f1_env=30;fenv_attack=1;fenv_decay=3000;fenv_sustain=0;amp_decay=12000;amp_curve=70;m1_src=Amp Env;m1_dst=FM;m1_amount=30", 6.0)
        .range(24, 84, 6).layers(1).env(0.5, 100.0, 1.0, 4000.0).info("A great iron gong"),
    st("chapel_bell", "CHAPEL BELL", BELLS, S,
       "o1_wave=Metal;o1_shape=20;o1_level=70;o2_wave=Sine;o2_oct=-1;o2_level=40;f1_cutoff=6000;amp_decay=7000;amp_curve=70", 4.5)
        .range(36, 96, 6).layers(1).env(0.5, 100.0, 1.0, 2500.0).info("A small chapel bell"),
    st("tubular_bells", "TUBULAR BELLS", BELLS, S,
       "o1_wave=Metal;o1_shape=60;o1_level=70;o2_wave=Sine;o2_level=40;f1_cutoff=6000;amp_decay=6000;amp_curve=70", 4.0)
        .range(36, 96, 6).env(0.5, 100.0, 1.0, 2000.0).info("Orchestral chimes"),
    st("glass_chimes", "GLASS CHIMES", BELLS, S,
       "o1_wave=Glass;o1_shape=80;o1_level=70;o2_wave=Sine;o2_oct=+2;o2_level=20;amp_decay=4000;amp_curve=70", 3.5)
        .range(48, 108, 6).env(0.5, 100.0, 1.0, 1500.0).info("Chimes of thin glass in a draught"),
    st("rusted_chimes", "RUSTED CHIMES", BELLS, S,
       "o1_wave=Metal;o1_shape=14;o1_level=80;o1_unison=2;o1_detune=10;o2_wave=Metal;o2_shape=43;o2_oct=+1;o2_level=25;f1_type=High;f1_cutoff=300;f1_reso=10;amp_decay=4000;amp_curve=70", 3.5)
        .env(0.5, 100.0, 1.0, 1800.0).info("Rusted metal chimes, out of tune"),
    st("frost_crotales", "FROST CROTALES", BELLS, S,
       "o1_wave=Sine;o1_oct=+1;o1_level=60;o2_wave=Metal;o2_shape=30;o2_oct=+2;o2_level=30;amp_decay=4000;amp_curve=70", 3.5)
        .range(48, 108, 6).env(0.5, 100.0, 1.0, 1500.0).info("Small tuned cymbals, icy"),
    st("singing_bowl", "SINGING BOWL", BELLS, S,
       "o1_wave=Sine;o1_level=70;o2_wave=Metal;o2_shape=5;o2_level=30;o2_fine=4;lfo1_shape=Sine;lfo1_rate=1.2;m1_src=LFO 1;m1_dst=Amp;m1_amount=10;amp_decay=10000;amp_curve=75", 5.0)
        .range(36, 84, 6).layers(1).env(0.5, 100.0, 1.0, 3000.0).info("A bronze bowl that sings and beats"),
    st("handbells", "HANDBELLS", BELLS, S,
       "o1_wave=Sine;o1_level=70;o2_wave=Square;o2_oct=+1;o2_level=10;o3_wave=Sine;o3_oct=+2;o3_level=15;amp_decay=3000;amp_curve=70", 3.0)
        .range(48, 96, 6).env(0.5, 100.0, 1.0, 1200.0).info("Handbells, soft and round"),
    st("carillon", "CARILLON", BELLS, S,
       "o1_wave=Metal;o1_shape=35;o1_level=70;o2_wave=Sine;o2_oct=-1;o2_level=30;o3_wave=Sine;o3_oct=+1;o3_semi=3;o3_level=15;amp_decay=6000;amp_curve=70", 4.5)
        .range(36, 96, 6).layers(1).env(0.5, 100.0, 1.0, 2500.0).info("Tower bells with their minor third"),
    st("temple_gong", "TEMPLE GONG", BELLS, S,
       "o1_wave=Metal;o1_shape=60;o1_oct=-2;o1_level=70;o3_wave=Sine;o3_semi=5;o3_level=0;fm_source=Osc 3;fm_amount=30;f1_cutoff=4000;amp_decay=9000;amp_curve=75", 6.0)
        .range(24, 72, 6).layers(1).env(0.5, 100.0, 1.0, 4000.0).info("A deep temple gong"),
    st("noir_vibes", "NOIR VIBES", BELLS, S,
       "o1_wave=Sine;o1_level=70;o2_wave=Sine;o2_oct=+2;o2_level=15;lfo1_shape=Sine;lfo1_rate=4;m1_src=LFO 1;m1_dst=Amp;m1_amount=15;amp_decay=4000;amp_curve=70", 3.5)
        .range(36, 96, 6).env(0.5, 100.0, 1.0, 1200.0).info("Vibraphone with a slow motor"),
    // ---- DRUMS ------------------------------------------------------------
    st("timpani", "TIMPANI", DRUMS, S,
       "o1_wave=Sine;o1_oct=-1;o1_level=90;o2_wave=Triangle;o2_level=20;noise_level=15;noise_color=30;f1_cutoff=800;f1_env=40;fenv_attack=0.5;fenv_decay=100;fenv_sustain=0;env3_attack=0.5;env3_decay=200;env3_sustain=0;m1_src=Env 3;m1_dst=Pitch;m1_amount=8;amp_decay=3000;amp_curve=65", 2.8)
        .range(24, 72, 6).layers(3).env(0.5, 100.0, 1.0, 1200.0).info("Kettle drums, tuned to the key"),
    st("frame_drum", "FRAME DRUM", DRUMS, S,
       "o1_wave=Sine;o1_oct=-2;o1_level=100;noise_level=35;noise_color=35;f1_cutoff=900;f1_reso=15;f1_env=40;fenv_attack=0.5;fenv_decay=120;fenv_sustain=0;env3_attack=0.5;env3_decay=90;env3_sustain=0;m1_src=Env 3;m1_dst=Pitch;m1_amount=45;amp_decay=900;amp_curve=80", 1.2)
        .range(24, 72, 12).layers(3).env(0.5, 100.0, 1.0, 500.0).info("A wide frame drum, played by hand"),
    st("deep_skin", "DEEP SKIN DRUM", DRUMS, S,
       "o1_wave=Sine;o1_oct=-2;o1_level=100;o2_wave=Triangle;o2_oct=-1;o2_level=20;noise_level=20;noise_color=25;f1_cutoff=500;f1_reso=20;f1_env=30;fenv_attack=0.5;fenv_decay=80;fenv_sustain=0;env3_attack=0.5;env3_decay=700;env3_sustain=0;m1_src=Env 3;m1_dst=Pitch;m1_amount=30;amp_decay=2500;amp_curve=65", 2.4)
        .range(24, 72, 12).layers(3).env(0.5, 100.0, 1.0, 900.0).info("A deep ritual drum skin"),
    st("barrow_tom", "BARROW TOM", DRUMS, S,
       "o1_wave=Triangle;o1_oct=-1;o1_level=90;noise_level=30;noise_color=40;f1_cutoff=700;f1_reso=25;f1_drive=40;f1_key=40;f1_env=40;fenv_attack=0.5;fenv_decay=60;fenv_sustain=0;env3_attack=0.5;env3_decay=120;env3_sustain=0;m1_src=Env 3;m1_dst=Pitch;m1_amount=40;amp_decay=1000;amp_curve=65;tape_drive=50", 1.4)
        .range(24, 72, 12).layers(3).env(0.5, 100.0, 1.0, 500.0).info("A tom from the burial mound"),
    st("thunder_drum", "THUNDER DRUM", DRUMS, S,
       "o1_wave=Sine;o1_oct=-2;o1_level=100;noise_level=30;noise_color=20;f1_cutoff=400;f1_reso=10;f1_env=50;fenv_attack=0.5;fenv_decay=150;fenv_sustain=0;env3_attack=0.5;env3_decay=200;env3_sustain=0;m1_src=Env 3;m1_dst=Pitch;m1_amount=50;amp_decay=2500;amp_curve=70", 2.4)
        .range(24, 60, 12).layers(3).env(0.5, 100.0, 1.0, 1000.0).info("A huge drum like far thunder"),
    st("skin_drum", "SKIN DRUM", DRUMS, S,
       "o1_wave=Sine;o1_oct=-1;o1_level=80;noise_level=40;noise_color=45;f1_cutoff=1200;f1_env=30;fenv_attack=0.5;fenv_decay=80;fenv_sustain=0;env3_attack=0.5;env3_decay=60;env3_sustain=0;m1_src=Env 3;m1_dst=Pitch;m1_amount=30;amp_decay=500;amp_curve=75", 0.8)
        .range(36, 72, 12).layers(3).env(0.5, 100.0, 1.0, 300.0).info("A tight hand drum"),
    st("march_snare", "MARCH SNARE", DRUMS, S,
       "o1_wave=Triangle;o1_level=30;noise_level=80;noise_color=60;f1_type=Band;f1_cutoff=2000;f1_reso=10;f1_key=20;amp_decay=300;amp_curve=70", 0.6)
        .range(36, 72, 12).layers(3).env(0.5, 100.0, 1.0, 200.0).info("A field snare for the march"),
    st("bone_rattle", "BONE RATTLE", DRUMS, S,
       "o1_wave=Metal;o1_shape=50;o1_oct=+1;o1_level=65;noise_level=100;noise_color=85;f1_type=Band;f1_cutoff=4000;f1_reso=5;f1_key=30;lfo1_shape=Triangle;lfo1_rate=18;m1_src=LFO 1;m1_dst=Amp;m1_amount=-25;amp_decay=1600;amp_curve=40", 1.6)
        .range(48, 72, 12).layers(2).env(0.5, 100.0, 1.0, 400.0).info("A rattle of dry bones"),
    st("slit_log", "SLIT LOG", DRUMS, S,
       "o1_wave=Sine;o1_level=95;o2_wave=Sine;o2_oct=+1;o2_semi=5;o2_level=0;fm_source=Osc 2;fm_amount=35;f1_cutoff=2500;f1_reso=20;f1_key=60;m1_src=Amp Env;m1_dst=FM;m1_amount=40;amp_decay=1300;amp_curve=60", 1.4)
        .range(36, 84, 6).layers(2).env(0.5, 100.0, 1.0, 400.0).info("A hollow log, struck"),
    st("dark_cymbal", "DARK CYMBAL", DRUMS, S,
       "o1_wave=Metal;o1_shape=90;o1_oct=+2;o1_level=50;noise_level=50;noise_color=80;f1_type=High;f1_cutoff=3000;amp_decay=3000;amp_curve=65", 3.0)
        .range(48, 72, 12).layers(2).env(0.5, 100.0, 1.0, 1500.0).info("A dark, trashy cymbal"),
    st("anvil", "ANVIL", DRUMS, S,
       "o1_wave=Metal;o1_shape=57;o1_level=80;o2_wave=Saw;o2_oct=-1;o2_level=30;o3_wave=Sine;o3_oct=+1;o3_semi=5;o3_level=0;fm_amount=30;fm_source=Osc 3;f1_type=Band;f1_cutoff=1800;f1_reso=50;f1_env=40;fenv_attack=1;fenv_decay=600;fenv_sustain=10;amp_decay=2500;amp_curve=65;tape_drive=45", 2.4)
        .range(36, 84, 12).layers(2).env(0.5, 100.0, 1.0, 900.0).info("The smith's anvil in the forge"),
    st("tam_tam", "TAM TAM", DRUMS, S,
       "o1_wave=Metal;o1_shape=80;o1_oct=-1;o1_level=70;noise_level=20;noise_color=50;f1_cutoff=5000;amp_decay=7000;amp_curve=70", 5.0)
        .range(36, 60, 12).layers(2).env(0.5, 100.0, 1.0, 3000.0).info("An orchestral tam tam"),
    // ---- PADS -------------------------------------------------------------
    h("cathedral_drone", "CATHEDRAL DRONE", PADS, S,
      "o1_wave=Organ;o1_shape=60;o1_level=70;o1_unison=2;o1_detune=12;o2_wave=Drone;o2_shape=30;o2_oct=-1;o2_level=55;o2_unison=3;o2_detune=18;o3_wave=Choir;o3_shape=20;o3_oct=+1;o3_level=30;o3_unison=3;o3_detune=25;sub_level=25;f1_type=Ladder;f1_cutoff=1800;f1_reso=15;f1_drive=10;f1_key=30;drift=35;spread=70;chorus_mode=Ensemble;chorus_rate=0.25;chorus_depth=40;chorus_mix=35;tape_drive=15")
        .env(2500.0, 300.0, 1.0, 6000.0).stereo().info("Organ, drone and choir filling a nave"),
    h("eclipse_pad", "ECLIPSE PAD", PADS, S,
      "o1_wave=Drone;o1_shape=30;o1_level=65;o1_unison=5;o1_detune=40;o2_wave=Choir;o2_shape=20;o2_oct=+1;o2_level=40;o2_unison=3;o2_detune=30;o3_wave=Square;o3_shape=50;o3_oct=-1;o3_level=30;f1_type=Ladder;f1_cutoff=1100;f1_reso=35;f1_key=30;f2_type=Notch;f2_cutoff=2200;f2_reso=30;drift=35;spread=90;chorus_mode=Ensemble;chorus_rate=0.35;chorus_depth=40;chorus_mix=40")
        .env(2000.0, 300.0, 0.9, 5000.0).stereo().info("The sun goes out, slowly"),
    h("mourning_veil", "MOURNING VEIL", PADS, S,
      "o1_wave=Organ;o1_shape=20;o1_level=65;o1_unison=3;o1_detune=15;o2_wave=Choir;o2_shape=80;o2_level=50;o2_unison=3;o2_detune=20;f1_cutoff=1200;f1_reso=35;f1_key=30;drift=30")
        .env(2500.0, 300.0, 0.9, 6000.0).info("A black veil of organ and voice"),
    h("frozen_steppe", "FROZEN STEPPE", PADS, S,
      "o1_wave=Saw;o1_level=60;o1_unison=7;o1_detune=45;o2_wave=Square;o2_shape=40;o2_oct=-1;o2_level=50;o2_unison=3;o2_detune=20;noise_level=8;noise_color=90;f1_type=Ladder;f1_cutoff=1400;f1_reso=25;f1_key=30;spread=100;drift=25;chorus_rate=0.3;chorus_depth=60;chorus_mix=30")
        .env(900.0, 300.0, 0.85, 4000.0).stereo().info("Wide cold saws over endless snow"),
    h("glacial_halo", "GLACIAL HALO", PADS, S,
      "o1_wave=Glass;o1_shape=30;o1_oct=+1;o1_level=60;o1_unison=4;o1_detune=18;o2_wave=Choir;o2_shape=10;o2_level=35;f1_cutoff=6000;f1_reso=10;drift=15;spread=100;chorus_mode=Ensemble;chorus_rate=0.3;chorus_depth=60;chorus_mix=40")
        .env(2500.0, 300.0, 1.0, 8000.0).stereo().info("A halo of ice around the moon"),
    h("winter_pad_93", "WINTER PAD 93", PADS, S,
      "o1_wave=PCM;o1_shape=10;o1_level=60;o1_unison=3;o1_detune=18;o2_wave=Saw;o2_level=30;o2_unison=5;o2_detune=30;o3_wave=PCM;o3_shape=25;o3_oct=+1;o3_level=20;f1_cutoff=2600;f1_reso=20;f1_key=30;drift=25;spread=80;chorus_mode=Ensemble;chorus_rate=0.4;chorus_depth=50;chorus_mix=40")
        .env(2000.0, 300.0, 0.95, 5000.0).stereo().info("The PCM pad of a winter in 1993"),
    h("black_ice", "BLACK ICE", PADS, S,
      "o1_wave=Glass;o1_shape=100;o1_level=40;o1_unison=3;o1_detune=8;o2_wave=Cello;o2_shape=90;o2_oct=-1;o2_level=45;sub_level=30;sub_mode=-2 Sine;f1_cutoff=3000;f1_reso=10;drift=30;spread=80;tape_age=20;chorus_mode=Ensemble;chorus_rate=0.2;chorus_depth=40;chorus_mix=25")
        .env(4000.0, 300.0, 1.0, 9000.0).stereo().info("Glass over a cello, under black ice"),
    h("ossuary_drone", "OSSUARY DRONE", PADS, S,
      "o1_wave=Rosin;o1_shape=80;o1_oct=-1;o1_level=70;o2_wave=Throat;o2_shape=0;o2_oct=-1;o2_level=40;f1_cutoff=1600;f1_reso=15;f1_key=20;f2_type=Comb;f2_cutoff=110;f2_reso=45;f2_key=100;filter_route=Parallel;drift=25;tape_age=25")
        .env(2500.0, 300.0, 1.0, 6000.0).info("Bowed bones and a throat in the ossuary"),
    h("hearth_pad", "HEARTH PAD", PADS, S,
      "o1_wave=Saw;o1_level=60;o1_unison=5;o1_detune=15;o2_wave=Square;o2_oct=-1;o2_level=40;f1_cutoff=1400;f1_key=30;f1_reso=10;drift=15;chorus_mode=Chorus;chorus_rate=0.3;chorus_depth=45;chorus_mix=35")
        .env(700.0, 300.0, 1.0, 2500.0).stereo().info("Warm and safe by the fire"),
    h("candlelight", "CANDLELIGHT", PADS, S,
      "o1_wave=Triangle;o1_level=65;o2_wave=Sine;o2_oct=+1;o2_level=30;f1_cutoff=2500;drift=12;chorus_mode=Chorus;chorus_rate=0.35;chorus_depth=40;chorus_mix=40")
        .env(500.0, 300.0, 1.0, 2000.0).stereo().info("Soft light for a cosy room"),
    h("night_sky", "NIGHT SKY", PADS, S,
      "o1_wave=Glass;o1_shape=60;o1_level=60;o2_wave=Tape Vox;o2_shape=40;o2_level=35;f1_cutoff=3000;drift=20;spread=80")
        .env(1500.0, 300.0, 1.0, 5000.0).stereo().info("Stars over a cold forest"),
    h("hollow_pad", "HOLLOW PAD", PADS, S,
      "o1_wave=Square;o1_shape=50;o1_level=70;o1_unison=3;o1_detune=12;f1_type=Band;f1_cutoff=700;f1_reso=30;f1_key=50;f2_type=Low;f2_cutoff=4000;drift=15")
        .env(600.0, 300.0, 1.0, 2500.0).info("An empty, hollow square pad"),
    h("sorrow_pad", "SORROW PAD", PADS, S,
      "o1_wave=Saw;o1_level=60;o1_fine=-6;o2_wave=Saw;o2_level=60;o2_fine=6;f1_cutoff=900;f1_reso=15;f1_key=40;lfo1_shape=Smooth;lfo1_rate=0.6;m1_src=LFO 1;m1_dst=Cutoff;m1_amount=10;drift=20")
        .env(900.0, 300.0, 1.0, 3000.0).info("Two slow saws of grief"),
    h("earth_throat", "EARTH THROAT", PADS, S,
      "o1_wave=Saw;o1_oct=-1;o1_level=80;sub_level=25;f1_type=Formant;f1_cutoff=700;f1_reso=90;vowel=85;f2_type=Band;f2_cutoff=2000;f2_reso=70;filter_route=Parallel;drift=20")
        .env(1500.0, 300.0, 0.95, 4000.0).info("The earth itself, singing"),
    h("shortwave_requiem", "SHORTWAVE REQUIEM", PADS, S,
      "o1_wave=Radio;o1_shape=20;o1_level=70;o2_wave=Radio;o2_shape=100;o2_level=15;f1_type=Band;f1_cutoff=1300;f1_reso=20;drift=30;tape_age=55;tape_wow=30")
        .env(600.0, 300.0, 0.9, 3000.0).info("A requiem caught between stations"),
    h("pale_moon", "PALE MOON", PADS, S,
      "o1_wave=Sine;o1_level=60;o2_wave=Triangle;o2_oct=+1;o2_level=35;o2_unison=3;o2_detune=15;f1_cutoff=4000;drift=15;spread=70")
        .env(1200.0, 300.0, 1.0, 4000.0).stereo().info("Pale and pure, high in the sky"),
    // ---- ATMOS ------------------------------------------------------------
    h("necropolis_wind", "NECROPOLIS WIND", ATMOS, S,
      "o1_wave=Throat;o1_oct=-1;o1_level=15;noise_level=80;noise_color=55;f1_type=Formant;f1_cutoff=800;f1_reso=70;vowel=50;f2_type=Low;f2_cutoff=2500;lfo1_shape=Smooth;lfo1_rate=0.35;m1_src=LFO 1;m1_dst=Vowel;m1_amount=45;drift=20")
        .render(3.0, 1.8).env(3000.0, 300.0, 1.0, 6000.0).info("Wind through the city of the dead"),
    h("cavern_breath", "CAVERN BREATH", ATMOS, S,
      "o1_wave=Choir;o1_shape=90;o1_oct=-1;o1_level=35;noise_level=100;noise_color=35;f1_type=Band;f1_cutoff=260;f1_reso=60;f1_key=100;f2_type=Formant;f2_cutoff=900;f2_reso=50;vowel=40;lfo2_shape=Smooth;lfo2_rate=0.5;m2_src=LFO 2;m2_dst=Amp;m2_amount=30;drift=20")
        .render(3.0, 1.8).env(900.0, 300.0, 1.0, 3500.0).info("The cave breathes in and out"),
    h("ghost_signal", "GHOST SIGNAL", ATMOS, S,
      "o1_wave=Radio;o1_shape=20;o1_level=70;o2_wave=Sine;o2_oct=-1;o2_level=30;f1_type=Band;f1_cutoff=900;f1_reso=35;lfo1_shape=Smooth;lfo1_rate=0.6;m1_src=LFO 1;m1_dst=Shape 1;m1_amount=55;drift=40;tape_age=65;tape_wow=70")
        .render(3.0, 1.8).env(1200.0, 300.0, 1.0, 3000.0).info("A signal from nowhere, drifting"),
    h("static_storm", "STATIC STORM", ATMOS, S,
      "o1_level=0;noise_level=90;noise_color=85;f1_type=Band;f1_cutoff=1500;f1_reso=60;f2_type=Comb;f2_cutoff=220;f2_reso=50;filter_route=Parallel;lfo1_shape=S&H;lfo1_rate=9;m1_src=LFO 1;m1_dst=Cutoff 1;m1_amount=40")
        .render(3.0, 1.8).env(300.0, 300.0, 1.0, 2000.0).info("A storm of static and combs"),
    h("wasteland_wind", "WASTELAND WIND", ATMOS, S,
      "o1_level=0;noise_level=100;noise_color=55;f1_type=Band;f1_cutoff=700;f1_reso=80;f1_key=50;f2_type=Low;f2_cutoff=3000;lfo1_shape=Smooth;lfo1_rate=0.5;m1_src=LFO 1;m1_dst=Cutoff;m1_amount=30;spread=100;chorus_mode=Ensemble;chorus_rate=0.2;chorus_depth=50;chorus_mix=30")
        .render(3.0, 1.8).env(2500.0, 300.0, 1.0, 5000.0).stereo().info("Tuned wind over the wastes"),
    h("crypt_air", "CRYPT AIR", ATMOS, S,
      "o1_level=0;noise_level=60;noise_color=30;f1_cutoff=800;f1_reso=30;f1_key=100;drift=10")
        .render(3.0, 1.8).env(1500.0, 300.0, 1.0, 4000.0).info("Still, stale air in a sealed crypt"),
    h("ice_wind", "ICE WIND", ATMOS, S,
      "o1_level=0;noise_level=100;noise_color=80;f1_type=Band;f1_cutoff=2500;f1_reso=70;f1_key=60;lfo1_shape=Smooth;lfo1_rate=0.7;m1_src=LFO 1;m1_dst=Cutoff;m1_amount=25")
        .render(3.0, 1.8).env(1500.0, 300.0, 1.0, 4000.0).info("A thin, high wind of ice"),
    st("distant_thunder", "DISTANT THUNDER", ATMOS, S,
       "o1_level=0;noise_level=100;noise_color=10;f1_cutoff=200;f1_reso=10;f1_env=40;fenv_attack=300;fenv_decay=2500;fenv_sustain=0;amp_attack=200;amp_decay=5000;amp_curve=60", 5.0)
        .range(24, 60, 12).layers(1).env(0.5, 100.0, 1.0, 3000.0).info("Thunder rolling beyond the mountains"),
    h("bowed_cymbal", "BOWED CYMBAL", ATMOS, S,
      "o1_wave=Metal;o1_shape=70;o1_level=60;noise_level=20;noise_color=70;f1_type=High;f1_cutoff=1500;drift=15")
        .render(3.0, 1.6).env(1200.0, 300.0, 1.0, 3500.0).info("A cymbal bowed until it screams softly"),
    h("iron_rod", "IRON ROD", ATMOS, S,
      "o1_wave=Metal;o1_shape=20;o1_level=70;f1_type=Band;f1_cutoff=1200;f1_reso=70;f1_key=80;drift=10")
        .env(800.0, 300.0, 1.0, 3000.0).info("An iron rod ringing in the wind"),
    h("ghost_whistle", "GHOST WHISTLE", ATMOS, S,
      "o1_wave=Sine;o1_level=40;noise_level=50;noise_color=60;f1_type=Band;f1_cutoff=1500;f1_reso=80;f1_key=100;drift=25")
        .env(900.0, 300.0, 1.0, 2500.0).vib(18.0, 0.8, 0.0).info("Wind whistling through a keyhole"),
    h("spectral_haze", "SPECTRAL HAZE", ATMOS, E,
      "texture=100;tex_kind=Wind;tex_tone=40;choir=30;choir_type=Ghost;vowel=60;breath=60;motion=70")
        .render(3.0, 1.8).env(1500.0, 300.0, 1.0, 4000.0).stereo().info("Wind and ghosts in the haze"),
    // ---- HEAVY ------------------------------------------------------------
    h("abyss_organ", "ABYSS ORGAN", HEAVY, S,
      "o1_wave=Organ;o1_shape=85;o1_oct=-1;o1_level=70;o2_wave=Organ;o2_shape=45;o2_oct=-2;o2_level=60;o3_wave=Organ;o3_shape=15;o3_level=35;sub_level=40;sub_mode=-2 Sine;f1_cutoff=2500;f1_drive=40;tape_drive=40;drift=10")
        .range(12, 84, 6).env(20.0, 300.0, 1.0, 1200.0).info("The organ at the bottom of the abyss"),
    h("sub_choir", "SUB CHOIR", HEAVY, E,
      "choir=100;choir_type=Male;choir_oct=-2;throat=50;darkness=60;vowel=5;breath=10")
        .range(24, 84, 6).env(700.0, 300.0, 1.0, 3000.0).stereo().info("A choir two octaves under the floor"),
    h("doom_brass", "DOOM BRASS", HEAVY, S,
      "o1_wave=Horn;o1_shape=70;o1_oct=-1;o1_level=70;o2_wave=Saw;o2_oct=-2;o2_level=55;o2_unison=3;o2_detune=12;sub_level=30;sub_mode=-1 Square;f1_type=Ladder;f1_cutoff=380;f1_reso=20;f1_drive=60;f1_key=40;f1_env=60;fenv_attack=400;fenv_decay=1500;fenv_sustain=60;amp_attack=80;drift=20;tape_drive=40")
        .range(12, 84, 6).env(120.0, 300.0, 1.0, 1200.0).layers(2).vel(0.5, 0.8).stereo().info("Brass heavy enough to crack stone"),
    st("war_drums", "WAR DRUMS", HEAVY, S,
       "o1_wave=Sine;o1_oct=-2;o1_level=100;o2_wave=Triangle;o2_oct=-1;o2_level=20;noise_level=45;noise_color=30;f1_cutoff=600;f1_reso=25;f1_drive=50;f1_env=45;fenv_attack=0.5;fenv_decay=100;fenv_sustain=0;env3_attack=0.5;env3_decay=120;env3_sustain=0;m1_src=Env 3;m1_dst=Pitch;m1_amount=40;amp_decay=2500;amp_curve=65;tape_drive=50", 2.2)
        .range(24, 72, 12).layers(3).env(0.5, 100.0, 1.0, 900.0).info("Massed drums of an army on the march"),
    h("iron_drone", "IRON DRONE", HEAVY, S,
      "o1_wave=Metal;o1_shape=50;o1_oct=-1;o1_level=55;o2_wave=Saw;o2_oct=-2;o2_level=60;o2_unison=3;o2_detune=15;sub_level=40;f1_type=Ladder;f1_cutoff=600;f1_reso=25;f1_drive=70;lfo1_shape=Smooth;lfo1_rate=0.5;m1_src=LFO 1;m1_dst=Shape 1;m1_amount=20;drift=25;tape_drive=40")
        .range(12, 72, 6).env(1500.0, 300.0, 1.0, 5000.0).stereo().info("A drone of iron and distortion"),
    h("black_mass", "BLACK MASS", HEAVY, E,
      "choir=100;choir_type=Monks;choir_oct=-1;brass=50;brass_oct=-1;brass_tone=20;strings=40;str_oct=-1;str_tone=20;darkness=50;drive=20")
        .range(24, 84, 6).env(800.0, 300.0, 1.0, 3500.0).stereo().info("Choir, brass and strings at the black altar"),
    st("funeral_bell", "FUNERAL BELL", HEAVY, S,
       "o1_wave=Metal;o1_shape=10;o1_oct=-2;o1_level=70;o2_wave=Metal;o2_shape=10;o2_oct=-1;o2_fine=-12;o2_level=50;o3_wave=Sine;o3_oct=-2;o3_level=40;f1_cutoff=3000;f1_key=30;amp_decay=12000;amp_curve=75;tape_drive=30", 7.0)
        .range(24, 72, 6).layers(1).env(0.5, 100.0, 1.0, 5000.0).info("One huge bell, and the silence after"),
    h("tar_pit", "TAR PIT", HEAVY, S,
      "o1_wave=Saw;o1_oct=-2;o1_level=60;o1_unison=2;o1_detune=30;sub_level=60;sub_mode=-1 Square;o2_wave=Drone;o2_shape=90;o2_oct=-1;o2_level=35;f1_type=Ladder;f1_cutoff=300;f1_reso=40;f1_drive=70;drift=40;tape_drive=40")
        .range(12, 72, 6).env(2500.0, 300.0, 1.0, 5000.0).info("Thick, black and sinking"),
    h("leviathan", "LEVIATHAN", HEAVY, S,
      "o1_wave=Sine;o1_oct=-2;o1_level=70;o2_wave=Drone;o2_shape=60;o2_oct=-1;o2_level=55;fm_source=Osc 2;fm_amount=30;f1_cutoff=900;f1_drive=50;drift=20")
        .range(12, 72, 6).env(1800.0, 300.0, 1.0, 5000.0).info("Something vast moving under the sea"),
    h("burning_drone", "BURNING DRONE", HEAVY, S,
      "o1_wave=Saw;o1_oct=-1;o1_level=70;o1_unison=5;o1_detune=20;f1_type=Ladder;f1_cutoff=900;f1_drive=100;f2_type=Low;f2_cutoff=2500;tape_drive=80;drift=20")
        .range(12, 84, 6).env(800.0, 300.0, 1.0, 3000.0).stereo().info("A distorted drone set on fire"),
    h("abyss_bass", "ABYSS BASS", HEAVY, S,
      "o1_wave=Saw;o1_oct=-2;o1_level=60;o2_wave=Square;o2_oct=-2;o2_level=50;sub_level=50;sub_mode=-2 Sine;f1_type=Ladder;f1_cutoff=300;f1_reso=20;f1_drive=40;f1_env=40;fenv_attack=1;fenv_decay=600;fenv_sustain=30;amp_attack=3")
        .range(12, 60, 6).env(4.0, 600.0, 0.85, 400.0).layers(2).vel(0.5, 0.8).info("A bass from the bottom of the world"),
    h("black_monolith", "BLACK MONOLITH", HEAVY, S,
      "o1_wave=Drone;o1_shape=80;o1_oct=-1;o1_level=70;o1_unison=3;o1_detune=20;o2_wave=Drone;o2_shape=20;o2_oct=-2;o2_level=60;o3_wave=Organ;o3_shape=30;o3_semi=7;o3_level=30;f1_type=Ladder;f1_cutoff=500;f1_reso=30;f1_drive=50;f1_key=20;drift=45;spread=80;tape_drive=40")
        .range(12, 72, 6).env(5000.0, 300.0, 1.0, 12000.0).stereo().info("A black stone that hums a fifth"),
    h("doom_sub", "DOOM SUB", HEAVY, S,
      "o1_wave=Sine;o1_shape=15;o1_oct=-1;o1_level=80;o2_wave=Saw;o2_oct=-1;o2_level=30;sub_level=60;sub_mode=-2 Sine;f1_type=Ladder;f1_cutoff=380;f1_reso=20;f1_drive=45;f1_env=25;fenv_attack=1;fenv_decay=600;fenv_sustain=20;tape_drive=40")
        .range(12, 60, 6).env(3.0, 1000.0, 0.85, 600.0).mono().info("A sub bass to shake the crypt"),
    h("hell_choir", "HELL CHOIR", HEAVY, S,
      "o1_wave=Throat;o1_shape=70;o1_oct=-1;o1_level=70;o1_unison=5;o1_detune=25;o2_wave=Choir;o2_shape=30;o2_oct=-2;o2_level=45;f1_type=Formant;f1_cutoff=700;f1_reso=50;vowel=10;f1_drive=40;drift=30;spread=80")
        .range(24, 84, 6).env(900.0, 300.0, 1.0, 3000.0).stereo().info("Throats and choirs from below"),
    h("grave_strings", "GRAVE STRINGS", HEAVY, E,
      "strings=100;str_oct=-2;section=Oct Down;str_tone=10;drive=40;darkness=45;bow=35")
        .range(12, 72, 6).env(500.0, 300.0, 1.0, 2500.0).stereo().info("Basses dug up from the grave, driven"),
    h("titan_horns", "TITAN HORNS", HEAVY, E,
      "brass=100;brass_oct=-2;brass_tone=60;choir=30;choir_type=Male;choir_oct=-2;drive=50;darkness=30")
        .range(12, 72, 6).env(300.0, 300.0, 1.0, 2000.0).stereo().info("Horns of titans and their voices"),
    h("cursed_pipes", "CURSED PIPES", HEAVY, S,
      "o1_wave=Plenum;o1_shape=40;o1_oct=-1;o1_level=65;o2_wave=Organ;o2_shape=60;o2_oct=-2;o2_level=50;f1_type=Comb;f1_cutoff=200;f1_reso=60;f1_key=100;f2_type=Low;f2_cutoff=3000;f1_drive=30;drift=30")
        .range(12, 84, 6).env(300.0, 300.0, 1.0, 2500.0).info("An organ possessed, ringing in combs"),
];

/// The voice names for the Voice parameter: the factory voices, then the
/// part's own sample (`USER_SAMPLE`).
pub const VOICE_NAMES: [&str; COUNT + 1] = {
    let mut a = [""; COUNT + 1];
    let mut i = 0;
    while i < COUNT {
        a[i] = VOICES[i].name;
        i += 1;
    }
    a[COUNT] = "USER SAMPLE";
    a
};

/// The Voice value that plays the part's own sample.
pub const USER_SAMPLE: usize = COUNT;

/// The track name for a part that plays voice `v` (NIRUDAW's PART
/// OUTPUTS): its job in a dungeon synth piece, in the words the DUNGEON
/// SYNTH and DUNGEON WINTER strip kits know (ORGAN, CHOIR, STRINGS, BRASS,
/// FLUTE, HARP, DRONE, WAR DRUMS, ATMOS ...). None: the part's own sample
/// or no such voice.
pub fn role_name(v: usize) -> Option<&'static str> {
    let d = VOICES.get(v)?;
    let has = |w: &str| d.name.split(' ').any(|x| x == w);
    Some(match d.cat {
        ORGAN => "ORGAN",
        CHOIR => "CHOIR",
        STRINGS => "STRINGS",
        BRASS => "BRASS",
        WINDS => "FLUTE",
        PLUCKED if has("HARPSICHORD") || has("CLAVICHORD") => "HARPSICHORD",
        PLUCKED => "HARP",
        KEYS => "KEYS",
        BELLS => "BELLS",
        DRUMS if d.key == "timpani" => "TIMPANI",
        DRUMS => "WAR DRUMS",
        PADS if has("DRONE") => "DRONE",
        PADS => "PAD",
        ATMOS => "ATMOS",
        _ => match d.key {
            "abyss_organ" | "cursed_pipes" => "ORGAN",
            "sub_choir" | "black_mass" | "hell_choir" => "CHOIR",
            "doom_brass" | "titan_horns" => "BRASS",
            "war_drums" => "WAR DRUMS",
            "funeral_bell" => "BELLS",
            "grave_strings" => "STRINGS",
            "abyss_bass" | "doom_sub" => "BASS",
            _ => "DRONE",
        },
    })
}

/// The Layer parameter's names: Off, then the voices.
pub const LAYER_NAMES: [&str; COUNT + 2] = {
    let mut a = [""; COUNT + 2];
    a[0] = "OFF";
    let mut i = 0;
    while i <= COUNT {
        a[i + 1] = VOICE_NAMES[i];
        i += 1;
    }
    a
};
