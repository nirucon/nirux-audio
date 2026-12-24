//! assist-tools (1.6.0): measurements, cards, AI versions, the tools'
//! answers, the style profile, the second opinion and the fuzzed
//! proposal schema.
use super::cards::{self, CardState, Cards};
use super::measure::{self, Stats, BANDS};
use super::run::{self, Ctx};
use super::tools::{Proposal, ProposedOp};
use super::*;
use crate::model::{Project, TrackKind};
use crate::ops::{apply, Op};
use serde_json::{json, Value};

fn small(tag: &str) -> (Project, std::path::PathBuf) {
    let d = crate::export::tests::tmp(&format!("assist-{tag}"));
    let p = crate::export::tests::small_project(&d);
    (p, d)
}

fn id_of(p: &Project, name: &str) -> u32 {
    p.tracks.iter().find(|t| t.name == name).unwrap().id
}

/// The reverb slot of the small project and a float parameter of it.
fn verb(p: &Project) -> (u32, &'static niruaudio::param::ParamInfo) {
    let room = p.track(id_of(p, "ROOM")).unwrap();
    let s = &room.fx[0];
    let e = crate::plugins::find(&s.plugin).unwrap();
    let q = e
        .params
        .iter()
        .find(|q| q.automatable && matches!(q.kind, niruaudio::param::Kind::Float { .. }))
        .unwrap();
    (s.id, q)
}

const NUMBERS: &[Scope] = &[Scope::Numbers];

#[test]
fn bands_sum_the_third_octaves() {
    // Two 0 dB third octaves in one band read +3 dB; empty bands the floor.
    let spec = vec![(63.0, 0.0), (80.0, 0.0), (1000.0, -10.0)];
    let b = measure::bands_of(&spec);
    assert_eq!(b.len(), BANDS.len());
    assert!((b[1] - 3.0).abs() < 0.05, "{b:?}");
    assert!((b[4] + 10.0).abs() < 0.05, "{b:?}");
    assert_eq!(b[0], measure::FLOOR);
}

#[test]
fn masking_needs_a_band_both_use() {
    let s = |bands: [f32; 8]| Stats {
        bands: bands.to_vec(),
        ..Stats::default()
    };
    let bass = s([-20.0, -12.0, -20.0, -40.0, -60.0, -70.0, -80.0, -90.0]);
    let kick = s([-14.0, -12.0, -24.0, -50.0, -40.0, -60.0, -80.0, -90.0]);
    let hat = s([-90.0, -90.0, -90.0, -60.0, -40.0, -20.0, -12.0, -20.0]);
    let (db, band) = measure::masking(&bass, &kick).unwrap();
    assert_eq!(BANDS[band].2, "bass");
    assert!((db - 12.0).abs() < 0.01, "{db}");
    // The hat lives where the bass does not: nothing masks.
    assert!(measure::masking(&bass, &hat).is_none());
    // 6 dB apart: half the range.
    let quieter = s([-26.0, -18.0, -26.0, -46.0, -66.0, -76.0, -86.0, -96.0]);
    assert!((measure::masking(&bass, &quieter).unwrap().0 - 6.0).abs() < 0.01);
}

