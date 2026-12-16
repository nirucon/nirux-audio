//! The sources' voicings: a source, its variant and the four macros as
//! the shared engines' parameter values.
//!
//! Each engine reads its own table (`params::PARAMS`); a voicing starts
//! from the table's defaults, switches off the engine's own effects (the
//! track has its FX slots and the master its space) and sets the rows the
//! source needs. Rows that rebuild a voice's signal path (waves, unison,
//! filter types, instruments) follow only the variant, never a macro, so
//! a macro moving under a held note never steps the sound.
use super::Play;
use crate::params::*;
use niruaudio::engines::ambience as amb;
use niruaudio::engines::ensemble::params as ep;
use niruaudio::engines::keys::params as kp;
use niruaudio::engines::synth::params as sp;

fn defaults(v: &mut [f32], t: &[niruaudio::param::ParamInfo]) {
    for (i, p) in t.iter().enumerate() {
        v[i] = p.default;
    }
}

/// A darkness of 0.4 (the default) leaves `hz` where it is; each 10 %
/// more takes about a third of an octave off.
fn dark_hz(p: &Play, hz: f32, octs: f32) -> f32 {
    (hz * (-(p.darkness - 0.4) * octs).exp2()).clamp(40.0, 18000.0)
}

// Synth waves (`synth::params::WAVES`).
const SAW: f32 = 0.0;
const SINE: f32 = 3.0;
const TRI: f32 = 2.0;
const ORGAN: f32 = 4.0;
const DRONE: f32 = 7.0;
const THROAT: f32 = 8.0;
const ROSIN: f32 = 9.0;
const TAPE_VOX: f32 = 12.0;
const GLASS: f32 = 13.0;
const RADIO: f32 = 14.0;
const PLENUM: f32 = 15.0;
// Octave choices: index 3 is 0.
const OCT_M2: f32 = 1.0;
const OCT_M1: f32 = 2.0;
const OCT_0: f32 = 3.0;
// Filter types.
const F_LADDER: f32 = 1.0;
const F_LOW: f32 = 2.0;
// Mod sources and destinations.
const M_LFO1: f32 = 1.0;
const M_LFO2: f32 = 2.0;
const D_SHAPE1: f32 = 5.0;
const D_FM: f32 = 8.0;
const D_LEVEL1: f32 = 9.0;
const D_CUTOFF: f32 = 13.0;
const D_AMP: f32 = 20.0;
const D_PAN: f32 = 19.0;

fn osc(v: &mut [f32], o: usize, wave: f32, oct: f32, level: f32, unison: f32, detune: f32) {
    let b = o * sp::OSC_STRIDE;
    v[sp::O1_WAVE + b] = wave;
    v[sp::O1_OCT + b] = oct;
    v[sp::O1_LEVEL + b] = level;
    v[sp::O1_UNISON + b] = unison;
    v[sp::O1_DETUNE + b] = detune;
}

fn slot(v: &mut [f32], m: usize, src: f32, dst: f32, amount: f32) {
    let b = m * sp::MOD_STRIDE;
    v[sp::M1_SRC + b] = src;
    v[sp::M1_DST + b] = dst;
    v[sp::M1_AMOUNT + b] = amount.clamp(-100.0, 100.0);
}

