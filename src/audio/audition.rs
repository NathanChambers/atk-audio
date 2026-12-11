use super::*;
use crate::edits;
use std::collections::HashMap;

/// Both phrases become ordinary clips so a seek, native export or viewer reload
/// always auditions the same takes at the same levels.
pub fn create_audition(project: &Project, asset: &mut Value, command: &Value) -> Result<Value> {
    let id = command["id"].as_str().ok_or("Provide an audition track ID")?;
    validate_id(id)?;
    let hits = command["hits"].as_array().ok_or("Provide a hits array")?;
    if !(1..=128).contains(&hits.len()) {
        return Err("Provide 1..128 paired hits".into());
    }
    let seed = command.get("seed").map_or(Some(1), Value::as_u64).and_then(|n| u32::try_from(n).ok()).ok_or("seed must be an unsigned 32-bit integer")?;
    let gap = number(command, "gap", 0.5, 0., 10.)?;
    let order = if seed.wrapping_mul(2654435761) >> 31 == 0 { ["a", "b"] } else { ["b", "a"] };
    let mut sources = HashMap::new();
    let mut decoded_frames = 0usize;
    let mut seconds = 0f64;
    for hit in hits {
        let start = number(hit, "start", f64::NAN, 0., 60.)?;
        for key in order {
            let source = find(asset, "sources", &hit[key])?;
            let source_id = source["id"].as_str().ok_or("Missing source ID")?;
            seconds = seconds.max(start + num(source, "duration"));
            if !sources.contains_key(source_id) {
                let path = project.source_path(source["hash"].as_str().ok_or("Invalid source hash")?)?;
                let audio = decode(&fs::read(path)?)?;
                decoded_frames += audio.channels.len() * audio.channels[0].len();
                if decoded_frames > 32_000_000 {
                    return Err("Audition exceeds 32 million decoded samples".into());
                }
                sources.insert(source_id.to_owned(), audio);
            }
        }
    }
    let phrase_frames = (seconds * RATE).ceil();
    let phrase_seconds = phrase_frames / RATE;
    let second_start = (phrase_frames + (gap * RATE).round()) / RATE;
    if second_start + phrase_seconds > 120. {
        return Err("Comparison must fit within 120 seconds".into());
    }

    let mut phrases = Vec::new();
    let mut levels = Vec::new();
    for (side, key) in order.iter().enumerate() {
        let mut phrase = json!({"tracks":[],"sources":asset["sources"]});
        edits::edit(&mut phrase, &json!({"command":"track_add","id":id}))?;
        for (index, hit) in hits.iter().enumerate() {
            let gain = number(hit, "gain", 1., 0., 4.)?;
            let clip = json!({"command":"clip_add","track":id,"id":format!("{id}-{}-{}",side+1,index+1),
                "name":format!("Phrase {} hit {}",side+1,index+1),"source":hit[*key],"start":hit["start"],"gain":gain});
            edits::edit(&mut phrase, &clip)?;
        }
        let audio = mixer::mix(&phrase, &sources, phrase_seconds, &[], false)?;
        let mut energy = 0.;
        let mut peak = 0f64;
        for sample in audio.channels.iter().flatten() {
            let value = f64::from(*sample);
            energy += value * value;
            peak = peak.max(value.abs());
        }
        if energy <= 0. {
            return Err("Cannot level-match a silent comparison phrase".into());
        }
        levels.push((energy.sqrt(), peak));
        phrases.push(phrase["tracks"][0]["clips"].take());
    }

    let target = levels[0].0.min(levels[1].0);
    let mut gains = [target / levels[0].0, target / levels[1].0];
    let headroom = 1f64.max(gains[0] * levels[0].1).max(gains[1] * levels[1].1);
    let track = edits::edit(asset, &json!({"command":"track_add","id":id,"name":command["name"]}))?;
    for (side, clips) in phrases.iter().enumerate() {
        gains[side] /= headroom;
        for clip in clips.as_array().unwrap() {
            let mut request = clip.clone();
            request["command"] = json!("clip_add");
            request["track"] = track["id"].clone();
            request["gain"] = json!(num(clip, "gain") * gains[side]);
            if side == 1 {
                request["start"] = json!(second_start + num(clip, "start"));
            }
            edits::edit(asset, &request)?;
        }
    }
    let receipt = json!({"seed":seed,"order":order,"phraseGains":gains,"phraseSeconds":phrase_seconds,
        "secondStart":second_start,"sampleRate":RATE,"hits":hits});
    let saved = asset["tracks"].as_array_mut().unwrap().last_mut().unwrap();
    saved["audition"] = receipt.clone();
    Ok(json!({"track":id,"audition":receipt}))
}