#[test]
fn measuring_a_project_gives_the_mix_tracks_and_a_master_check() {
    let (p, d) = small("measure");
    let (a, b) = measure::range(&p, None, None);
    assert!(b > a);
    let t = measure::target("Spotify").unwrap();
    let ids = [id_of(&p, "TONE"), id_of(&p, "SYNTH")];
    let m = measure::measure(&p, &d, &ids, a, b, Some(&t)).unwrap();
    assert!(m.mix.lufs > -60.0 && m.mix.lufs < 0.0, "{:?}", m.mix);
    assert_eq!(m.tracks.len(), 2);
    assert!(m.tracks.iter().all(|t| !t.stats.silent()));
    // The 440 Hz tone sits in the mid band.
    let tone = &m.tracks[0].stats;
    let top = (0..8)
        .max_by(|x, y| tone.bands[*x].total_cmp(&tone.bands[*y]))
        .unwrap();
    assert_eq!(BANDS[top].2, "mid", "{:?}", tone.bands);
    let mc = m.master.unwrap();
    assert_eq!(mc.target, "Spotify");
    assert!(mc.checks.iter().any(|c| c.contains("true peak")), "{mc:?}");
    assert!(mc.platform.is_some());
    assert!(measure::measure(&p, &d, &[999], a, b, None).is_err());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn every_target_has_a_ceiling() {
    let t = measure::targets();
    assert!(t.iter().any(|t| t.name == "CD") && t.iter().any(|t| t.name == "Vinyl"));
    assert!(t.iter().all(|t| t.ceiling <= 0.0 && t.ceiling >= -3.0));
    assert!(measure::target("spotify").is_some());
    assert!(measure::target("nowhere").is_none());
}

#[test]
fn read_project_and_plugin_params_keep_to_the_scopes() {
    let (p, d) = small("read");
    let ctx = Ctx {
        project: &p,
        dir: &d,
        scopes: NUMBERS,
    };
    let v = run::read_project(&ctx);
    let text = v.to_string();
    assert!(!text.contains("TONE") && !text.contains("Small"), "{text}");
    assert!(v["end_beat"].as_f64().unwrap() > 0.0);
    assert!(v["targets"].as_array().unwrap().len() >= 3);
    let (slot, q) = verb(&p);
    let pp = run::plugin_params(&ctx, &json!({ "slot": slot })).unwrap();
    assert!(pp["note"].is_string());
    let params = pp["params"].as_array().unwrap();
    assert!(params.iter().any(|x| x["key"] == q.key));
    assert!(params.iter().all(|x| x.get("value").is_none()));
    let with = [Scope::Numbers, Scope::Names, Scope::PluginSettings];
    let ctx2 = Ctx {
        scopes: &with,
        ..ctx
    };
    assert!(run::read_project(&ctx2).to_string().contains("TONE"));
    let pp = run::plugin_params(&ctx2, &json!({ "slot": slot })).unwrap();
    assert!(pp["params"]
        .as_array()
        .unwrap()
        .iter()
        .all(|x| x["value"].is_number()));
    assert!(run::plugin_params(&ctx2, &json!({ "slot": 9999 })).is_err());
    assert!(run::plugin_params(&ctx2, &json!({ "slot": slot, "x": 1 })).is_err());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn plugin_params_resolve_on_the_state_and_add_up() {
    let (p, _d) = small("params");
    let (slot, q) = verb(&p);
    let mid = (q.min + q.max) / 2.0;
    let prop = Proposal {
        schema_version: 1,
        reason: "r".into(),
        ops: vec![
            ProposedOp::SetPluginParam {
                slot,
                param: q.key.into(),
                value: q.min,
            },
            ProposedOp::SetPluginParam {
                slot,
                param: q.key.into(),
                value: mid,
            },
            ProposedOp::SetVolume {
                track: id_of(&p, "TONE"),
                db: -3.0,
            },
        ],
    };
    let (ops, after) = cards::resolve(&prop, &p).unwrap();
    assert_eq!(ops.len(), 3);
    assert!(matches!(ops[0], Op::SetSlotState { .. }));
    let s = after.slot(slot).unwrap();
    let e = crate::plugins::find(&s.plugin).unwrap();
    let mut got = Vec::new();
    e.with_values(&s.state, |v| {
        got = v.to_vec();
        got.clone()
    });
    let k = e.param(q.key).unwrap();
    assert!(
        (got[k] - mid).abs() < 1e-3 * (q.max - q.min).abs().max(1.0),
        "{}",
        got[k]
    );
    assert_eq!(after.track(id_of(&p, "TONE")).unwrap().volume_db, -3.0);
    // The project itself is untouched.
    assert_eq!(p.track(id_of(&p, "TONE")).unwrap().volume_db, 0.0);
}

#[test]
fn a_plugin_can_be_added_with_its_settings() {
    let (p, _d) = small("add");
    let (slot, q) = verb(&p);
    let plugin = p.slot(slot).unwrap().plugin.clone();
    let tone = id_of(&p, "TONE");
    let mk = |v: f32| -> Proposal {
        serde_json::from_value(json!({"schema_version":1,"reason":"r","ops":[
            {"op":"add_plugin","track":tone,"plugin":plugin,"params":{q.key: v}}]}))
        .unwrap()
    };
    let (_, after) = cards::resolve(&mk(q.max), &p).unwrap();
    let s = after.track(tone).unwrap().fx.last().unwrap().clone();
    assert_eq!(s.plugin, plugin);
    assert!(!s.state.is_empty());
    // Out of range or unknown keys are refused.
    assert!(!mk(q.max + (q.max - q.min) + 1.0).validate(&p).is_empty());
    let bad: Proposal = serde_json::from_value(json!({"schema_version":1,"reason":"r","ops":[
        {"op":"add_plugin","track":tone,"plugin":plugin,"params":{"no_such_key": 1.0}}]}))
    .unwrap();
    assert!(!bad.validate(&p).is_empty());
}

#[test]
fn cards_name_their_ops_and_go_stale() {
    let (p, _d) = small("cards");
    let tone = id_of(&p, "TONE");
    let prop = Proposal {
        schema_version: 1,
        reason: "quieter".into(),
        ops: vec![ProposedOp::SetVolume {
            track: tone,
            db: -4.0,
        }],
    };
    let mut c = Cards::default();
    let id = c.add(&p, prop, "mcp", "Mock");
    assert_eq!(
        c.get(id).unwrap().lines,
        vec!["TONE: volume to -4.0 dB (now 0.0)"]
    );
    assert_eq!(c.get(id).unwrap().state, CardState::Pending);
    let mut q = p.clone();
    apply(&mut q, &Op::RemoveTrack { id: tone }).unwrap();
    c.revalidate(&q);
    assert_eq!(c.get(id).unwrap().state, CardState::Stale);
}

#[test]
fn ai_versions_are_named_listed_and_never_thinned() {
    let (p, d) = small("versions");
    assert_eq!(cards::next_ai_mix(&d), 1);
    let f1 = cards::write_ai_version(&d, 1, &p).unwrap();
    assert_eq!(cards::ai_number(&f1), Some(1));
    assert_eq!(cards::ai_label(&f1).as_deref(), Some("AI mix 1"));
    assert_eq!(cards::next_ai_mix(&d), 2);
    assert_eq!(cards::ai_version_file(&d, 1).as_deref(), Some(f1.as_str()));
    let list = crate::project::versions(&d);
    let v = list.iter().find(|v| v.file == f1).expect("listed");
    assert_eq!(v.label.as_deref(), Some("AI mix 1"));
    assert!(v.saved);
    // An old AI version survives the thinning (max 0 bytes: everything
    // thinnable goes).
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(40 * 86_400);
    let f = std::fs::File::options()
        .write(true)
        .open(d.join("versions").join(&f1))
        .unwrap();
    f.set_modified(old).unwrap();
    crate::project::prune_policy(&d.join("versions"), crate::project::now_secs(), 0);
    assert!(d.join("versions").join(&f1).exists());
    let back = crate::project::load_version(&d, &f1).unwrap();
    assert_eq!(
        serde_json::to_string(&back).unwrap(),
        serde_json::to_string(&p).unwrap()
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn propose_preview_and_compare() {
    let (p, d) = small("preview");
    let ctx = Ctx {
        project: &p,
        dir: &d,
        scopes: NUMBERS,
    };
    let tone = id_of(&p, "TONE");
    let mut c = Cards::default();
    let bad =
        json!({"schema_version":1,"reason":"r","ops":[{"op":"set_volume","track":4242,"db":-3}]});
    assert!(run::propose(&ctx, &bad, &mut c, "assist", "").is_err());
    let unknown = json!({"schema_version":1,"reason":"r","ops":[{"op":"delete_everything"}]});
    assert!(run::propose(&ctx, &unknown, &mut c, "assist", "").is_err());
    let good =
        json!({"schema_version":1,"reason":"r","ops":[{"op":"set_volume","track":tone,"db":-6}]});
    let id = run::propose(&ctx, &good, &mut c, "assist", "").unwrap();
    let r = run::call(&ctx, "render_preview", &json!({ "proposal": id }), &c).unwrap();
    // The tone is 6 dB down; the preview matches the level back.
    let lm = r["level_match_db"].as_f64().unwrap();
    assert!(lm > 1.0, "{r}");
    let (fb, fa) = run::preview_files(&d, id);
    assert!(fb.exists() && fa.exists());
    assert!(run::call(&ctx, "render_preview", &json!({ "proposal": 77 }), &c).is_err());
    let f = cards::write_ai_version(&d, 1, &{
        let mut q = p.clone();
        apply(
            &mut q,
            &Op::SetMaster {
                field: crate::ops::MasterField::Volume(-6.0),
            },
        )
        .unwrap();
        q
    })
    .unwrap();
    let cmp = run::call(
        &ctx,
        "compare_versions",
        &json!({"a":"current","b":"AI mix 1"}),
        &c,
    )
    .unwrap();
    let dl = cmp["change"]["lufs"].as_f64().unwrap();
    assert!((dl + 6.0).abs() < 0.5, "{cmp}");
    assert!(run::call(&ctx, "compare_versions", &json!({"a":"current","b":f}), &c).is_ok());
    assert!(run::call(
        &ctx,
        "compare_versions",
        &json!({"a":"AI mix 9","b":"current"}),
        &c
    )
    .is_err());
    assert!(run::call(&ctx, "propose_ops", &good, &c).is_err());
    assert!(run::call(&ctx, "no_such_tool", &Value::Null, &c).is_err());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn the_style_profile_is_numbers_from_finished_songs() {
    let d = crate::export::tests::tmp("style");
    // Two "projects" with an export each, one with a region export too.
    for (k, amp) in [(0, 0.5f32), (1, 0.1f32)] {
        let ex = d.join(format!("song{k}")).join("export");
        std::fs::create_dir_all(&ex).unwrap();
        let x: Vec<f32> = (0..48000 * 3)
            .map(|i| amp * (i as f32 * 110.0 * std::f32::consts::TAU / 48000.0).sin())
            .collect();
        crate::engine::media::write_wav_f32(&ex.join(format!("Song {k}-1.wav")), 48000, &[&x, &x])
            .unwrap();
        crate::engine::media::write_wav_f32(&ex.join("x-region-1.wav"), 48000, &[&x]).unwrap();
    }
    let files = super::style::finished_songs(&d);
    assert_eq!(files.len(), 2, "{files:?}");
    let s = super::style::build(&files).unwrap();
    assert_eq!(s.songs, 2);
    assert!(s.lufs_spread > 5.0, "{s:?}");
    assert_eq!(s.balance.len(), 8);
    assert_eq!(s.balance[3], 0.0);
    assert!(s.correlation > 0.99);
    let text = serde_json::to_string(&s).unwrap();
    assert!(!text.contains("Song") && !text.contains("/"), "{text}");
    assert!(super::style::build(&[]).is_none());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_second_opinion_sends_numbers_only() {
    let (p, _d) = small("second");
    let mut c = Cards::default();
    let id = c.add(
        &p,
        Proposal {
            schema_version: 1,
            reason: "less mud".into(),
            ops: vec![ProposedOp::SetVolume {
                track: id_of(&p, "TONE"),
                db: -2.0,
            }],
        },
        "assist",
        "First",
    );
    let card = c.get_mut(id).unwrap();
    card.state = CardState::Applied;
    card.before = Some(Default::default());
    card.after = Some(Default::default());
    let f = niruai::Fixture::parse(
        r#"{"schema_version":1,"replies":[{"expect":"less mud","text":"Keep it."}]}"#,
    )
    .unwrap();
    let mock = niruai::MockProvider::new(
        "Second",
        niruai::Caps {
            text: true,
            ..Default::default()
        },
        f,
    );
    let r = run::second_opinion_with(&mock, c.get(id).unwrap()).unwrap();
    assert_eq!(r.text, "Keep it.");
    let sent = mock.sent();
    assert_eq!(sent.len(), 1);
    let text = sent[0].last_user().to_string();
    assert!(
        !text.contains("TONE") && text.contains("set_volume"),
        "{text}"
    );
    // Through assist::send: refused while off.
    let e = ModelEntry {
        name: "x".into(),
        provider: Provider::Mock {
            fixture: "/nonexistent".into(),
        },
        model_id: String::new(),
        key_file: None,
        base_url: String::new(),
        caps: Default::default(),
        max_tokens: 100,
    };
    let before = niruai::net::calls();
    let err = run::second_opinion(&AssistSettings::default(), &e, c.get(id).unwrap()).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Off);
    assert_eq!(niruai::net::calls(), before);
}

#[test]
fn drive_answers_tool_calls_until_the_model_is_done() {
    let (p, d) = small("drive");
    let tone = id_of(&p, "TONE");
    let script = format!(
        r#"{{"schema_version":1,"replies":[
        {{"tool_calls":[{{"id":"1","name":"read_project","arguments":{{}}}}]}},
        {{"tool_calls":[{{"id":"2","name":"propose_ops","arguments":{{"schema_version":1,"reason":"down","ops":[{{"op":"set_volume","track":{tone},"db":-3}}]}}}}]}},
        {{"text":"Done: one card."}}]}}"#
    );
    let mock = niruai::MockProvider::new(
        "Mock",
        niruai::Caps {
            text: true,
            tools: true,
            ..Default::default()
        },
        niruai::Fixture::parse(&script).unwrap(),
    );
    let mut c = Cards::default();
    let ctx = Ctx {
        project: &p,
        dir: &d,
        scopes: NUMBERS,
    };
    let mut tool = |name: &str, args: &Value| -> Result<Value, String> {
        if name == "propose_ops" {
            run::propose(&ctx, args, &mut c, "assist", "Mock").map(|id| json!({ "card": id }))
        } else {
            run::call(&ctx, name, args, &Cards::default())
        }
    };
    let ex = niruai::Exchange::new("mix", "s").user("mix it");
    let (reply, steps) = run::drive(&mock, ex, &mut tool, 8).unwrap();
    assert_eq!(reply.text, "Done: one card.");
    assert_eq!(steps.len(), 2);
    assert!(steps.iter().all(|s| s.ok), "{steps:?}");
    assert_eq!(c.list.len(), 1);
    // The tool answers went back to the model.
    let last = mock.sent().pop().unwrap();
    assert!(last.messages.iter().any(|m| m.role == niruai::Role::Tool));
    let _ = std::fs::remove_dir_all(&d);
}

/// A tiny xorshift for the fuzzer (no dependency, the same every run).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn pick<'a, T>(&mut self, v: &'a [T]) -> &'a T {
        &v[(self.next() as usize) % v.len()]
    }
    fn float(&mut self) -> f64 {
        *self.pick(&[
            0.0, -0.5, 0.5, 1.0, -1.0, 6.0, -6.0, 12.0, 12.01, -144.0, -145.0, 24.0, 1e9, -1e9,
            3.5, -20.0, 0.25, 100.0,
        ])
    }
}

