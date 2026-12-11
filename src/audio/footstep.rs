use super::struck_object::{Mode, seed};
use super::synthesis::random;
use super::*;
use std::f64::consts::{PI, TAU};

fn between(state: &mut u32, low: f64, high: f64) -> f64 {
    low + (high - low) * (0.5 + 0.5 * random(state))
}

// Band-limited friction with a separate rise and decay for each contact.
fn noise_burst(samples: &mut [f32], state: &mut u32, start: f64, decay: f64, low_hz: f64, high_hz: f64, gain: f64) {
    let offset = (start * RATE).round() as usize;
    let frames = (decay * 7. * RATE).ceil() as usize;
    let low_coefficient = 1. - (-TAU * low_hz / RATE).exp();
    let high_coefficient = 1. - (-TAU * high_hz / RATE).exp();
    let release = (-1. / (decay * RATE)).exp();
    let attack = (-1. / (decay * RATE * 0.12)).exp();
    let mut low = 0.;
    let mut high = 0.;
    let mut tail = 1.;
    let mut onset = 1.;
    for sample in samples.iter_mut().skip(offset).take(frames) {
        let noise = random(state);
        high += high_coefficient * (noise - high);
        low += low_coefficient * (high - low);
        *sample += ((high - low) * tail * (1. - onset) * gain) as f32;
        tail *= release;
        onset *= attack;
    }
}

fn gravel(samples: &mut [f32], state: &mut u32, toe: f64, lift: f64, weight: f64) -> usize {
    let mut count = 0;
    // Stones shift in clusters as the heel lands, weight rolls forward and the sole lifts.
    for (start, spread, strength, grains) in [(0., toe * 0.55, 1., 12), (toe, (lift - toe) * 0.7, 0.82, 15), (lift, 0.065, 0.38, 7)] {
        let strikes = grains + (weight * grains as f64 * 0.65).round() as usize;
        for _ in 0..strikes {
            let position = between(state, 0., 1.).powf(1.6);
            let decay = between(state, 0.0015, 0.009);
            let low_hz = between(state, 450., 2400.);
            let high_hz = low_hz * between(state, 1.8, 4.);
            let level = strength * between(state, 0.12, 0.58) * (1. - 0.55 * position);
            noise_burst(samples, state, start + position * spread, decay, low_hz, high_hz, level);
        }
        count += strikes;
    }
    noise_burst(samples, state, toe * 0.45, (lift - toe) * 0.48, 550., 4700., 0.19);
    count
}

fn pressure_pulse(force: &mut [f32], start: f64, width: f64, strength: f64) {
    let offset = (start * RATE).round() as usize;
    let frames = (width * RATE).round().max(2.) as usize;
    for (frame, sample) in force.iter_mut().skip(offset).take(frames).enumerate() {
        let phase = PI * (frame + 1) as f64 / (frames + 1) as f64;
        *sample += (strength * phase.sin().powi(2) * 2. / (frames + 1) as f64) as f32;
    }
}

fn floorboards(samples: &mut [f32], state: &mut u32, toe: f64, lift: f64, weight: f64) -> usize {
    let mut force = vec![0.; samples.len()];
    pressure_pulse(&mut force, 0., 0.0038 - 0.0014 * weight, 0.95);
    pressure_pulse(&mut force, toe, 0.0055 - 0.002 * weight, 0.52);
    noise_burst(samples, state, 0., 0.009, 380., 3600., 0.48);
    noise_burst(samples, state, toe, 0.008, 650., 3100., 0.34);

    // Uneven stick-slip impulses drive the same short, damped board modes as the shoe.
    let mut slip = toe * between(state, 0.58, 0.86);
    let mut count = 0;
    while slip < lift + 0.035 {
        let position = ((slip - toe * 0.5) / (lift + 0.035 - toe * 0.5)).clamp(0., 1.);
        let pressure = (PI * position).sin();
        let strength = pressure * between(state, 0.018, 0.08) * (0.6 + weight);
        pressure_pulse(&mut force, slip, 0.00075, strength);
        noise_burst(samples, state, slip, 0.0021, 950., 3900., strength * 1.8);
        slip += between(state, 0.003, 0.010) * (1.35 - 0.75 * pressure);
        count += 1;
    }

    let board_size = between(state, 0.94, 1.06);
    let mut modes = [(92., 0.049, 0.48), (176., 0.032, 0.29), (315., 0.019, 0.19), (618., 0.011, 0.11)]
        .map(|(frequency, decay, gain)| Mode::new(frequency * board_size, decay, gain));
    for (sample, impulse) in samples.iter_mut().zip(force) {
        let resonance: f64 = modes.iter_mut().map(|mode| mode.advance(f64::from(impulse))).sum();
        *sample += resonance as f32;
    }
    count
}

