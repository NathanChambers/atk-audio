use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::{Result, project::Project};

const TOOL: &str = "atk-audio";
const LIVE_SECONDS: u64 = 120;
static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn directory(project: &Project, saved: bool) -> Result<PathBuf> {
    let root = &project.root;
    if saved {
        return Ok(root.join(".atk-viewer/atk-audio"));
    }

    let mut hasher = DefaultHasher::new();
    root.canonicalize()?.hash(&mut hasher);
    Ok(std::env::temp_dir()
        .join(format!("{TOOL}-viewer"))
        .join(format!("{:016x}", hasher.finish())))
}

fn capture_path(project: &Project, saved: bool, id: &str) -> Result<PathBuf> {
    let valid = id.len() == 36
        && id.bytes().enumerate().all(|(index, byte)| {
            if matches!(index, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        });
    if !valid {
        return Err("Expected a viewer capture UUID".into());
    }
    Ok(directory(project, saved)?.join(format!("{id}.json")))
}

fn read(path: &Path) -> Result<Value> {
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

fn expired(capture: &Value) -> bool {
    now().saturating_sub(capture["updated_unix_seconds"].as_u64().unwrap_or(0)) > LIVE_SECONDS
}

fn list(project: &Project, saved: bool) -> Result<Vec<Value>> {
    let folder = directory(project, saved)?;
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut captures = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        let Ok(capture) = read(&path) else { continue };
        if !saved && expired(&capture) {
            continue;
        }
        captures.push(json!({
            "id":capture["id"], "name":capture["name"], "tool":TOOL,
            "session":capture["context"]["session"], "mode":capture["context"]["mode"],
            "updated_unix_seconds":capture["updated_unix_seconds"],
            "last_interaction_unix_ms":capture["context"]["last_interaction_unix_ms"]
        }));
    }
    captures.sort_by(|a, b| {
        (b["updated_unix_seconds"].as_u64(), b["id"].as_str())
            .cmp(&(a["updated_unix_seconds"].as_u64(), a["id"].as_str()))
    });
    Ok(captures)
}

fn get(project: &Project, saved: bool, id: Option<&str>) -> Result<Value> {
    let captures;
    let id = if let Some(id) = id {
        id
    } else {
        captures = list(project, saved)?;
        match captures.as_slice() {
            [capture] => capture["id"].as_str().ok_or("Viewer session has no ID")?,
            [] => return Err("No viewer sessions are available".into()),
            _ => {
                return Err(
                    "Multiple viewer sessions are available. List them and specify an ID".into(),
                );
            }
        }
    };

    let mut capture = read(&capture_path(project, saved, id)?)?;
    if !saved && expired(&capture) {
        return Err("Viewer context has expired".into());
    }
    let current = revision(project, &capture["context"]).ok();
    let captured = capture["context"].get("revision");
    capture["stale"] = json!(current.as_ref().zip(captured).is_none_or(|(a, b)| a != b));
    Ok(capture)
}

pub fn execute(project: &Project, command: &Value) -> Result<Value> {
    let id = command["id"].as_str();
    match command["command"].as_str() {
        Some("list_viewer_sessions") => Ok(json!(list(project, false)?)),
        Some("viewer_context") => {
            if command.get("id").is_some() && id.is_none() {
                return Err("Viewer session ID must be a string".into());
            }
            get(project, false, id)
        }
        Some("list_viewer_snapshots") => Ok(json!(list(project, true)?)),
        Some("viewer_snapshot") => get(project, true, Some(id.ok_or("Snapshot ID is required")?)),
        _ => Err("Unknown viewer capture command".into()),
    }
}

fn replace(path: &Path, bytes: &[u8]) -> Result<()> {
    let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let staged = path.with_extension(format!("{}-{sequence}.tmp", std::process::id()));
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&staged)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&staged, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(staged);
    }
    Ok(result?)
}