/// A random op as JSON: real and missing ids, edge values, wrong types,
/// unknown ops and fields.
fn random_op(r: &mut Rng, ids: &[u64], slots: &[u64], keys: &[&str]) -> Value {
    let id = |r: &mut Rng| -> Value {
        match r.next() % 6 {
            0 => json!(0),
            1 => json!(4242),
            2 => json!(-1),
            3 => json!("x"),
            _ => json!(*r.pick(ids)),
        }
    };
    let slot = |r: &mut Rng| -> Value {
        match r.next() % 5 {
            0 => json!(9999),
            1 => json!(null),
            _ => json!(*r.pick(slots)),
        }
    };
    let ops = [
        "set_volume",
        "set_gain",
        "set_pan",
        "set_mute",
        "set_phase",
        "add_plugin",
        "bypass_plugin",
        "remove_plugin",
        "set_plugin_param",
        "add_send",
        "set_send",
        "set_master_volume",
        "set_master_ceiling",
        "set_master_limiter",
        "change_volume",
        "change_gain",
        "change_send",
        "change_master_volume",
        "delete_track",
        "",
    ];
    let op = *r.pick(&ops);
    let mut v = json!({ "op": op });
    let f = r.float();
    match op {
        "set_volume" | "set_gain" => {
            v["track"] = id(r);
            v["db"] = json!(f);
        }
        "set_pan" => {
            v["track"] = id(r);
            v["pan"] = json!(f);
        }
        "set_mute" | "set_phase" => {
            v["track"] = id(r);
            v["on"] = json!(r.next() % 2 == 0);
        }
        "add_plugin" => {
            v["track"] = id(r);
            v["plugin"] = json!(*r.pick(&["niruverb", "nirusynth", "nope", "nirucomp"]));
            if r.next() % 2 == 0 {
                v["params"] = json!({ *r.pick(keys): f });
            }
            if r.next() % 3 == 0 {
                v["index"] = json!(r.next() % 4);
            }
        }
        "bypass_plugin" => {
            v["slot"] = slot(r);
            v["on"] = json!(true);
        }
        "remove_plugin" => v["slot"] = slot(r),
        "set_plugin_param" => {
            v["slot"] = slot(r);
            v["param"] = json!(*r.pick(keys));
            v["value"] = json!(f);
        }
        "add_send" => {
            v["track"] = id(r);
            v["to"] = id(r);
            v["db"] = json!(f);
        }
        "set_send" => {
            v["track"] = id(r);
            v["index"] = json!(r.next() % 3);
            v["db"] = json!(f);
        }
        "set_master_volume" | "set_master_ceiling" => v["db"] = json!(f),
        "set_master_limiter" => v["on"] = json!(false),
        "change_volume" | "change_gain" => {
            v["track"] = id(r);
            v["delta_db"] = json!(f);
        }
        "change_send" => {
            v["track"] = id(r);
            v["index"] = json!(r.next() % 3);
            v["delta_db"] = json!(f);
        }
        "change_master_volume" => v["delta_db"] = json!(f),
        _ => {}
    }
    if r.next() % 23 == 0 {
        v["extra"] = json!(1);
    }
    if r.next() % 29 == 0 {
        v.as_object_mut().unwrap().remove("op");
    }
    v
}