/// Abyss and Wavetable on the synth.
pub fn synth(v: &mut [f32], p: &Play) {
    defaults(v, &sp::PARAMS);
    let (m, t) = (p.motion, p.texture);
    let ring = p.ring();
    // The track's FX and the master do the space.
    v[sp::LIMITER] = 0.0;
    v[sp::CHORUS_MIX] = 0.0;
    v[sp::DELAY_MIX] = 0.0;
    v[sp::REVERB_MIX] = 0.0;
    v[sp::TAPE_DRIVE] = 0.0;
    v[sp::TAPE_AGE] = 0.0;
    v[sp::TAPE_WOW] = 0.0;
    v[sp::ARP_MODE] = 0.0;
    v[sp::SW_ON] = 0.0;
    v[sp::HOLD] = 0.0;
    v[sp::BEND_RANGE] = 6.0; // 24 semitones: the bend and the fine tune
    v[sp::VELOCITY] = 100.0;
    v[sp::OUTPUT] = 0.0;
    // Voices, glide, legato.
    let poly = p.poly.max(1);
    v[sp::VOICE_MODE] = if poly == 1 {
        if p.legato {
            2.0
        } else {
            1.0
        }
    } else {
        0.0
    };
    v[sp::VOICES] = match poly {
        0..=2 => 0.0,
        3..=4 => 1.0,
        5..=6 => 2.0,
        7..=8 => 3.0,
        9..=12 => 4.0,
        _ => 5.0,
    };
    v[sp::GLIDE] = (p.glide * 1000.0).clamp(0.0, 5000.0);
    // The envelope.
    v[sp::AMP_ATTACK] = (p.attack * 1000.0).clamp(0.5, 60000.0);
    v[sp::AMP_DECAY] = (p.decay * ring * 1000.0).clamp(1.0, 120000.0);
    v[sp::AMP_SUSTAIN] = (p.sustain * 100.0).clamp(0.0, 100.0);
    v[sp::AMP_RELEASE] = (p.release * ring * 1000.0).clamp(1.0, 120000.0);
    v[sp::AMP_CURVE] = 60.0;
    // Slow drift and the first LFO for everything that moves.
    v[sp::DRIFT] = 10.0 + 45.0 * m;
    v[sp::SPREAD] = 60.0;
    v[sp::LFO1_RATE] = 0.05 + 0.45 * m * m;
    v[sp::LFO1_MODE] = 0.0;
    v[sp::LFO2_RATE] = 0.11 + 0.9 * m;
    v[sp::LFO2_SHAPE] = 5.0; // smooth random
    v[sp::F1_TYPE] = F_LADDER;
    v[sp::F1_KEY] = 40.0;
    v[sp::F1_ENV] = 12.0;
    v[sp::F1_RESO] = 12.0;
    v[sp::F1_DRIVE] = 8.0 + 35.0 * t;
    v[sp::FENV_ATTACK] = (p.attack * 1500.0).clamp(0.5, 60000.0);
    v[sp::FENV_DECAY] = (1500.0 * ring).clamp(1.0, 120000.0);
    v[sp::FENV_SUSTAIN] = 40.0;
    v[sp::FENV_RELEASE] = (p.release * ring * 1000.0).clamp(1.0, 120000.0);
    v[sp::NOISE_COLOR] = 15.0;
    let var = p.variant.min(5);
    if p.source == SRC_WAVETABLE {
        let w = [THROAT, ROSIN, PLENUM, GLASS, RADIO, TAPE_VOX][var];
        osc(v, 0, w, OCT_0, 72.0, 1.0, 12.0);
        osc(v, 1, w, OCT_M1, 38.0, 0.0, 0.0);
        v[sp::O2_FINE] = -7.0;
        v[sp::O1_SHAPE] = 15.0 + 55.0 * t;
        v[sp::O2_SHAPE] = 40.0 + 30.0 * t;
        v[sp::F1_CUTOFF] = dark_hz(p, 2600.0, 3.2);
        v[sp::F1_KEY] = 55.0;
        v[sp::NOISE_LEVEL] = 3.0 * t;
        slot(v, 0, M_LFO1, D_SHAPE1, 12.0 + 40.0 * m);
        slot(v, 1, M_LFO2, D_CUTOFF, 6.0 + 18.0 * m);
        match var {
            // Rosin: the bow's grit wants a little more air.
            1 => v[sp::F1_CUTOFF] = dark_hz(p, 3200.0, 3.2),
            // Glass: a sine an octave down under the shimmer.
            3 => {
                osc(v, 2, SINE, OCT_M1, 30.0, 0.0, 0.0);
                v[sp::F1_TYPE] = F_LOW;
                v[sp::F1_RESO] = 6.0;
            }
            // Radio: band-limited, a slow pan as it fades.
            4 => {
                slot(v, 2, M_LFO2, D_PAN, 15.0 + 25.0 * m);
                v[sp::F1_RESO] = 25.0;
            }
            // Tape Voice: drift and a slow level swell.
            5 => {
                v[sp::DRIFT] = 25.0 + 45.0 * m;
                slot(v, 2, M_LFO2, D_AMP, 6.0 + 14.0 * m);
            }
            _ => {}
        }
        return;
    }
    // Abyss: deep, detuned, slow.
    v[sp::NOISE_LEVEL] = 2.0 + 12.0 * t;
    match var {
        // Fathom: a drone table over a sine two octaves down.
        0 => {
            osc(v, 0, DRONE, OCT_M1, 72.0, 2.0, 22.0);
            osc(v, 1, SINE, OCT_M2, 50.0, 0.0, 0.0);
            v[sp::F1_CUTOFF] = dark_hz(p, 1300.0, 3.0);
            slot(v, 0, M_LFO1, D_CUTOFF, 12.0 + 30.0 * m);
        }
        // Slow FM: a sine whose overtones grow and fall slowly.
        1 => {
            osc(v, 0, SINE, OCT_M1, 78.0, 0.0, 0.0);
            osc(v, 1, SINE, OCT_0, 0.0, 0.0, 0.0);
            osc(v, 2, TRI, OCT_M2, 35.0, 0.0, 0.0);
            v[sp::O2_SEMI] = 7.0;
            v[sp::FM_SOURCE] = 0.0;
            v[sp::FM_AMOUNT] = 10.0 + 25.0 * t;
            v[sp::F1_TYPE] = F_LOW;
            v[sp::F1_RESO] = 5.0;
            v[sp::F1_CUTOFF] = dark_hz(p, 2200.0, 3.0);
            slot(v, 0, M_LFO1, D_FM, 18.0 + 40.0 * m);
        }
        // Sub Drone: organ ranks over a strong sub two octaves down.
        2 => {
            osc(v, 0, ORGAN, OCT_M1, 38.0, 0.0, 0.0);
            osc(v, 1, DRONE, OCT_M2, 30.0, 0.0, 0.0);
            v[sp::SUB_LEVEL] = 85.0;
            v[sp::SUB_MODE] = 1.0;
            v[sp::F1_CUTOFF] = dark_hz(p, 900.0, 3.0);
            slot(v, 0, M_LFO1, D_LEVEL1, 10.0 + 25.0 * m);
        }
        // Leviathan: a wide saw stack and a throat, resonant and driven.
        3 => {
            osc(v, 0, SAW, OCT_M2, 55.0, 3.0, 32.0);
            osc(v, 1, THROAT, OCT_M1, 48.0, 0.0, 0.0);
            v[sp::F1_CUTOFF] = dark_hz(p, 650.0, 3.0);
            v[sp::F1_RESO] = 32.0;
            v[sp::F1_DRIVE] = 25.0 + 40.0 * t;
            v[sp::F1_ENV] = 20.0;
            slot(v, 0, M_LFO1, D_CUTOFF, 15.0 + 30.0 * m);
        }
        // Pressure: a plenum over a drone that throbs slowly.
        4 => {
            osc(v, 0, PLENUM, OCT_M1, 68.0, 0.0, 0.0);
            osc(v, 1, DRONE, OCT_M2, 50.0, 0.0, 0.0);
            v[sp::F1_CUTOFF] = dark_hz(p, 1000.0, 3.0);
            v[sp::LFO2_SHAPE] = 0.0;
            v[sp::LFO2_RATE] = 0.35 + 1.1 * m;
            slot(v, 0, M_LFO2, D_AMP, 10.0 + 22.0 * m);
            slot(v, 1, M_LFO1, D_CUTOFF, 8.0 + 20.0 * m);
        }
        // Black Glass: glass tables an octave apart over a deep sine.
        _ => {
            osc(v, 0, GLASS, OCT_0, 58.0, 0.0, 0.0);
            osc(v, 1, GLASS, OCT_M1, 48.0, 0.0, 0.0);
            osc(v, 2, SINE, OCT_M2, 30.0, 0.0, 0.0);
            v[sp::O2_FINE] = 7.0;
            v[sp::F1_TYPE] = F_LOW;
            v[sp::F1_RESO] = 8.0;
            v[sp::F1_CUTOFF] = dark_hz(p, 2400.0, 3.0);
            slot(v, 0, M_LFO1, D_SHAPE1, 25.0 + 40.0 * m);
        }
    }
}

