//! A SoundFont 2 reader: the presets, and one preset's zones with their
//! samples (16-bit), key and velocity ranges, root keys, tuning, loops,
//! pan and attenuation. Enough to play a SoundFont as a ROMpler voice:
//! modulators and the SoundFont envelopes are left out (the part's TVA and
//! TVF play it).
use std::collections::HashMap;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Preset {
    pub name: String,
    pub bank: u16,
    pub program: u16,
    bag: u16,
}

#[derive(Clone, Debug, Default)]
pub struct SampleHeader {
    pub name: String,
    pub start: u32,
    pub end: u32,
    pub loop_start: u32,
    pub loop_end: u32,
    pub rate: u32,
    pub pitch: u8,
    pub correction: i8,
    pub link: u16,
    pub kind: u16,
}

/// One playable zone of a preset.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Zone {
    pub lo: u8,
    pub hi: u8,
    pub vel_lo: u8,
    pub vel_hi: u8,
    pub sample: usize,
    /// The root key with the tuning (cents as fractions).
    pub root: f32,
    pub looped: bool,
    /// Frames from the sample's own start.
    pub start: i64,
    pub end: i64,
    pub loop_start: i64,
    pub loop_end: i64,
    /// Attenuation in dB (positive: quieter).
    pub atten_db: f32,
    /// -1..1.
    pub pan: f32,
}

pub struct SoundFont {
    pub presets: Vec<Preset>,
    pub samples: Vec<SampleHeader>,
    /// 16-bit frames of every sample.
    pub pcm: Vec<i16>,
    pbag: Vec<(u16, u16)>,
    pgen: Vec<(u16, u16)>,
    inst: Vec<(String, u16)>,
    ibag: Vec<(u16, u16)>,
    igen: Vec<(u16, u16)>,
}

fn u16le(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}
fn u32le(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}
fn name(b: &[u8]) -> String {
    let end = b.iter().position(|c| *c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).trim().to_string()
}

/// The sub-chunks of a RIFF list body: (id, data).
fn chunks(b: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut out = Vec::new();
    let mut at = 0usize;
    while at + 8 <= b.len() {
        let id = [b[at], b[at + 1], b[at + 2], b[at + 3]];
        let len = u32le(b, at + 4) as usize;
        let start = at + 8;
        let end = (start + len).min(b.len());
        out.push((id, &b[start..end]));
        at = start + len + (len & 1);
    }
    out
}

// Generator numbers.
const START_OFS: u16 = 0;
const END_OFS: u16 = 1;
const STARTLOOP_OFS: u16 = 2;
const ENDLOOP_OFS: u16 = 3;
const START_COARSE: u16 = 4;
const END_COARSE: u16 = 12;
const PAN: u16 = 17;
const INSTRUMENT: u16 = 41;
const KEY_RANGE: u16 = 43;
const VEL_RANGE: u16 = 44;
const STARTLOOP_COARSE: u16 = 45;
const ATTEN: u16 = 48;
const ENDLOOP_COARSE: u16 = 50;
const COARSE_TUNE: u16 = 51;
const FINE_TUNE: u16 = 52;
const SAMPLE_ID: u16 = 53;
const SAMPLE_MODES: u16 = 54;
const ROOT_KEY: u16 = 58;