#[test]
fn ten_thousand_random_proposals_never_plan_an_invalid_op() {
    let (p, _d) = small("fuzz");
    let ids: Vec<u64> = p.tracks.iter().map(|t| t.id as u64).collect();
    let slots: Vec<u64> = p
        .tracks
        .iter()
        .flat_map(|t| t.slots().map(|s| s.id as u64))
        .collect();
    let (_, q) = verb(&p);
    let keys = [q.key, "mix", "nope", ""];
    let mut r = Rng(0x9e37_79b9_7f4a_7c15);
    let (mut valid, mut refused) = (0, 0);
    for i in 0..10_000 {
        let n = (r.next() % 6) as usize;
        let ops: Vec<Value> = (0..n)
            .map(|_| random_op(&mut r, &ids, &slots, &keys))
            .collect();
        let mut doc = json!({"schema_version": 1, "reason": "fuzz", "ops": ops});
        if i % 97 == 0 {
            doc["schema_version"] = json!(2);
        }
        let mut text = doc.to_string();
        // Every eighth one is also mangled as text.
        if i % 8 == 0 && !text.is_empty() {
            let k = (r.next() as usize) % text.len();
            if text.is_char_boundary(k) {
                text.insert(k, *r.pick(&['"', '}', '1', ',', '[']));
            }
        }
        let Ok(prop) = Proposal::parse(&text) else {
            refused += 1;
            continue;
        };
        match cards::resolve(&prop, &p) {
            Err(e) => {
                assert!(!e.is_empty());
                refused += 1;
            }
            Ok((ops, after)) => {
                valid += 1;
                assert_eq!(ops.len(), prop.ops.len());
                // What was planned holds: every value in range, the
                // project still sound.
                for t in &after.tracks {
                    assert!((-144.0..=12.0).contains(&t.volume_db), "{}", t.volume_db);
                    assert!((-24.0..=24.0).contains(&t.gain_db));
                    assert!((-1.0..=1.0).contains(&t.pan));
                    for s in &t.sends {
                        assert!(after.track(s.to).is_some_and(|b| b.kind == TrackKind::Bus));
                        assert!((-144.0..=6.0).contains(&s.level_db));
                    }
                    assert!(t.fx.iter().all(|s| crate::plugins::find(&s.plugin)
                        .is_some_and(|e| e.kind == niruaudio::plugin::PluginKind::Effect)));
                }
                assert!((-12.0..=0.0).contains(&after.master.ceiling_db));
                assert!(!crate::ops::has_cycle(&after));
            }
        }
    }
    assert!(
        valid > 300 && refused > 500,
        "valid {valid} refused {refused}"
    );
}