/// Choir, Strings and Muted Brass on the dry ensemble.
pub fn ensemble(v: &mut [f32], p: &Play) {
    defaults(v, &ep::PARAMS);
    let (d, m, t) = (p.darkness, p.motion, p.texture);
    let ring = p.ring();
    v[ep::MODE] = if p.poly <= 1 { 1.0 } else { 0.0 };
    v[ep::GLIDE] = (p.glide * 1000.0).clamp(0.0, 3000.0);
    v[ep::HOLD] = 0.0;
    v[ep::CHORD] = 0.0;
    v[ep::ATTACK] = (p.attack * 1000.0).clamp(5.0, 20000.0);
    v[ep::RELEASE] = (p.release * ring * 1000.0).clamp(20.0, 30000.0);
    v[ep::VELOCITY] = 100.0;
    v[ep::DYNAMICS] = 55.0;
    v[ep::WHEEL] = 0.0;
    // Four per note keeps eight notes affordable.
    v[ep::ENSEMBLE] = 3.0;
    v[ep::SPREAD] = 25.0 + 30.0 * m;
    v[ep::SCATTER] = 20.0 + 35.0 * m;
    v[ep::VIBRATO] = 10.0 + 35.0 * m;
    v[ep::VIB_RATE] = 4.2 + 1.2 * m;
    v[ep::MOTION] = 15.0 + 75.0 * m;
    v[ep::CHOIR] = 0.0;
    v[ep::STRINGS] = 0.0;
    v[ep::BRASS] = 0.0;
    v[ep::TEXTURE] = 0.0;
    v[ep::SPACE] = 0.0;
    v[ep::DRIVE] = 0.0;
    v[ep::AGE] = 0.0;
    v[ep::OUTPUT] = 0.0;
    v[ep::WIDTH] = 110.0;
    v[ep::DARKNESS] = (5.0 + 75.0 * d).min(95.0);
    let var = p.variant.min(5);
    match p.source {
        SRC_CHOIR => {
            v[ep::CHOIR] = 100.0;
            v[ep::BREATH] = 8.0 + 45.0 * t;
            // Darker: towards OO.
            v[ep::VOWEL] = (45.0 - 45.0 * d + 20.0 * m).clamp(0.0, 100.0);
            match var {
                // Low Monks: monks an octave down.
                0 => {
                    v[ep::CHOIR_TYPE] = 3.0;
                    v[ep::CHOIR_OCT] = 1.0;
                }
                // Dark Vowels: men, the vowel wandering with Motion.
                1 => {
                    v[ep::CHOIR_TYPE] = 0.0;
                    v[ep::VOWEL] = (30.0 - 25.0 * d + 50.0 * m).clamp(0.0, 100.0);
                    v[ep::MOTION] = 30.0 + 70.0 * m;
                }
                // Ghost Choir.
                2 => v[ep::CHOIR_TYPE] = 4.0,
                // Throat: the undertone an octave down.
                3 => {
                    v[ep::CHOIR_TYPE] = 3.0;
                    v[ep::THROAT] = 70.0 + 20.0 * t;
                }
                // Dirge: a mixed choir, slow and close.
                4 => {
                    v[ep::CHOIR_TYPE] = 2.0;
                    v[ep::CLUSTER] = 10.0 + 20.0 * m;
                    v[ep::VIBRATO] = 6.0 + 20.0 * m;
                }
                // Whisper: women, mostly breath.
                _ => {
                    v[ep::CHOIR_TYPE] = 1.0;
                    v[ep::BREATH] = 55.0 + 40.0 * t;
                    v[ep::VIBRATO] = 5.0 + 15.0 * m;
                }
            }
        }
        SRC_STRINGS => {
            v[ep::STRINGS] = 100.0;
            v[ep::BOW] = 10.0 + 50.0 * t;
            v[ep::STR_TONE] = (55.0 - 50.0 * d).clamp(0.0, 100.0);
            match var {
                // Low Section: an octave down.
                0 => v[ep::STR_OCT] = 1.0,
                // Cello: a small section an octave down.
                1 => {
                    v[ep::STR_OCT] = 1.0;
                    v[ep::ENSEMBLE] = 1.0;
                }
                // Cello Solo: one player, more vibrato.
                2 => {
                    v[ep::STR_OCT] = 1.0;
                    v[ep::ENSEMBLE] = 0.0;
                    v[ep::VIBRATO] = 25.0 + 40.0 * m;
                }
                // Tremolo.
                3 => v[ep::ARTIC] = 2.0,
                // Sul Pont: glassy, near the bridge.
                4 => v[ep::PONTI] = 55.0 + 30.0 * t,
                // Dark Divisi: octaves down added, dark tone.
                _ => {
                    v[ep::SECTION] = 1.0;
                    v[ep::STR_TONE] = (35.0 - 35.0 * d).clamp(0.0, 100.0);
                }
            }
        }
        _ => {
            v[ep::BRASS] = 100.0;
            v[ep::BRASS_TONE] = (40.0 - 35.0 * d + 15.0 * t).clamp(0.0, 100.0);
            v[ep::BRASS_OCT] = 1.0;
            v[ep::BREATH] = 10.0 + 30.0 * t;
            match var {
                // Harmon: thin, nasal, close.
                0 => {
                    v[ep::BRASS_OCT] = 2.0;
                    v[ep::BRASS_TONE] = (30.0 - 20.0 * d + 15.0 * t).clamp(0.0, 100.0);
                    v[ep::ENSEMBLE] = 0.0;
                }
                // Muted Horns.
                1 => v[ep::BRASS_TONE] = (25.0 - 20.0 * d).clamp(0.0, 100.0),
                // Low Trombone: an octave lower still.
                2 => v[ep::BRASS_OCT] = 0.0,
                // Distant: dark and soft.
                3 => {
                    v[ep::BRASS_TONE] = (15.0 - 10.0 * d).clamp(0.0, 100.0);
                    v[ep::DARKNESS] = (40.0 + 50.0 * d).min(95.0);
                }
                // Tuba Choir: the lowest, a wider section.
                4 => {
                    v[ep::BRASS_OCT] = 0.0;
                    v[ep::ENSEMBLE] = 4.0;
                }
                // Swell: three times the attack.
                _ => v[ep::ATTACK] = (p.attack * 3000.0).clamp(60.0, 20000.0),
            }
        }
    }
}

