use serde_json::{Value, json};
use std::{f64::consts::TAU, fs, path::Path, process::Command};

struct Project(std::path::PathBuf);
impl Project {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "atk-audio-tokens-{}",
            atk_audio::project::unique_name()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn analyze(&self, format: &str, name: &str) -> Value {
        let input = json!({"command":"audio_analyze","format":format,"scope":"wav","location":name,"hopMs":25});
        let output = Command::new(env!("CARGO_BIN_EXE_atk-audio-cli"))
            .current_dir(&self.0)
            .args(["--command", &input.to_string()])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()["result"].clone()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn wav(path: &Path, sample: impl Fn(usize, f64) -> f64) {
    const RATE: u32 = 48000;
    let size = RATE * 2;
    let mut out = b"RIFF".to_vec();
    out.extend((size + 36).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(RATE.to_le_bytes());
    out.extend((RATE * 2).to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend(size.to_le_bytes());
    for i in 0..RATE as usize {
        out.extend(((sample(i, i as f64 / f64::from(RATE)) * 32767.).round() as i16).to_le_bytes());
    }
    fs::write(path, out).unwrap();
}

#[test]
fn wav_tokens_find_transients_and_keep_legacy_features() {
    let project = Project::new();
    wav(&project.0.join("hits.wav"), |i, t| {
        let click = if i == 9600 { 0.85 } else { 0. };
        let x = t - 0.6;
        click
            + if x >= 0. {
                0.7 * (-x / 0.040).exp() * (TAU * 390. * x).cos()
            } else {
                0.
            }
    });
    let original = fs::read(project.0.join("hits.wav")).unwrap();
    let tokens = project.analyze("tokens", "hits.wav");
    assert_eq!(tokens["schemaVersion"], 1);
    assert_eq!(tokens["source"]["wavSha256"].as_str().unwrap().len(), 64);
    let events = tokens["inferred"]["transients"].as_array().unwrap();
    assert_eq!(events.len(), 2, "{events:?}");
    for (entry, expected) in events.iter().zip([0.2, 0.6]) {
        assert!(
            (entry["time"].as_f64().unwrap() - expected).abs() <= 0.004,
            "{entry}"
        );
    }
    let tail = events[1]["tailBelow20DbTime"].as_f64().unwrap();
    assert!((0.67..0.73).contains(&tail), "{tail}");
    let features = project.analyze("features", "hits.wav");
    assert!(features.get("schemaVersion").is_none());
    assert!(features["frames"][0].get("pitch").is_some());
    let mut frames = features["frames"].clone();
    for frame in frames.as_array_mut().unwrap() {
        frame.as_object_mut().unwrap().remove("pitch");
    }
    assert_eq!(frames, tokens["measurements"]["frames"]);
    assert_eq!(fs::read(project.0.join("hits.wav")).unwrap(), original);
    assert!(!project.0.join(".audio").exists());
}

#[test]
fn wav_tokens_track_a_sweep_and_leave_unpitched_frames_unknown() {
    let project = Project::new();
    wav(&project.0.join("sweep.wav"), |_, t| {
        (TAU * (120. * t + 120. * t * t)).sin() * 0.6
    });
    wav(&project.0.join("silence.wav"), |_, _| 0.);
    wav(&project.0.join("noise.wav"), |i, _| {
        let mut x = i as u32;
        x = (x ^ (x >> 16)).wrapping_mul(0x7feb352d);
        x = (x ^ (x >> 15)).wrapping_mul(0x846ca68b);
        f64::from(x ^ (x >> 16)) / f64::from(u32::MAX) - 0.5
    });
    wav(&project.0.join("music.wav"), |_, t| {
        let note = if t < 0.5 { 261.63 } else { 329.63 };
        ((TAU * note * t).sin() + 0.5 * (TAU * 392. * t).sin()) * 0.3
    });
    let sweep = project.analyze("tokens", "sweep.wav");
    let periodic = sweep["inferred"]["periodicity"].as_array().unwrap();
    for i in [8, 20, 32] {
        let t = sweep["measurements"]["frames"][i]["time"].as_f64().unwrap();
        let hz = periodic[i]["fundamentalHz"].as_f64().unwrap();
        assert!((hz - (120. + 240. * t)).abs() < 12., "{hz} at {t}");
    }
    let silence = project.analyze("tokens", "silence.wav");
    assert_eq!(silence["inferred"]["transients"], json!([]));
    for name in ["silence.wav", "noise.wav"] {
        let result = project.analyze("tokens", name);
        assert!(
            result["inferred"]["periodicity"]
                .as_array()
                .unwrap()
                .iter()
                .all(Value::is_null)
        );
    }
    let music = project.analyze("tokens", "music.wav");
    assert_eq!(
        music["measurements"]["frames"].as_array().unwrap().len(),
        40
    );
    assert_ne!(
        music["measurements"]["frames"][6]["centroidHz"],
        music["measurements"]["frames"][26]["centroidHz"]
    );
}