fn update(project: &Project, request: &Value) -> Result<Value> {
    let id = request["id"]
        .as_str()
        .ok_or("Viewer capture ID is required")?;
    let action = request["action"].as_str();
    let saved = matches!(action, Some("save" | "delete"));
    let path = capture_path(project, saved, id)?;
    if matches!(action, Some("delete" | "retire")) {
        match fs::remove_file(path) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        return Ok(json!({"id":id}));
    }
    if !matches!(action, Some("publish" | "save")) {
        return Err("Unknown viewer capture action".into());
    }

    let mut context = request["context"].clone();
    if !context.is_object() || !context["mode"].is_string() {
        return Err("Expected viewer context with a session and mode".into());
    }
    let capture_revision = context["revision"].clone();
    revision(project, &context)?;
    if capture_revision.is_null() {
        return Err("Viewer context requires a revision".into());
    }
    context["tool"] = json!(TOOL);
    context["schema_version"] = json!(1);

    let mut name = None;
    if saved {
        let supplied = request["name"].as_str().unwrap_or_default().trim();
        if supplied.chars().count() > 80 || supplied.chars().any(char::is_control) {
            return Err("Snapshot name must be 80 printable characters or fewer".into());
        }
        name = Some(if supplied.is_empty() {
            "Snapshot"
        } else {
            supplied
        });
    }
    fs::create_dir_all(path.parent().ok_or("Invalid capture directory")?)?;
    let capture = json!({"id":id,"updated_unix_seconds":now(),"name":name,"context":context});
    replace(&path, &serde_json::to_vec(&capture)?)?;
    Ok(json!({"id":id}))
}

pub fn http(
    project: &Project,
    method: &str,
    query: &str,
    headers: &BTreeMap<String, String>,
    port: u16,
    local_peer: bool,
    body: &mut impl Read,
) -> (&'static str, String) {
    let host = headers.get("host").map(String::as_str).unwrap_or_default();
    let local_host = host == format!("127.0.0.1:{port}") || host == format!("localhost:{port}");
    if !local_peer || !local_host {
        return (
            "403 Forbidden",
            json!({"error":"Use the local viewer address"}).to_string(),
        );
    }

    let result: Result<Value> = (|| match method {
        "GET" => {
            let id = query.strip_prefix("id=");
            match id {
                Some(id) => get(project, true, Some(id)),
                None => Ok(json!(list(project, true)?)),
            }
        }
        "POST" => {
            let origin = format!("http://{host}");
            if headers.get("origin") != Some(&origin)
                || headers
                    .get("content-type")
                    .and_then(|value| value.split(';').next())
                    != Some("application/json")
                || headers.contains_key("transfer-encoding")
            {
                return Err("Expected a same-origin JSON request".into());
            }
            let length: usize = headers
                .get("content-length")
                .ok_or("Missing content length")?
                .parse()?;
            if length > 12_000 {
                return Err("Viewer context is too large".into());
            }
            let mut bytes = vec![0; length];
            body.read_exact(&mut bytes)?;
            update(project, &serde_json::from_slice(&bytes)?)
        }
        _ => Err("Unsupported viewer capture method".into()),
    })();

    match result {
        Ok(value) => ("200 OK", value.to_string()),
        Err(error) => (
            "400 Bad Request",
            json!({"error":error.to_string()}).to_string(),
        ),
    }
}

fn revision(project: &Project, context: &Value) -> Result<Value> {
    let session = context["session"]
        .as_str()
        .ok_or("Audio session is required")?;
    let kind = context["kind"]
        .as_str()
        .ok_or("Audio workspace type is required")?;
    if !matches!(kind, "sessions" | "assets") {
        return Err("Invalid audio workspace type".into());
    }
    let document = project.document(kind, session)?;
    Ok(
        json!({"asset":document["revision"],"base":document["baseRevision"],"draft":document["draftRevision"]}),
    )
}
