//! The MCP server driven by a fake client: JSON-RPC lines in, answers
//! out, a whole job on generated audio (never recordings).
use super::*;

const RATE: u32 = 8000;

fn write_song(path: &Path, split: f64, secs: f64) {
    let n = (RATE as f64 * secs) as usize;
    let mut l = vec![0.0f32; n];
    for (i, v) in l.iter_mut().enumerate() {
        let t = i as f64 / RATE as f64;
        *v = if t < split - 0.4 {
            0.3 * (2.0 * std::f64::consts::PI * 110.0 * t).sin() as f32
        } else if t >= split {
            0.2 * (2.0 * std::f64::consts::PI * 82.0 * t).sin() as f32
        } else {
            1e-4
        };
    }
    crate::wav::write_file(
        path,
        RATE,
        &[&l, &l],
        crate::wav::SampleFormat::Float32,
        &Default::default(),
    )
    .unwrap();
}

/// A fake MCP client: sends requests, reads the answers.
struct Client {
    srv: Server,
    id: u64,
}

impl Client {
    fn rpc(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        let line = obj(vec![
            ("jsonrpc", s("2.0")),
            ("id", Value::Num(self.id as f64)),
            ("method", s(method)),
            ("params", params),
        ])
        .to_json();
        let mut out = Vec::new();
        niruai::mcp::serve(&mut self.srv, format!("{line}\n").as_bytes(), &mut out);
        let text = String::from_utf8(out).unwrap();
        let v = json::parse(text.trim()).unwrap();
        assert_eq!(v.get("id").and_then(Value::as_f64), Some(self.id as f64));
        v
    }