impl SoundFont {
    pub fn parse(b: &[u8]) -> Result<SoundFont, String> {
        if b.len() < 12 || &b[0..4] != b"RIFF" || &b[8..12] != b"sfbk" {
            return Err("not a SoundFont 2 file".into());
        }
        let mut pcm_bytes: &[u8] = &[];
        let mut pd: HashMap<[u8; 4], &[u8]> = HashMap::new();
        for (id, data) in chunks(&b[12..]) {
            if &id != b"LIST" || data.len() < 4 {
                continue;
            }
            let kind = &data[0..4];
            for (sid, sdata) in chunks(&data[4..]) {
                match kind {
                    b"sdta" if &sid == b"smpl" => pcm_bytes = sdata,
                    b"pdta" => {
                        pd.insert(sid, sdata);
                    }
                    _ => {}
                }
            }
        }
        let get = |k: &[u8; 4]| pd.get(k).copied().unwrap_or(&[]);
        let recs = |d: &[u8], size: usize| d.len() / size;
        let phdr = get(b"phdr");
        let mut presets = Vec::new();
        for i in 0..recs(phdr, 38) {
            let r = &phdr[i * 38..i * 38 + 38];
            presets.push(Preset {
                name: name(&r[0..20]),
                program: u16le(r, 20),
                bank: u16le(r, 22),
                bag: u16le(r, 24),
            });
        }
        let pairs = |d: &[u8]| -> Vec<(u16, u16)> {
            (0..recs(d, 4))
                .map(|i| (u16le(d, i * 4), u16le(d, i * 4 + 2)))
                .collect()
        };
        let pbag = pairs(get(b"pbag"));
        let pgen = pairs(get(b"pgen"));
        let ibag = pairs(get(b"ibag"));
        let igen = pairs(get(b"igen"));
        let instd = get(b"inst");
        let inst: Vec<(String, u16)> = (0..recs(instd, 22))
            .map(|i| {
                let r = &instd[i * 22..i * 22 + 22];
                (name(&r[0..20]), u16le(r, 20))
            })
            .collect();
        let shdr = get(b"shdr");
        let samples: Vec<SampleHeader> = (0..recs(shdr, 46))
            .map(|i| {
                let r = &shdr[i * 46..i * 46 + 46];
                SampleHeader {
                    name: name(&r[0..20]),
                    start: u32le(r, 20),
                    end: u32le(r, 24),
                    loop_start: u32le(r, 28),
                    loop_end: u32le(r, 32),
                    rate: u32le(r, 36),
                    pitch: r[40],
                    correction: r[41] as i8,
                    link: u16le(r, 42),
                    kind: u16le(r, 44),
                }
            })
            .collect();
        if presets.len() < 2 || samples.is_empty() || pcm_bytes.is_empty() {
            return Err("the SoundFont has no presets or samples".into());
        }
        let pcm: Vec<i16> = pcm_bytes
            .chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]))
            .collect();
        Ok(SoundFont {
            presets,
            samples,
            pcm,
            pbag,
            pgen,
            inst,
            ibag,
            igen,
        })
    }

    /// The real presets (the last record is the terminal "EOP"), sorted by
    /// bank and program: (index, preset).
    pub fn preset_list(&self) -> Vec<(usize, &Preset)> {
        let mut v: Vec<(usize, &Preset)> = self
            .presets
            .iter()
            .enumerate()
            .take(self.presets.len().saturating_sub(1))
            .collect();
        v.sort_by_key(|(_, p)| (p.bank, p.program));
        v
    }

    fn gens(bags: &[(u16, u16)], gens: &[(u16, u16)], from: u16, to: u16) -> Vec<Vec<(u16, u16)>> {
        (from..to)
            .filter_map(|b| {
                let a = bags.get(b as usize)?.0 as usize;
                let e = bags.get(b as usize + 1)?.0 as usize;
                Some(gens.get(a..e.min(gens.len()))?.to_vec())
            })
            .collect()
    }

    /// The zones preset `pi` plays.
    pub fn zones(&self, pi: usize) -> Vec<Zone> {
        let mut out = Vec::new();
        let (Some(p), Some(next)) = (self.presets.get(pi), self.presets.get(pi + 1)) else {
            return out;
        };
        let pzones = Self::gens(&self.pbag, &self.pgen, p.bag, next.bag);
        let mut pglobal: Vec<(u16, u16)> = Vec::new();
        for (zi, pz) in pzones.iter().enumerate() {
            let Some(inst_i) = pz.iter().find(|g| g.0 == INSTRUMENT).map(|g| g.1 as usize) else {
                if zi == 0 {
                    pglobal = pz.clone();
                }
                continue;
            };
            let pget = |op: u16| {
                pz.iter()
                    .find(|g| g.0 == op)
                    .or_else(|| pglobal.iter().find(|g| g.0 == op))
                    .map(|g| g.1)
            };
            let prange = |op: u16| pget(op).map(|v| ((v & 0xff) as u8, (v >> 8) as u8));
            let (pk_lo, pk_hi) = prange(KEY_RANGE).unwrap_or((0, 127));
            let (pv_lo, pv_hi) = prange(VEL_RANGE).unwrap_or((0, 127));
            let p_tune = pget(COARSE_TUNE).map(|v| v as i16 as f32).unwrap_or(0.0)
                + pget(FINE_TUNE)
                    .map(|v| v as i16 as f32 * 0.01)
                    .unwrap_or(0.0);
            let p_atten = pget(ATTEN).map(|v| v as i16 as f32 * 0.04).unwrap_or(0.0);
            let (Some(ins), Some(ins_next)) = (self.inst.get(inst_i), self.inst.get(inst_i + 1))
            else {
                continue;
            };
            let izones = Self::gens(&self.ibag, &self.igen, ins.1, ins_next.1);
            let mut iglobal: Vec<(u16, u16)> = Vec::new();
            for (zj, iz) in izones.iter().enumerate() {
                let Some(si) = iz.iter().find(|g| g.0 == SAMPLE_ID).map(|g| g.1 as usize) else {
                    if zj == 0 {
                        iglobal = iz.clone();
                    }
                    continue;
                };
                let Some(sh) = self.samples.get(si) else {
                    continue;
                };
                if sh.kind & 0x8000 != 0 {
                    // A ROM sample: not in this file.
                    continue;
                }
                let iget = |op: u16| {
                    iz.iter()
                        .find(|g| g.0 == op)
                        .or_else(|| iglobal.iter().find(|g| g.0 == op))
                        .map(|g| g.1)
                };
                let irange = |op: u16| iget(op).map(|v| ((v & 0xff) as u8, (v >> 8) as u8));
                let (k_lo, k_hi) = irange(KEY_RANGE).unwrap_or((0, 127));
                let (v_lo, v_hi) = irange(VEL_RANGE).unwrap_or((0, 127));
                let lo = k_lo.max(pk_lo);
                let hi = k_hi.min(pk_hi);
                let vlo = v_lo.max(pv_lo).max(1);
                let vhi = v_hi.min(pv_hi);
                if lo > hi || vlo > vhi {
                    continue;
                }
                let ofs = |fine: u16, coarse: u16| -> i64 {
                    iget(fine).map(|v| v as i16 as i64).unwrap_or(0)
                        + iget(coarse).map(|v| v as i16 as i64 * 32768).unwrap_or(0)
                };
                let root_key = iget(ROOT_KEY)
                    .map(|v| v as i16)
                    .filter(|v| (0..=127).contains(v))
                    .map(|v| v as f32)
                    .unwrap_or(sh.pitch.min(127) as f32);
                let tune = iget(COARSE_TUNE).map(|v| v as i16 as f32).unwrap_or(0.0)
                    + iget(FINE_TUNE)
                        .map(|v| v as i16 as f32 * 0.01)
                        .unwrap_or(0.0)
                    + p_tune
                    + sh.correction as f32 * 0.01;
                let modes = iget(SAMPLE_MODES).unwrap_or(0) & 3;
                let pan = iget(PAN).map(|v| v as i16 as f32 / 500.0).unwrap_or(0.0);
                let atten = iget(ATTEN).map(|v| v as i16 as f32 * 0.04).unwrap_or(0.0) + p_atten;
                out.push(Zone {
                    lo,
                    hi,
                    vel_lo: vlo,
                    vel_hi: vhi,
                    sample: si,
                    root: root_key - tune,
                    looped: modes == 1 || modes == 3,
                    start: ofs(START_OFS, START_COARSE),
                    end: ofs(END_OFS, END_COARSE),
                    loop_start: ofs(STARTLOOP_OFS, STARTLOOP_COARSE),
                    loop_end: ofs(ENDLOOP_OFS, ENDLOOP_COARSE),
                    atten_db: atten.max(0.0),
                    pan: pan.clamp(-1.0, 1.0),
                });
            }
        }
        out
    }
}