/// Felt Piano and Vibraphone on the keys (modelled instruments only: the
/// sampled grand is never chosen, so no sample set loads).
pub fn keys(v: &mut [f32], p: &Play) {
    defaults(v, &kp::PARAMS);
    let (d, m, l, t) = (p.darkness, p.motion, p.length, p.texture);
    v[kp::POLYPHONY] = 1.0; // 16
    v[kp::TUNE] = (440.0 * (p.tune / 1200.0).exp2()).clamp(415.0, 466.0);
    v[kp::BEND_RANGE] = 6.0; // 12
    v[kp::DYNAMICS] = 60.0;
    v[kp::OUTPUT] = 0.0;
    v[kp::WIDTH] = 60.0;
    v[kp::DRIVE] = 0.0;
    v[kp::ROTARY] = 0.0;
    v[kp::TAPE_AGE] = 0.0;
    v[kp::TAPE_WOW] = 0.0;
    v[kp::TAPE_LIMIT] = 0.0;
    v[kp::TREM_MODE] = 0.0;
    v[kp::TREM_SYNC] = 0.0;
    v[kp::RELEASE_NOISE] = 10.0 + 50.0 * t;
    v[kp::DECAY] = (25.0 + 75.0 * l).min(100.0);
    let var = p.variant.min(5);
    if p.source == SRC_VIBES {
        // Bars: the tine EP with a slow motor and a long ring.
        v[kp::INSTRUMENT] = kp::TINE as f32;
        v[kp::TONE] = (-10.0 - 60.0 * d).clamp(-100.0, 100.0);
        v[kp::BARK] = 0.0;
        v[kp::BELL] = 45.0 + 20.0 * t;
        v[kp::HAMMER] = 30.0 + 20.0 * t;
        v[kp::DECAY] = (45.0 + 55.0 * l).min(100.0);
        v[kp::TREM_MODE] = 1.0;
        v[kp::TREM_RATE] = 1.5 + 3.5 * m;
        v[kp::TREM_DEPTH] = 25.0 + 30.0 * m;
        match var {
            // Slow Motor: slower and deeper.
            1 => {
                v[kp::TREM_RATE] = 0.6 + 1.6 * m;
                v[kp::TREM_DEPTH] = 45.0 + 30.0 * m;
            }
            // Soft Tines: soft mallets, no motor.
            2 => {
                v[kp::TREM_MODE] = 0.0;
                v[kp::BELL] = 15.0 + 20.0 * t;
                v[kp::HAMMER] = 10.0 + 15.0 * t;
            }
            // Dark Bars.
            3 => {
                v[kp::TONE] = (-45.0 - 50.0 * d).clamp(-100.0, 100.0);
                v[kp::BELL] = 20.0 + 15.0 * t;
            }
            // Glass Bars: a clear bell over a slow pan.
            4 => {
                v[kp::TONE] = (15.0 - 50.0 * d).clamp(-100.0, 100.0);
                v[kp::BELL] = 80.0 + 20.0 * t;
                v[kp::TREM_MODE] = 2.0;
                v[kp::TREM_RATE] = 0.5 + 1.5 * m;
            }
            // Still: no motor, the longest ring.
            5 => {
                v[kp::TREM_MODE] = 0.0;
                v[kp::DECAY] = (70.0 + 30.0 * l).min(100.0);
            }
            _ => {}
        }
        return;
    }
    // Felt pianos.
    v[kp::TONE] = (-20.0 - 60.0 * d).clamp(-100.0, 100.0);
    v[kp::HAMMER] = (35.0 - 25.0 * d + 20.0 * t).clamp(0.0, 100.0);
    v[kp::FELT] = 70.0;
    v[kp::UNISON] = 30.0 + 40.0 * m;
    v[kp::RESONANCE] = 50.0;
    match var {
        // Felt Grand.
        0 => v[kp::INSTRUMENT] = kp::GRAND as f32,
        // Felt Upright.
        1 => v[kp::INSTRUMENT] = kp::UPRIGHT as f32,
        // Night Felt: thick felt, dark.
        2 => {
            v[kp::INSTRUMENT] = kp::GRAND as f32;
            v[kp::FELT] = 90.0;
            v[kp::TONE] = (-40.0 - 55.0 * d).clamp(-100.0, 100.0);
        }
        // Muffled: an upright with all the felt down.
        3 => {
            v[kp::INSTRUMENT] = kp::UPRIGHT as f32;
            v[kp::FELT] = 100.0;
            v[kp::TONE] = (-55.0 - 45.0 * d).clamp(-100.0, 100.0);
            v[kp::DECAY] = (15.0 + 60.0 * l).min(100.0);
        }
        // Distant: narrow and dark, soft hammers.
        4 => {
            v[kp::INSTRUMENT] = kp::GRAND as f32;
            v[kp::FELT] = 60.0;
            v[kp::WIDTH] = 30.0;
            v[kp::HAMMER] = (20.0 - 15.0 * d).clamp(0.0, 100.0);
            v[kp::TONE] = (-45.0 - 50.0 * d).clamp(-100.0, 100.0);
        }
        // Worn: an old upright, detuned, on wobbling tape.
        _ => {
            v[kp::INSTRUMENT] = kp::UPRIGHT as f32;
            v[kp::FELT] = 50.0;
            v[kp::UNISON] = 65.0 + 30.0 * m;
            v[kp::STRETCH] = 70.0;
            v[kp::TAPE_WOW] = 12.0 + 35.0 * m;
        }
    }
}