#[test]
fn a_proposal_that_would_fail_at_apply_is_refused_when_proposed() {
    let (p, d) = small("dup-send");
    let ctx = Ctx {
        project: &p,
        dir: &d,
        scopes: NUMBERS,
    };
    // The synth already sends to the room.
    let (synth, room) = (id_of(&p, "SYNTH"), id_of(&p, "ROOM"));
    let dup = json!({"schema_version":1,"reason":"r","ops":[{"op":"add_send","track":synth,"to":room,"db":-6}]});
    let mut c = Cards::default();
    let e = run::propose(&ctx, &dup, &mut c, "assist", "").unwrap_err();
    assert!(e.contains("op 1"), "{e}");
    assert!(c.list.is_empty());
    let _ = std::fs::remove_dir_all(&d);
}

// 1.6.0 integration: relative changes, cards that follow undo, meters.

#[test]
fn relative_changes_move_from_the_current_value_and_add_up() {
    let (mut p, _d) = small("delta");
    let tone = id_of(&p, "TONE");
    op_set_volume(&mut p, tone, -8.5);
    let prop = Proposal::parse(
        &json!({"schema_version":1,"reason":"down","ops":[
            {"op":"change_volume","track":tone,"delta_db":-2.0},
            {"op":"change_volume","track":tone,"delta_db":-1.0},
            {"op":"change_master_volume","delta_db":-3.0}]})
        .to_string(),
    )
    .unwrap();
    let (_, after) = cards::resolve(&prop, &p).unwrap();
    assert_eq!(after.track(tone).unwrap().volume_db, -11.5);
    assert_eq!(after.master.volume_db, p.master.volume_db - 3.0);
    // The card says it is a change; an absolute value says what it replaces.
    let lines = cards::describe(&p, &prop);
    assert!(lines[0].ends_with("volume -2.0 dB"), "{lines:?}");
    let abs = Proposal::parse(
        &json!({"schema_version":1,"reason":"r","ops":[{"op":"set_volume","track":tone,"db":-10.0}]})
            .to_string(),
    )
    .unwrap();
    let l = cards::describe(&p, &abs);
    assert!(l[0].contains("volume to -10.0 dB (now -8.5)"), "{l:?}");
    // A change that would leave the range is refused.
    let far = ProposedOp::ChangeVolume {
        track: tone,
        delta_db: 22.0,
    };
    assert!(!far.check(&p).is_empty());
    let none = ProposedOp::ChangeSend {
        track: tone,
        index: 7,
        delta_db: 1.0,
    };
    assert!(none.check(&p).iter().any(|e| e.contains("no send")));
}

