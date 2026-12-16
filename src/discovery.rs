use serde_json::json;
use std::path::Path;

pub fn interfaces() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(2);
    let session = args.next().ok_or("expected --interfaces SESSION")?;
    if args.next().is_some()
        || session.is_empty()
        || session == "."
        || session == ".."
        || session.contains(['/', '\\', ':'])
    {
        return Err("expected a single session name".into());
    }
    let root = std::env::current_dir()?.canonicalize()?;
    let path = root
        .join(format!(".audio/sessions/{session}.json"))
        .canonicalize()?;
    if !path.starts_with(&root) {
        return Err("session outside project".into());
    }
    let data: serde_json::Value = serde_json::from_slice(&std::fs::read(path)?)?;
    let mut entries = Vec::new();
    fn rows(value: &serde_json::Value) -> impl Iterator<Item = &serde_json::Value> {
        value.as_array().into_iter().flatten()
    }
    for (key, kind) in [
        ("tracks", "track"),
        ("controls", "control"),
        ("sources", "source"),
    ] {
        for row in rows(&data["asset"][key]) {
            entries.push(json!({"kind":kind,"id":row["id"],"name":row["name"]}));
        }
    }
    println!(
        "{}",
        json!({"schema":1,"resource":format!("atk://audio/audio-{session}"),"entries":entries,"revision":data["draftRevision"]})
    );
    Ok(())
}

pub fn discover() -> Result<(), Box<dyn std::error::Error>> {
    let mut assets = Vec::new();
    let root = std::env::current_dir()?.canonicalize()?;
    let dir = Path::new(".audio/sessions");
    if dir.is_dir() && !dir.is_symlink() && dir.canonicalize()?.starts_with(&root) {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let Some(session) = name.strip_suffix(".json") else {
                continue;
            };
            if session.is_empty() || entry.path().is_symlink() {
                continue;
            }
            let path = entry.path();
            if !path.is_file() || path.is_symlink() || !path.canonicalize()?.starts_with(&root) {
                continue;
            }
            let uses = std::collections::BTreeSet::<String>::new();

            assets.push(json!({"id":format!("audio-{session}"),"path":path.to_string_lossy().replace('\\',"/"),"session":session,"kind":"session","uses":uses}));
        }
    }
    assets.sort_by_key(|a| a["id"].as_str().unwrap_or_default().to_owned());
    println!("{}", json!({"schema":1,"tool":"audio","assets":assets}));
    Ok(())
}