/// Atmosphere on the ambience layers: (kind, character, motion, attack,
/// release).
pub fn ambience(p: &Play) -> (usize, f32, f32, f32, f32) {
    let kind = match p.variant.min(5) {
        0 => amb::IRON_WIND,
        1 => amb::TIN_RAIN,
        2 => amb::SHORTWAVE,
        3 => amb::DEEP_EARTH,
        4 => amb::FAR_ENGINE,
        _ => amb::CAVE_DRIP,
    };
    // Texture is the layer's character (Rain on Glass keeps its rings
    // short and soft), darkness holds it back.
    let mut chr = (0.15 + 0.7 * p.texture) * (1.0 - 0.45 * p.darkness);
    if kind == amb::TIN_RAIN {
        chr *= 0.45;
    }
    (
        kind,
        chr.clamp(0.0, 1.0),
        p.motion.clamp(0.0, 1.0),
        p.attack.max(0.005),
        (p.release * p.ring()).max(0.02),
    )
}

/// The low-pass after the ambience: musical, never harsh.
pub fn amb_tone(p: &Play) -> f32 {
    let base = match p.variant.min(5) {
        1 => 4500.0,
        2 => 3800.0,
        _ => 7000.0,
    };
    dark_hz(p, base, 3.0)
}

/// Tape Loop's darkness filter: none at 0 (a bounce plays as recorded).
pub fn tape_tone(p: &Play) -> f32 {
    if p.darkness <= 0.001 {
        20000.0
    } else {
        (16000.0 * (-p.darkness * 5.0).exp2()).max(200.0)
    }
}