pub(super) fn generate(command: &Value) -> Result<(Audio, Value)> {
    if ["wave","partials","frequency","endFrequency","attack","release","am","harmonics","strike","component","modes","hardness","damping"].iter().any(|field| command.get(*field).is_some()) {
        return Err("The footstep instrument uses surface, gait and weight to set articulation".into());
    }
    let surface = command["surface"].as_str().ok_or("Provide a footstep surface: gravel or floorboards")?;
    if !matches!(surface, "gravel" | "floorboards") {
        return Err("Footstep surface must be gravel or floorboards".into());
    }
    let gait = option_str(command, "gait", "walk")?;
    let (roll, unload, duration) = match gait {
        "walk" => (0.105, 0.245, 0.65),
        "run" => (0.052, 0.130, 0.45),
        _ => return Err("Footstep gait must be walk or run".into()),
    };
    let weight = number(command, "weight", 0.5, 0., 1.)?;
    let gain = number(command, "gain", 0.8, 0., 1.)?;
    let seconds = number(command, "seconds", duration, 0.05, 2.)?;
    let initial_seed = seed(command)?;
    let mut state = initial_seed;

    let tempo = between(&mut state, 0.88, 1.12);
    let toe = roll * tempo * (0.95 + 0.1 * weight);
    let lift = unload * tempo;
    let frames = (seconds * RATE).round() as usize;
    let natural_frames = (duration * RATE).round() as usize;
    let mut samples = vec![0.; frames.max(natural_frames)];
    let body_gain = 1.0 + 1.5 * weight;
    let body_decay = 0.020 + 0.011 * weight;
    noise_burst(&mut samples, &mut state, 0., body_decay, 38., 230., body_gain);
    noise_burst(&mut samples, &mut state, toe, body_decay * 0.65, 70., 340., body_gain * 0.54);
    let events = match surface {
        "gravel" => gravel(&mut samples, &mut state, toe, lift, weight),
        _ => floorboards(&mut samples, &mut state, toe, lift, weight),
    };

    let level = gain * (0.50 + 0.50 * weight);
    let fade = 0.005 * RATE;
    samples.truncate(frames);
    for (frame, sample) in samples.iter_mut().enumerate() {
        let end = ((frames - 1 - frame) as f64 / fade).min(1.);
        *sample = (f64::from(*sample).tanh() * level * end) as f32;
    }
    let settings = json!({"instrument":"footstep","surface":surface,"gait":gait,"weight":weight,"gain":gain,"seed":initial_seed,
        "seconds":seconds,"toeSeconds":toe,"liftSeconds":lift,"surfaceEvents":events});
    Ok((Audio { channels: vec![samples], rate: RATE }, settings))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn footstep_source_changes_material_gait_and_weight_reproducibly() {
        let mut command = json!({"command":"source_generate","instrument":"footstep","id":"step","surface":"gravel","seed":42});
        let (gravel, gravel_bytes) = source(&command).unwrap();
        assert_eq!(gravel_bytes, source(&command).unwrap().1);
        let settings = &gravel["provenance"]["settings"];
        assert!(settings["surfaceEvents"].as_u64().unwrap() > 30);
        assert!(settings["liftSeconds"].as_f64() > settings["toeSeconds"].as_f64());

        command["seed"] = json!(43);
        assert_ne!(gravel_bytes, source(&command).unwrap().1);
        command["seed"] = json!(42);
        command["surface"] = json!("floorboards");
        let (_, floor_bytes) = source(&command).unwrap();
        assert_ne!(gravel_bytes, floor_bytes);
        let brightness = |bytes: &[u8]| {
            let audio = decode(bytes).unwrap();
            let samples = &audio.channels[0];
            let delta: f32 = samples.windows(2).map(|pair| (pair[1] - pair[0]).powi(2)).sum();
            delta / samples.iter().map(|sample| sample * sample).sum::<f32>()
        };
        assert!(brightness(&gravel_bytes) > 2. * brightness(&floor_bytes));

        command["gait"] = json!("run");
        let (running, _) = source(&command).unwrap();
        assert!(running["provenance"]["settings"]["toeSeconds"].as_f64() < settings["toeSeconds"].as_f64());
        command["weight"] = json!(0.);
        let soft = generate(&command).unwrap().0;
        command["weight"] = json!(1.);
        let heavy = generate(&command).unwrap().0;
        for audio in [&soft, &heavy] {
            assert!(audio.channels[0].iter().all(|value| value.is_finite() && value.abs() < 1.));
        }
        let energy = |audio: &Audio| audio.channels[0].iter().map(|value| value * value).sum::<f32>();
        assert!(energy(&heavy) > energy(&soft));
        command["seconds"] = json!(0.08);
        let short = generate(&command).unwrap().0;
        assert_eq!(short.channels[0][..3500], heavy.channels[0][..3500]);
        assert_eq!(short.channels[0].last(), Some(&0.));
        command["surface"] = json!("unknown");
        assert!(source(&command).is_err());
    }
}
