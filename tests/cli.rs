use atk_audio::project::{Project, unique_name};
use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

struct TestProject(PathBuf);

impl TestProject {
    fn create() -> Self {
        let path = std::env::temp_dir().join(format!("atk-audio-{}", unique_name()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn command(&self, session: &str, input: Value, extra: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_atk-audio-cli"))
            .env("PATH", "")
            .current_dir(&self.0)
            .args(["--session", session, "--command", &input.to_string()])
            .args(extra)
            .output()
            .unwrap()
    }
}

impl Drop for TestProject {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn audition_matches_phrase_energy_preserves_accents_and_replays_saved_takes() {
    let project = TestProject::create();
    let commands = json!([
        {"command":"session_start","asset":"comparison"},
        {"command":"source_generate","id":"quiet","frequency":400,"gain":0.2,"seconds":0.1},
        {"command":"source_generate","id":"loud","frequency":400,"gain":0.8,"seconds":0.1},
        {"command":"audition_create","id":"listen","gap":0.1,"seed":0,"hits":[
            {"a":"quiet","b":"loud","start":0.0,"gain":0.5},
            {"a":"quiet","b":"loud","start":0.2}]},
        {"command":"session_publish"}
    ]);
    let output = replies(project.command("review", commands, &[]));
    let receipt = &output[3]["result"]["audition"];
    assert_eq!(receipt["order"], json!(["a","b"]));
    assert!((receipt["phraseGains"][1].as_f64().unwrap() - 0.25).abs() < 0.001);
    let published = replies(project.command("review", json!({"command":"asset_inspect","asset":"comparison"}), &[]));
    let track = &published[0]["result"]["asset"]["tracks"][0];
    assert_eq!(track["audition"], *receipt);
    assert_eq!(track["clips"][2]["source"], "loud");

    replies(project.command("review", json!({"command":"session_render"}), &["--output","review.wav"]));
    let wav = fs::read(project.0.join("review.wav")).unwrap();
    let samples: Vec<_> = wav[44..].chunks_exact(4).map(|frame| i16::from_le_bytes([frame[0],frame[1]]) as f64).collect();
    let energy = |start: usize| samples[start..start+4800].iter().map(|v| v*v).sum::<f64>();
    let second = (receipt["secondStart"].as_f64().unwrap() * 48000.).round() as usize;
    assert!((energy(0) / energy(9600) - 0.25).abs() < 0.001);
    assert!((energy(0) / energy(second) - 1.).abs() < 0.001);

    let invalid = json!({"command":"audition_create","id":"broken","hits":[{"a":"quiet","b":"missing","start":0}]});
    assert!(!project.command("review", invalid, &[]).status.success());
    let draft = replies(project.command("review", json!({"command":"session_inspect"}), &[]));
    assert_eq!(draft[0]["result"]["asset"]["tracks"].as_array().unwrap().len(), 1);
}

struct TestChild(Child);

impl Drop for TestChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn replies(output: Output) -> Vec<Value> {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    BufReader::new(output.stdout.as_slice())
        .lines()
        .map(|line| serde_json::from_str(&line.unwrap()).unwrap())
        .collect()
}

#[test]
fn struck_families_are_repeatable_and_publish_atomically_to_the_draft() {
    let project = TestProject::create();
    let family = json!({"command":"source_generate_family","id":"cup","strikes":[0.1,0.9],"takes":2,"seed":1234,"seconds":0.04});
    let mut previous = None;
    for session in ["first", "second"] {
        replies(project.command(session, json!({"command":"session_start","asset":session}), &[]));
        let result = replies(project.command(session, family.clone(), &[]));
        let records = result[0]["result"]["sources"].as_array().unwrap();
        assert_eq!(records.len(), 4);
        assert_eq!(records[3]["id"], "cup-v2-t2");
        assert_ne!(records[0]["hash"], records[1]["hash"]);
        assert_eq!(records[3]["provenance"]["settings"]["family"], json!({"id":"cup","seed":1234,"layer":2,"take":2}));
        if let Some(previous) = previous {
            assert_eq!(*records, previous);
        }
        previous = Some(records.clone());
    }

    replies(project.command("collision", json!({"command":"session_start","asset":"collision"}), &[]));
    replies(project.command("collision", json!({"command":"source_generate","id":"cup-v2-t2","seconds":0.01}), &[]));
    let before = replies(project.command("collision", json!({"command":"session_inspect"}), &[]));
    assert!(!project.command("collision", family, &[]).status.success());
    let after = replies(project.command("collision", json!({"command":"session_inspect"}), &[]));
    assert_eq!(before, after);
}

#[test]
fn project_write_lock_survives_abrupt_writer_exit() {
    const PROJECT_ENV: &str = "ATK_AUDIO_LOCK_TEST_PROJECT";
    if let Some(root) = std::env::var_os(PROJECT_ENV) {
        let root = PathBuf::from(root);
        let project = Project::new(root.clone());
        project.run_validation_suite("crash-lock-fixture", "unused", |_| {
            fs::write(root.join("writer-locked"), [])?;
            loop {
                std::thread::park();
            }
        }).unwrap();
        return;
    }

    let project = TestProject::create();
    let lock_path = project.0.join(".audio/write-lock");
    fs::create_dir_all(&lock_path).unwrap();
    let start = json!({"command":"session_start","asset":"recover"});
    let legacy = project.command("existing", start.clone(), &[]);
    assert!(!legacy.status.success());
    assert!(String::from_utf8_lossy(&legacy.stderr).contains("Legacy Audio lock directory"));
    assert!(lock_path.is_dir());
    fs::remove_dir(&lock_path).unwrap();
    replies(project.command("existing", start, &[]));

    let mut writer = TestChild(Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "project_write_lock_survives_abrupt_writer_exit"])
        .env(PROJECT_ENV, &project.0)
        .spawn()
        .unwrap());
    let started = Instant::now();
    while !project.0.join("writer-locked").exists() {
        assert!(writer.0.try_wait().unwrap().is_none());
        assert!(started.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(10));
    }

    let edit = json!({"command":"track_add","id":"after-crash"});
    let busy = project.command("existing", edit.clone(), &[]);
    assert!(!busy.status.success());
    assert!(String::from_utf8_lossy(&busy.stderr).contains("Project is busy"));

    writer.0.kill().unwrap();
    writer.0.wait().unwrap();
    assert!(lock_path.is_file());
    replies(project.command("existing", edit, &[]));
    let inspect = replies(project.command("existing", json!({"command":"session_inspect"}), &[]));
    assert_eq!(inspect[0]["result"]["asset"]["tracks"][0]["id"], "after-crash");
    assert_eq!(inspect[0]["result"]["draftRevision"], 1);
}

#[test]
fn instrument_sources_preserve_the_reference_wavs() {
    let project = TestProject::create();
    let references = [
        ("muted-pluck", "9262f0dd166047d900bf3da803b114f191c66c397f6ec03faabf83c1f771d93a"),
        ("rounded-bass", "f20ffe2de095842fdef825b2a4c307b9d3bb5847b48eb06e5eab23d37689ccde"),
        ("ceramic-tap", "af0e44ecd2cc27ef986f00c52220fdb212e91ecedd01a577efe822dbd709e95b"),
    ];
    let mut commands = vec![json!({"command":"session_start","asset":"instruments"})];
    for (instrument, _) in references {
        commands.push(json!({"command":"source_generate","instrument":instrument,"id":instrument}));
    }

    let results = replies(project.command("reference", json!(commands), &[]));
    for (result, (instrument, hash)) in results[1..].iter().zip(references) {
        assert_eq!(result["result"]["hash"], hash);
        assert_eq!(result["result"]["provenance"]["settings"]["instrument"], instrument);
    }
}

#[test]
fn native_cli_edits_renders_and_checks_publish_revisions() {
    let project = TestProject::create();
    let start = json!({"command": "session_start", "asset": "pickup"});
    let steps = json!([
        start,
        {"command": "source_generate", "id": "tone", "seconds": 0.5},
        {"command": "track_add", "id": "lead"},
        {"command": "track_add", "id": "other"},
        {"command": "clip_add", "id": "hit", "track": "lead", "source": "tone"},
        {"command": "control_add", "id": "level", "type": "slider"},
        {"command": "mapping_set", "clip": "hit", "control": "level", "target": "gain", "min": 0.2, "max": 1},
        {"command": "clip_split", "id": "hit", "newId": "tail", "time": 0.25},
        {"command": "clip_edit", "id": "tail", "track": "other"},
        {"command": "preset_set", "id": "test", "seconds": 0.5, "lanes": [{"control": "level", "points": [{"time": 0, "value": 1}]}]}
    ]);
    assert_eq!(replies(project.command("first", steps, &[])).len(), 10);
    let result = replies(project.command(
        "first",
        json!({"command": "session_render", "preset": "test"}),
        &["--output", "pickup.wav"],
    ));
    assert_eq!(result[0]["output"], "pickup.wav");
    assert_eq!(
        result[0]["written"]["bytes"],
        fs::metadata(project.0.join("pickup.wav")).unwrap().len()
    );
    assert!(
        fs::read(project.0.join("pickup.wav"))
            .unwrap()
            .starts_with(b"RIFF")
    );

    replies(project.command("second", start, &[]));
    let publish = json!({"command": "session_publish"});
    let result = replies(project.command("first", publish.clone(), &[]));
    assert_eq!(result[0]["result"]["revision"], 1);
    let conflict = project.command("second", publish, &[]);
    assert!(!conflict.status.success());
    assert!(String::from_utf8_lossy(&conflict.stderr).contains("Publish conflict"));

    let draft = replies(project.command("first", json!({"command": "session_inspect"}), &[]));
    let asset = &draft[0]["result"]["asset"];
    assert_eq!(asset["tracks"][1]["clips"][0]["id"], "tail");
    assert_eq!(asset["mappings"][1]["clip"], "tail");
}

#[test]
fn mcp_batch_exports_each_render_to_its_own_path() {
    let project = TestProject::create();
    let setup = json!([
        {"command": "session_start", "asset": "cues"},
        {"command": "source_generate", "id": "tone", "seconds": 0.5},
        {"command": "track_add", "id": "lead"},
        {"command": "clip_add", "id": "hit", "track": "lead", "source": "tone"},
        {"command": "preset_set", "id": "alert", "seconds": 0.5},
        {"command": "preset_set", "id": "acknowledged", "seconds": 0.25}
    ]);
    replies(project.command("draft", setup, &[]));
    let draft_path = project.0.join(".audio/sessions/draft.json");
    let original_draft = fs::read(&draft_path).unwrap();

    let mut server = Command::new(env!("CARGO_BIN_EXE_atk-audio-cli"))
        .current_dir(&project.0)
        .args(["--session", "draft", "--mcp"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = server.stdin.take().unwrap();
    for (index, (name, arguments)) in [
        ("session_render", json!({"preset":"alert","output_path":"direct.wav"})),
        ("batch", json!({"commands":[
            {"command":"session_render","preset":"alert","output_path":"alert.wav"},
            {"command":"session_render","preset":"acknowledged","output_path":"acknowledged.wav"}
        ]})),
        ("batch", json!({"commands":[
            {"command":"session_render","preset":"alert","output_path":"before-failure.wav"},
            {"command":"session_render","preset":"acknowledged","output_path":42},
            {"command":"session_render","preset":"alert","output_path":"after-failure.wav"}
        ]})),
    ].into_iter().enumerate() {
        let request = json!({"jsonrpc":"2.0","id":index,"method":"tools/call","params":{"name":name,"arguments":arguments}});
        writeln!(input, "{request}").unwrap();
    }
    drop(input);

    let responses = replies(server.wait_with_output().unwrap());
    assert_eq!(responses.len(), 3);
    let direct = &responses[0]["result"]["structuredContent"];
    let batch = &responses[1]["result"]["structuredContent"];
    assert_eq!(direct["ok"], true);
    assert_eq!(batch["ok"], true);
    let read = |path| fs::read(project.0.join(path)).unwrap();
    let alert = read("alert.wav");
    let acknowledged = read("acknowledged.wav");
    assert_eq!(batch["replies"][0]["written"]["bytes"], alert.len());
    assert_eq!(batch["replies"][1]["written"]["bytes"], acknowledged.len());
    assert_eq!(alert, read("direct.wav"));
    assert_ne!(alert, acknowledged);

    let failure = &responses[2]["result"]["structuredContent"];
    assert_eq!(failure["ok"], false);
    assert_eq!(failure["failed_command"], 2);
    assert_eq!(failure["error"], "output_path must be a string");
    assert_eq!(failure["replies"].as_array().unwrap().len(), 1);
    assert_eq!(alert, read("before-failure.wav"));
    assert!(!project.0.join("after-failure.wav").exists());
    assert_eq!(fs::read(draft_path).unwrap(), original_draft);
}

#[test]
fn validation_suite_rejects_reruns_before_creating_a_draft() {
    let project = TestProject::create();
    let run = |session: &str| {
        Command::new(env!("CARGO_BIN_EXE_atk-audio-cli"))
            .current_dir(&project.0)
            .args(["--session", session, "--validation-suite"])
            .output()
            .unwrap()
    };
    let initial = replies(run("examples"));
    assert_eq!(initial.last().unwrap()["result"]["revision"], 1);

    let state = project.0.join(".audio");
    let asset = state.join("assets/audio-validation-suite.json");
    let draft = state.join("sessions/examples.json");
    let published = fs::read(&asset).unwrap();
    let original = fs::read(&draft).unwrap();

    for (session, expected) in [
        ("examples", "Session already exists: examples"),
        ("retry", "Validation suite asset already exists: audio-validation-suite"),
    ] {
        let rerun = run(session);
        assert!(!rerun.status.success());
        let failure: Value = serde_json::from_slice(&rerun.stdout).unwrap();
        assert_eq!(failure["ok"], false);
        assert!(failure["error"].as_str().unwrap().contains(expected));
    }

    assert_eq!(fs::read(asset).unwrap(), published);
    assert_eq!(fs::read(draft).unwrap(), original);
    assert_eq!(fs::read_dir(state.join("sessions")).unwrap().count(), 1);
}

#[test]
fn melody_import_preserves_detected_notes_and_rests() {
    let project = TestProject::create();
    let steps = json!([
        {"command": "session_start", "asset": "reference"},
        {"command": "source_generate", "id": "low", "frequency": 220, "seconds": 0.25},
        {"command": "source_generate", "id": "high", "frequency": 440, "seconds": 0.25},
        {"command": "track_add", "id": "reference"},
        {"command": "clip_add", "id": "low", "track": "reference", "source": "low", "start": 0.2},
        {"command": "clip_add", "id": "high", "track": "reference", "source": "high", "start": 0.6},
        {"command": "session_render"}
    ]);
    replies(project.command("reference", steps, &["--output", "reference.wav"]));
    let import =
        json!({"command": "melody_import", "id": "sung", "location": "reference.wav", "start": 1});
    let steps = json!([
        {"command": "session_start", "asset": "song"},
        import,
        {"command": "session_inspect"}
    ]);
    let result = replies(project.command("draft", steps, &[]));
    let notes = &result[1]["result"]["provenance"]["notes"];
    assert_eq!(notes.as_array().unwrap().len(), 2);
    assert_eq!(notes[0]["midi"], 57);
    assert_eq!(notes[1]["midi"], 69);
    let rest = notes[1]["start"].as_f64().unwrap() - notes[0]["duration"].as_f64().unwrap();
    assert!(rest > 0.1 && rest < 0.2);

    let asset = &result[2]["result"]["asset"];
    assert_eq!(asset["tracks"][0]["clips"][0]["start"], 1.0);
    assert!(!project.command("draft", import, &[]).status.success());
    let draft = replies(project.command("draft", json!({"command": "session_inspect"}), &[]));
    assert_eq!(draft[0], result[2]);
    replies(project.command(
        "draft",
        json!({"command": "session_render"}),
        &["--output", "melody.wav"],
    ));
}

#[test]
fn viewer_reads_snapshots_and_rejects_writes() {
    let project = TestProject::create();
    let start = json!({"command": "session_start", "asset": "pickup"});
    replies(project.command("draft", start, &[]));
    let mut viewer = TestChild(
        Command::new(env!("CARGO_BIN_EXE_atk-audio"))
            .arg("--headless")
            .current_dir(project.0.parent().unwrap())
            .args(["--port", "0"])
            .arg(project.0.file_name().unwrap())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut address = String::new();
    BufReader::new(viewer.0.stdout.take().unwrap())
        .read_line(&mut address)
        .unwrap();
    let address = address.trim().split("http://").last().unwrap();

    let mut events = open_event_stream(address);
    let page = request(address, "GET / HTTP/1.1\r\n\r\n");
    assert!(page.contains("/viewer.mjs"));
    assert!(page.contains(r#"aria-label="Record audio""#));
    assert!(request(address, "GET /tune.mjs HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 200"));
    let snapshot = request(address, "GET /api/sessions/draft HTTP/1.1\r\n\r\n");
    assert!(snapshot.starts_with("HTTP/1.1 200"));
    assert!(snapshot.contains("\"baseRevision\":0"));
    let tag = snapshot
        .lines()
        .find_map(|line| line.strip_prefix("ETag: "))
        .unwrap();
    let cached = request(
        address,
        &format!("GET /api/sessions/draft HTTP/1.1\r\nIf-None-Match: {tag}\r\n\r\n"),
    );
    assert!(cached.starts_with("HTTP/1.1 304"));

    let rejected = request(
        address,
        "POST /api/sessions/draft HTTP/1.1\r\nContent-Length: 0\r\n\r\n",
    );
    assert!(rejected.starts_with("HTTP/1.1 405"));
    assert_eq!(
        snapshot,
        request(address, "GET /api/sessions/draft HTTP/1.1\r\n\r\n")
    );

    replies(project.command("draft", json!({"command": "session_publish"}), &[]));
    let mut event = String::new();
    events.read_line(&mut event).unwrap();
    assert_eq!(event, "event: change\n");
    let published = request(address, "GET /api/assets/pickup HTTP/1.1\r\n\r\n");
    assert!(published.starts_with("HTTP/1.1 200"));
    assert!(published.contains("\"revision\":1"));

    drop(events);
    replies(project.command(
        "second",
        json!({"command": "session_start", "asset": "new"}),
        &[],
    ));
    let _reconnected = open_event_stream(address);
    let project = request(address, "GET /api/project HTTP/1.1\r\n\r\n");
    assert!(project.contains("\"id\":\"second\""));
}

fn open_event_stream(address: &str) -> BufReader<TcpStream> {
    let mut stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(3)))
        .unwrap();
    stream
        .write_all(b"GET /api/events HTTP/1.1\r\n\r\n")
        .unwrap();
    let mut reader = BufReader::new(stream);
    let mut headers = String::new();
    for line in reader.by_ref().lines() {
        let line = line.unwrap();
        if line.is_empty() {
            break;
        }
        headers.push_str(&line);
    }
    assert!(headers.starts_with("HTTP/1.1 200"));
    assert!(headers.contains("Content-Type: text/event-stream"));
    let mut ready = String::new();
    reader.read_line(&mut ready).unwrap();
    assert_eq!(ready, ": connected\n");
    ready.clear();
    reader.read_line(&mut ready).unwrap();
    assert_eq!(ready, "\n");
    reader
}

fn request(address: &str, input: &str) -> String {
    let mut stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(3)))
        .unwrap();
    stream.write_all(input.as_bytes()).unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response
}

#[test]
fn draft_edits_advance_the_draft_revision() {
    let project = TestProject::create();
    let start = json!({"command": "session_start", "asset": "pickup"});
    replies(project.command("draft", start, &[]));
    let track = json!({"command": "track_add", "id": "main"});
    replies(project.command("draft", track.clone(), &[]));
    assert!(!project.command("draft", track, &[]).status.success());

    let draft = replies(project.command("draft", json!({"command": "session_inspect"}), &[]));
    assert_eq!(draft[0]["result"]["draftRevision"], 1);
    assert_eq!(draft[0]["result"]["baseRevision"], 0);
}