/// Write a small SoundFont (tests): one preset, one instrument, one
/// looped sample per `samples` entry (root key, frames).
#[cfg(test)]
pub fn write_test(samples: &[(u8, Vec<i16>)], rate: u32) -> Vec<u8> {
    fn ck(id: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut v = id.to_vec();
        v.extend_from_slice(&(data.len() as u32).to_le_bytes());
        v.extend_from_slice(data);
        if data.len() & 1 == 1 {
            v.push(0);
        }
        v
    }
    fn list(kind: &[u8; 4], parts: &[Vec<u8>]) -> Vec<u8> {
        let mut d = kind.to_vec();
        for p in parts {
            d.extend_from_slice(p);
        }
        ck(b"LIST", &d)
    }
    fn nm(s: &str) -> [u8; 20] {
        let mut a = [0u8; 20];
        for (i, c) in s.bytes().take(19).enumerate() {
            a[i] = c;
        }
        a
    }
    let mut smpl = Vec::new();
    let mut shdr = Vec::new();
    let mut at = 0u32;
    for (i, (root, frames)) in samples.iter().enumerate() {
        for s in frames {
            smpl.extend_from_slice(&s.to_le_bytes());
        }
        let n = frames.len() as u32;
        let mut r = nm(&format!("S{i}")).to_vec();
        for x in [at, at + n, at + n / 4, at + n - 8, rate] {
            r.extend_from_slice(&x.to_le_bytes());
        }
        r.push(*root);
        r.push(0);
        r.extend_from_slice(&0u16.to_le_bytes());
        r.extend_from_slice(&1u16.to_le_bytes());
        shdr.extend_from_slice(&r);
        // 46 zero frames between samples, as the format asks.
        smpl.extend(std::iter::repeat_n(0u8, 92));
        at += n + 46;
    }
    let mut eos = nm("EOS").to_vec();
    eos.extend(std::iter::repeat_n(0u8, 26));
    shdr.extend_from_slice(&eos);
    // Instrument zones: keyRange, sampleModes loop, sampleID.
    let mut igen = Vec::new();
    let mut ibag = Vec::new();
    let mut gi = 0u16;
    let n = samples.len();
    for (i, (root, _)) in samples.iter().enumerate() {
        ibag.extend_from_slice(&gi.to_le_bytes());
        ibag.extend_from_slice(&0u16.to_le_bytes());
        let lo = if i == 0 {
            0
        } else {
            (samples[i - 1].0 as u16 + *root as u16).div_ceil(2) as u8
        };
        let hi = if i + 1 == n {
            127
        } else {
            ((*root as u16 + samples[i + 1].0 as u16).div_ceil(2) - 1) as u8
        };
        for (op, amt) in [
            (KEY_RANGE, lo as u16 | (hi as u16) << 8),
            (SAMPLE_MODES, 1),
            (SAMPLE_ID, i as u16),
        ] {
            igen.extend_from_slice(&op.to_le_bytes());
            igen.extend_from_slice(&amt.to_le_bytes());
            gi += 1;
        }
    }
    ibag.extend_from_slice(&gi.to_le_bytes());
    ibag.extend_from_slice(&0u16.to_le_bytes());
    igen.extend_from_slice(&[0u8; 4]);
    let mut inst = nm("Inst").to_vec();
    inst.extend_from_slice(&0u16.to_le_bytes());
    inst.extend_from_slice(&nm("EOI"));
    inst.extend_from_slice(&(n as u16).to_le_bytes());
    let mut pgen = Vec::new();
    pgen.extend_from_slice(&INSTRUMENT.to_le_bytes());
    pgen.extend_from_slice(&0u16.to_le_bytes());
    pgen.extend_from_slice(&[0u8; 4]);
    let pbag: Vec<u8> = [0u16, 0, 1, 0]
        .iter()
        .flat_map(|x| x.to_le_bytes())
        .collect();
    let mut phdr = nm("Test Preset").to_vec();
    phdr.extend_from_slice(&0u16.to_le_bytes());
    phdr.extend_from_slice(&0u16.to_le_bytes());
    phdr.extend_from_slice(&0u16.to_le_bytes());
    phdr.extend_from_slice(&[0u8; 12]);
    phdr.extend_from_slice(&nm("EOP"));
    phdr.extend_from_slice(&[0u8; 4]);
    phdr.extend_from_slice(&1u16.to_le_bytes());
    phdr.extend_from_slice(&[0u8; 12]);
    let pdta = list(
        b"pdta",
        &[
            ck(b"phdr", &phdr),
            ck(b"pbag", &pbag),
            ck(b"pmod", &[0u8; 10]),
            ck(b"pgen", &pgen),
            ck(b"inst", &inst),
            ck(b"ibag", &ibag),
            ck(b"imod", &[0u8; 10]),
            ck(b"igen", &igen),
            ck(b"shdr", &shdr),
        ],
    );
    let sdta = list(b"sdta", &[ck(b"smpl", &smpl)]);
    let info = list(b"INFO", &[ck(b"ifil", &[2, 0, 1, 0])]);
    let mut body = b"sfbk".to_vec();
    body.extend_from_slice(&info);
    body.extend_from_slice(&sdta);
    body.extend_from_slice(&pdta);
    ck(b"RIFF", &body)
}