fn op_set_volume(p: &mut Project, id: u32, db: f32) {
    apply(
        p,
        &Op::SetTrack {
            id,
            field: crate::ops::TrackField::Volume(db),
        },
    )
    .unwrap();
}

#[test]
fn applied_cards_follow_undo_and_redo_by_their_step() {
    let (p, _d) = small("follow");
    let tone = id_of(&p, "TONE");
    let mut cs = Cards::default();
    let prop = |d: f32| {
        Proposal::parse(
            &json!({"schema_version":1,"reason":"r","ops":[{"op":"change_volume","track":tone,"delta_db":d}]})
                .to_string(),
        )
        .unwrap()
    };
    let a = cs.add(&p, prop(-1.0), "assist", "m");
    let b = cs.add(&p, prop(-2.0), "assist", "m");
    for id in [a, b] {
        let c = cs.get_mut(id).unwrap();
        c.state = CardState::Applied;
        c.version = Some(format!("ai-mix-1-{id}.json"));
    }
    // Both steps undone: both pending again.
    let undo: Vec<String> = vec![];
    assert!(cards::follow_history(&mut cs, &|w| undo.contains(&w.to_string())));
    assert!(cs.list.iter().all(|c| c.state == CardState::Pending));
    // The first redone: only it is applied.
    let undo = [cards::undo_label(a)];
    assert!(cards::follow_history(&mut cs, &|w| undo
        .iter()
        .any(|u| u == w)));
    assert_eq!(cs.get(a).unwrap().state, CardState::Applied);
    assert_eq!(cs.get(b).unwrap().state, CardState::Pending);
    // Nothing moved: nothing changes.
    assert!(!cards::follow_history(&mut cs, &|w| undo
        .iter()
        .any(|u| u == w)));
    // A card never applied is not touched by a step of the same name.
    let c = cs.add(&p, prop(-3.0), "assist", "m");
    let undo = [cards::undo_label(a), cards::undo_label(c)];
    cards::follow_history(&mut cs, &|w| undo.iter().any(|u| u == w));
    assert_eq!(cs.get(c).unwrap().state, CardState::Pending);
}

#[test]
fn the_meter_check_flags_a_change_that_went_the_other_way() {
    let (p, _d) = small("meters");
    let tone = id_of(&p, "TONE");
    let mut after_p = p.clone();
    op_set_volume(&mut after_p, tone, p.track(tone).unwrap().volume_db - 2.0);
    let m = |lufs: f32| measure::Measurement {
        from_beat: 0.0,
        to_beat: 4.0,
        mix: Stats::default(),
        tracks: vec![measure::TrackStats {
            track: tone,
            stats: Stats {
                lufs,
                ..Stats::default()
            },
        }],
        masking: vec![],
        master: None,
    };
    // Meant -2 dB, measured -2.1: fine.
    assert!(cards::meter_check(&p, &after_p, &m(-20.0), &m(-22.1)).is_empty());
    // Meant -2 dB, measured +2.2: flagged.
    let c = cards::meter_check(&p, &after_p, &m(-20.0), &m(-17.8));
    assert_eq!(c.len(), 1, "{c:?}");
    assert!(c[0].contains("meant -2.0 dB, measured +2.2 dB"), "{c:?}");
}