    /// A tool call: (is error, the result's JSON or text).
    fn tool(&mut self, name: &str, args: Value) -> (bool, Value) {
        let v = self.rpc(
            "tools/call",
            obj(vec![("name", s(name)), ("arguments", args)]),
        );
        let r = v.get("result").expect("a result");
        let err = r.get("isError") == Some(&Value::Bool(true));
        let text = r
            .get("content")
            .and_then(|c| c.at(0))
            .and_then(|c| c.get("text"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        (err, json::parse(&text).unwrap_or(Value::Str(text)))
    }
}

#[test]
fn an_agent_runs_a_whole_job() {
    let dir = std::env::temp_dir().join(format!("nmlab-mcp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let f1 = dir.join("side 1.wav");
    let f2 = dir.join("side 2.wav");
    write_song(&f1, 102.477, 110.0);
    write_song(&f2, 60.95, 70.0);
    let mut c = Client {
        srv: Server::default(),
        id: 0,
    };
    let init = c.rpc("initialize", obj(vec![]));
    let info = init.get("result").unwrap();
    assert_eq!(
        info.get("serverInfo")
            .and_then(|x| x.get("name"))
            .and_then(Value::as_str),
        Some("nirumasterlab")
    );
    let list = c.rpc("tools/list", obj(vec![]));
    let names: Vec<String> = list
        .get("result")
        .and_then(|r| r.get("tools"))
        .and_then(Value::as_arr)
        .unwrap()
        .iter()
        .filter_map(|t| t.get("name").and_then(Value::as_str).map(str::to_string))
        .collect();
    for want in [
        "create_project",
        "open_project",
        "add_files",
        "analyze",
        "checks",
        "change",
        "render",
        "read_report",
    ] {
        assert!(names.iter().any(|n| n == want), "{want}");
    }
    // No project yet.
    let (err, v) = c.tool("read_project", obj(vec![]));
    assert!(err, "{v:?}");
    let proj = dir.join("Funeral Curse.nmlab");
    let (err, v) = c.tool(
        "create_project",
        obj(vec![
            ("path", s(&proj.display().to_string())),
            (
                "files",
                Value::Arr(vec![
                    s(&f1.display().to_string()),
                    s(&f2.display().to_string()),
                ]),
            ),
        ]),
    );
    assert!(!err, "{v:?}");
    assert!(proj.is_file());
    // Never over a file that is there.
    let (err, _) = c.tool(
        "create_project",
        obj(vec![("path", s(&proj.display().to_string()))]),
    );
    assert!(err);
    let (err, _) = c.tool(
        "add_files",
        obj(vec![(
            "files",
            Value::Arr(vec![s(&proj.display().to_string())]),
        )]),
    );
    assert!(err, "a project is not a mix");
    // Renders stay in this test's folder, and small.
    {
        let p = c.srv.project.as_mut().unwrap();
        p.deliver.folder = dir.join("out").display().to_string();
        crate::easy::Bundle::SpotifyApple.apply(&mut p.deliver);
        p.deliver.adm_report = false;
    }
    let refined = c.tool(
        "refine_time",
        obj(vec![
            ("track", Value::Num(1.0)),
            ("at", s("1:42")),
            ("kind", s("onset")),
        ]),
    );
    assert!(!refined.0);
    let secs = refined.1.get("seconds").and_then(Value::as_f64).unwrap();
    assert!((secs - 102.477).abs() < 0.02, "{secs}");
    let (err, v) = c.tool(
        "change",
        json::parse(
            r#"{"commands":[
            {"op":"add_marker","track":2,"at":"1:00.950"},
            {"op":"split_track","track":1,"at":"1:42.477"},
            {"op":"set_track","track":1,"field":"title","value":"The Hill of Čachtice"},
            {"op":"set_track","track":2,"field":"title","value":"Blood for the Countess"},
            {"op":"set_track","track":3,"field":"title","value":"Nacht und Nebel"},
            {"op":"set_track","track":4,"field":"title","value":"The Black Mist"},
            {"op":"set_album","field":"artist","value":"Funeral Curse"},
            {"op":"set_style","style":"Black Metal"}]}"#,
        )
        .unwrap(),
    );
    assert!(!err, "{v:?}");
    // A bad command changes nothing (all or nothing).
    let before = c.srv.project.clone();
    let (err, _) = c.tool(
        "change",
        json::parse(r#"{"commands":[{"op":"set_album","field":"title","value":"X"},{"op":"set_track","track":9,"field":"title","value":"Y"}]}"#).unwrap(),
    );
    assert!(err);
    assert_eq!(c.srv.project, before);
    let (_, v) = c.tool("read_project", obj(vec![]));
    // Two files, each with a song start inside (the numbers count songs).
    let tracks = v.get("tracks").and_then(Value::as_arr).unwrap();
    assert_eq!(tracks.len(), 2);
    assert_eq!(
        tracks[0].get("title").and_then(Value::as_str),
        Some("The Hill of Čachtice")
    );
    assert_eq!(tracks[1].get("track").and_then(Value::as_f64), Some(3.0));
    let inside = tracks[1].get("songs_inside").and_then(|x| x.at(0)).unwrap();
    assert_eq!(inside.get("track").and_then(Value::as_f64), Some(4.0));
    assert_eq!(
        inside.get("title").and_then(Value::as_str),
        Some("The Black Mist")
    );
    assert_eq!(
        inside.get("starts_in_track_at").and_then(Value::as_str),
        Some("1:00.950")
    );
    // The analysis of one track (song 3: the second file's first song)
    // measures its file: numbers over time and spots.
    let (err, v) = c.tool("analyze", obj(vec![("track", Value::Num(3.0))]));
    assert!(!err, "{v:?}");
    let t2 = v.get("tracks").and_then(|t| t.at(1)).unwrap();
    assert!(t2.get("master").and_then(|m| m.get("lufs")).is_some());
    assert!(t2
        .get("rows")
        .and_then(Value::as_arr)
        .is_some_and(|r| !r.is_empty()));
    assert!(v
        .get("tracks")
        .and_then(|t| t.at(0))
        .unwrap()
        .get("rows")
        .is_none());
    let (err, v) = c.tool("checks", obj(vec![]));
    assert!(!err && v.as_arr().is_some_and(|a| !a.is_empty()), "{v:?}");
    // Undo the last change, then do it again.
    let (err, _) = c.tool("undo", obj(vec![]));
    assert!(!err);
    assert_eq!(c.srv.project.as_ref().unwrap().songs().len(), 2);
    let (err, _) = c.tool("undo", obj(vec![]));
    assert!(err, "a new project starts with nothing to undo");
    c.srv.project = before;
    // Render and read the report.
    let (err, v) = c.tool("render", obj(vec![]));
    assert!(!err, "{v:?}");
    let folder = v.get("folder").and_then(Value::as_str).unwrap();
    assert!(folder.starts_with(&dir.join("out").display().to_string()));
    let (err, v) = c.tool("read_report", obj(vec![("kind", s("Digital"))]));
    assert!(!err);
    assert!(v.as_str().unwrap().contains("Digital report"));
    // The mixes are as they were: nothing deleted or written over.
    assert!(f1.is_file() && f2.is_file());
    let back = Project::load(&proj).unwrap();
    assert_eq!(back.tracks.len(), 2);
    assert_eq!(back.songs().len(), 4);
    assert_eq!(back.album.artist, "Funeral Curse");
    let (err, _) = c.tool("delete_everything", obj(vec![]));
    assert!(err);
    let _ = std::fs::remove_dir_all(&dir);
}
