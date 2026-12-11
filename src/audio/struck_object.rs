use super::*;
use std::f64::consts::{PI, TAU};

pub(super) struct Mode {
    feedback: f64,
    loss_squared: f64,
    drive: f64,
    last: f64,
    previous: f64,
}

impl Mode {
    pub(super) fn new(frequency: f64, decay: f64, gain: f64) -> Self {
        let loss = (-1. / (decay * RATE)).exp();
        let angle = TAU * frequency / RATE;
        Self { feedback: 2. * loss * angle.cos(), loss_squared: loss * loss, drive: gain * angle.sin(), last: 0., previous: 0. }
    }

    pub(super) fn advance(&mut self, force: f64) -> f64 {
        let next = self.feedback * self.last - self.loss_squared * self.previous + self.drive * force;
        self.previous = self.last;
        self.last = next;
        next
    }
}

pub(super) fn seed(command: &Value) -> Result<u32> {
    match command.get("seed") {
        None => Ok(1),
        Some(value) => value.as_u64().and_then(|seed| u32::try_from(seed).ok()).ok_or_else(|| "seed must be an unsigned 32-bit integer".into()),
    }
}

pub(super) fn generate(command: &Value) -> Result<(Audio, Value)> {
    if ["wave", "partials", "am", "harmonics", "attack", "release", "endFrequency"].iter().any(|field| command.get(*field).is_some()) {
        return Err("The struck-object voice uses contact hardness, damping and modes for articulation".into());
    }
    let frequency = number(command, "frequency", 880., 1., 20000.)?;
    let seconds = number(command, "seconds", 1.5, 0.001, 120.)?;
    let strike = number(command, "strike", 0.5, 0., 1.)?;
    let hardness = number(command, "hardness", 0.5, 0., 1.)?;
    let damping = number(command, "damping", 0.5, 0., 1.)?;
    let gain = number(command, "gain", 0.7, 0., 1.)?;
    let seed = seed(command)?;
    let component = option_str(command, "component", "mix")?;
    if !matches!(component, "mix" | "contact" | "body") {
        return Err("component must be mix, contact or body".into());
    }

    let definitions = if let Some(value) = command.get("modes") {
        value.as_array().filter(|modes| (1..=32).contains(&modes.len())).ok_or("Provide 1 to 32 modes")?.clone()
    } else {
        [(1., 1., 0.24), (2.72, 0.54, 0.15), (4.18, 0.26, 0.08), (6.43, 0.10, 0.04)]
            .iter().filter(|(ratio, _, _)| frequency * ratio <= 20000.)
            .map(|(ratio, weight, decay)| json!({"frequency":frequency * ratio,"gain":weight,"decay":decay})).collect()
    };
    let mut modes = Vec::new();
    let mut resolved = Vec::new();
    let mut state = seed;
    let mut sum_gain = 0.;
    for definition in &definitions {
        let hz = number(definition, "frequency", f64::NAN, 1., 20000.)?;
        let weight = number(definition, "gain", 1., 0., 1.)?;
        let decay = number(definition, "decay", 0.2, 0.001, 120.)?;
        let effective_decay = decay * 4f64.powf(0.5 - damping);
        let effective_gain = weight * (1. + 0.08 * super::synthesis::random(&mut state));
        modes.push(Mode::new(hz, effective_decay, effective_gain));
        resolved.push(json!({"frequency":hz,"gain":effective_gain,"decay":effective_decay}));
        sum_gain += effective_gain;
    }

    // A finite contact pulse excites every mode. Its duration controls how much high-frequency energy survives.
    let softness = (1. - hardness) * (1. - 0.45 * strike);
    let contact_seconds = (0.00012 + 0.0014 * softness * softness) * (1. + 0.06 * super::synthesis::random(&mut state));
    let contact_frames = (contact_seconds * RATE).round() as usize;
    let mut contact = Vec::with_capacity(contact_frames);
    let mut total_force = 0.;
    for frame in 0..contact_frames {
        let position = (frame + 1) as f64 / (contact_frames + 1) as f64;
        let envelope = (PI * position).sin().powi(2);
        let force = envelope * (1. + 0.2 * super::synthesis::random(&mut state));
        contact.push(force);
        total_force += force;
    }

    let frames = (seconds * RATE).round() as usize;
    let level = gain * (0.25 + 0.75 * strike);
    let fade_frames = (0.005 * RATE).min(frames as f64 * 0.1);
    let mut samples = Vec::with_capacity(frames);
    for frame in 0..frames {
        let force = contact.get(frame).copied().unwrap_or_default();
        let impulse = force / total_force;
        let body = modes.iter_mut().map(|mode| mode.advance(impulse)).sum::<f64>() / sum_gain.max(1.);
        let contact_sample = force * 0.15;
        let body_sample = body * 0.8;
        let sample = match component {
            "contact" => contact_sample,
            "body" => body_sample,
            _ => contact_sample + body_sample,
        };
        let fade = ((frames - 1 - frame) as f64 / fade_frames).min(1.);
        samples.push((sample * level * fade) as f32);
    }

    let settings = json!({"instrument":"struck-object","frequency":frequency,"seconds":seconds,"strike":strike,
        "hardness":hardness,"damping":damping,"gain":gain,"seed":seed,"component":component,
        "modes":definitions,"resolvedModes":resolved,"contactFrames":contact_frames});
    Ok((Audio { channels: vec![samples], rate: RATE }, settings))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contact_drives_the_body_and_stems_recombine() {
        let mut command = json!({"seconds":0.2,"hardness":0.7,"seed":173});
        let (mix, settings) = generate(&command).unwrap();
        command["component"] = json!("contact");
        let (contact, _) = generate(&command).unwrap();
        command["component"] = json!("body");
        let (body, _) = generate(&command).unwrap();
        let end = settings["contactFrames"].as_u64().unwrap() as usize;
        assert!(contact.channels[0][end..].iter().all(|sample| *sample == 0.));
        assert!(body.channels[0][end..].iter().any(|sample| sample.abs() > 0.01));
        for ((mix, contact), body) in mix.channels[0].iter().zip(&contact.channels[0]).zip(&body.channels[0]) {
            assert!((mix - contact - body).abs() < 1e-6);
        }

        command["hardness"] = json!(0.1);
        let (_, softer) = generate(&command).unwrap();
        assert!(softer["contactFrames"].as_u64() > settings["contactFrames"].as_u64());
        command["damping"] = json!(1.);
        let (damped, _) = generate(&command).unwrap();
        command["damping"] = json!(0.);
        let (ringing, _) = generate(&command).unwrap();
        let tail_energy = |audio: Audio| audio.channels[0][4800..].iter().map(|sample| sample * sample).sum::<f32>();
        assert!(tail_energy(damped) < tail_energy(ringing));
    }
}
