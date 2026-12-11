use super::*;

pub(super) fn timeline(
    a: &Audio,
    first: usize,
    last: usize,
    mut frames: Vec<Value>,
    meta: &mut Value,
) {
    let periodicity: Vec<_> = frames
        .iter_mut()
        .map(|frame| {
            frame
                .as_object_mut()
                .unwrap()
                .remove("pitch")
                .unwrap_or(Value::Null)
        })
        .collect();
    let mut transients = onsets(a, first, last);
    let hop = ((a.rate * 0.002).round() as usize).max(1);
    for i in 0..transients.len() {
        let frame_at = |event: &Value| (event["time"].as_f64().unwrap() * a.rate).round() as usize;
        let start = frame_at(&transients[i]);
        let attack = transients[i]["attackMs"].as_f64().unwrap() * a.rate / 1000.;
        let peak_hint = start + attack.round() as usize;
        let end = transients
            .get(i + 1)
            .map(frame_at)
            .unwrap_or(last)
            .min(peak_hint + (a.rate * 0.5).round() as usize);
        let threshold = transients[i]["peakRmsDbfs"].as_f64().unwrap() - 20.;
        let mut run = 0;
        let mut tail = None;
        for frame in (peak_hint.saturating_add(hop)..end).step_by(hop) {
            if frame + hop > end {
                break;
            }
            if levels(a, frame, frame + hop).1 <= threshold {
                run += 1;
                if run == 3 {
                    tail = Some(round((frame - 2 * hop) as f64 / a.rate, 6));
                    break;
                }
            } else {
                run = 0;
            }
        }
        transients[i]["tailBelow20DbTime"] = json!(tail);
    }
    meta["schemaVersion"] = json!(1);
    meta["transientHopSeconds"] = json!(hop as f64 / a.rate);
    meta["measurements"] = json!({"frames":frames});
    meta["inferred"] = json!({"periodicity":periodicity,"transients":transients});
}
