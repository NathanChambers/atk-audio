use super::*;

struct Peak {
    bin: usize,
    frequency: f64,
    initial_power: f64,
    prominence: f64,
    points: Vec<(f64, f64)>,
    ended: bool,
}

// Median power in the surrounding bins estimates the local noise/leakage floor.
fn background(powers: &[f64], bin: usize) -> f64 {
    let first = bin.saturating_sub(10);
    let last = (bin + 10).min(powers.len() - 1);
    let mut neighbors = [0.; 20];
    let mut count = 0;
    for (i, &power) in powers[first..=last].iter().enumerate() {
        if (first + i).abs_diff(bin) > 2 {
            neighbors[count] = power;
            count += 1;
        }
    }
    neighbors[..count].sort_unstable_by(f64::total_cmp);
    neighbors[count / 2].max(1e-15)
}

fn find_peaks(powers: &[f64], bin_hz: f64, limit: usize) -> Vec<Peak> {
    let strongest = powers.iter().copied().fold(0., f64::max);
    let mut peaks = Vec::new();
    for bin in 2..powers.len() - 1 {
        let [left, power, right] = [powers[bin - 1], powers[bin], powers[bin + 1]];
        if power < (strongest * 1e-4).max(1e-12) || power <= left || power < right {
            continue;
        }

        let prominence = power / background(powers, bin);
        if prominence < 12. {
            continue;
        }

        let (l, m, r) = (left.max(1e-30).ln(), power.ln(), right.max(1e-30).ln());
        let offset = 0.5 * (l - r) / (l - 2. * m + r);
        let frequency = (bin as f64 + offset) * bin_hz;
        if !(1.0..=20000.).contains(&frequency) {
            continue;
        }

        peaks.push(Peak {
            bin,
            frequency,
            initial_power: power,
            prominence,
            points: Vec::new(),
            ended: false,
        });
    }
    peaks.sort_by(|a, b| b.initial_power.total_cmp(&a.initial_power));
    peaks.truncate(limit);
    peaks
}

fn estimate(peak: &Peak) -> Option<(Value, Value)> {
    let points = &peak.points;
    if points.len() < 4 {
        return None;
    }

    // An exponential amplitude envelope is a straight line in log amplitude.
    let count = points.len() as f64;
    let time_mean = points.iter().map(|v| v.0).sum::<f64>() / count;
    let level_mean = points.iter().map(|v| v.1).sum::<f64>() / count;
    let (mut covariance, mut time_var, mut level_var) = (0., 0., 0.);
    for &(time, level) in points {
        covariance += (time - time_mean) * (level - level_mean);
        time_var += (time - time_mean).powi(2);
        level_var += (level - level_mean).powi(2);
    }
    let slope = covariance / time_var;
    let decay = -1. / slope;
    let drop_db = -slope * (points.last()?.0 - points.first()?.0) * 20. / 10f64.ln();
    if !(0.001..=120.).contains(&decay) || drop_db < 3. {
        return None;
    }

    let fit_quality = covariance.powi(2) / (time_var * level_var);
    if fit_quality < 0.75 {
        return None;
    }

    let confidence = fit_quality * (drop_db / 15.).min(1.) * (peak.prominence.log10() / 2.).min(1.);
    let gain = (level_mean - slope * time_mean).exp().min(1.);
    let partial = json!({
        "frequency":round(peak.frequency, 2), "gain":round(gain, 6), "decay":round(decay, 6),
    });
    let mut mode = partial.clone();
    mode["confidence"] = json!(round(confidence, 3));
    mode["observedDecayDb"] = json!(round(drop_db, 2));
    Some((partial, mode))
}

pub(super) fn fit(a: &Audio, c: &Value, first: usize, last: usize, meta: &mut Value) -> Result<()> {
    let limit = number(c, "maxModes", 6., 1., 32.)?;
    if limit.fract() != 0. {
        return Err("maxModes must be a whole number".into());
    }

    let default_size = ((a.rate * 0.025) as usize)
        .next_power_of_two()
        .clamp(512, 8192);
    let size = number(c, "fftSize", default_size as f64, 512., 16384.)?;
    if size.fract() != 0. || !(size as usize).is_power_of_two() {
        return Err("fftSize must be a power of two from 512 to 16384".into());
    }

    let size = size as usize;
    let bin_hz = a.rate / size as f64;
    meta["fftSize"] = json!(size);
    meta["binWidthHz"] = json!(bin_hz);
    meta["resolutionNote"] =
        json!("Modes closer than about two FFT bins can merge into one estimate");
    meta["modes"] = json!([]);
    meta["recipe"] = Value::Null;
    meta["attackStart"] = Value::Null;
    meta["tailStart"] = Value::Null;

    let mut peak = 0f32;
    for channel in &a.channels {
        for sample in &channel[first..last] {
            peak = peak.max(sample.abs());
        }
    }
    if peak < 1e-6 {
        meta["reason"] = json!("No measurable impact");
        return Ok(());
    }

    let onset = (first..last)
        .find(|&i| a.channels.iter().any(|ch| ch[i].abs() >= peak * 0.025))
        .unwrap();
    let tail = (onset + (a.rate * 0.008).round() as usize).min(last);
    meta["attackStart"] = json!(onset as f64 / a.rate);
    meta["tailStart"] = json!(tail as f64 / a.rate);
    let hop = size / 4;
    if last - tail < size + 3 * hop {
        meta["reason"] = json!("Tail too short for four spectral observations at this fftSize");
        return Ok(());
    }

    let mut spectrum = Spectrum::new(size, false, a.channels.len());
    let first_center = tail + size / 2;
    let powers = spectrum.powers(a, first_center);
    let mut peaks = find_peaks(&powers, bin_hz, limit as usize * 3);
    let mut center = first_center;
    let mut frame = powers;
    while center <= last - size / 2 {
        let time = (center - onset) as f64 / a.rate;
        for peak in peaks.iter_mut().filter(|p| !p.ended) {
            let power = frame[peak.bin];
            let threshold = (peak.initial_power * 1e-5).max(4. * background(&frame, peak.bin));
            if power < threshold {
                peak.ended = true;
            } else {
                peak.points.push((time, 0.5 * power.ln()));
            }
        }
        if peaks.iter().all(|p| p.ended) {
            break;
        }

        // Dense windows capture quick attacks. Increase spacing for long decays.
        center += hop.max((center - first_center) / 24);
        if center <= last - size / 2 {
            frame = spectrum.powers(a, center);
        }
    }

    let mut partials = Vec::new();
    let mut modes = Vec::new();
    for peak in &peaks {
        if let Some((partial, mode)) = estimate(peak) {
            partials.push(partial);
            modes.push(mode);
        }
        if partials.len() == limit as usize {
            break;
        }
    }
    if partials.is_empty() {
        meta["reason"] = json!("No resolved peaks with a sustained, measurable exponential decay");
        return Ok(());
    }

    let seconds = (last - onset) as f64 / a.rate;
    meta["recipe"] =
        json!({"wave":"additive","gain":1.,"attack":0.001,"seconds":seconds,"partials":partials});
    meta["modes"] = json!(modes);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovers_damped_modes_from_selected_impact() {
        let rate = 48000.;
        let start = 4800;
        let mut samples = vec![0.8; start];
        samples.extend(vec![0.; 960]);
        for i in 0..48000 {
            let t = i as f64 / rate;
            let mut sample = 0.;
            for (hz, gain, decay) in [(811., 0.55, 0.16), (1873., 0.23, 0.075)] {
                sample += gain * (std::f64::consts::TAU * hz * t).sin() * (-t / decay).exp();
            }
            samples.push(sample as f32);
        }
        let audio = Audio {
            channels: vec![samples],
            rate,
        };
        let mut result = json!({});
        let last = audio.channels[0].len();
        fit(&audio, &json!({"maxModes":2}), start, last, &mut result).unwrap();
        let modes = result["modes"].as_array().unwrap();
        assert_eq!(modes.len(), 2, "{result}");
        for (mode, (hz, decay)) in modes.iter().zip([(811., 0.16), (1873., 0.075)]) {
            assert!((mode["frequency"].as_f64().unwrap() - hz).abs() < 2.);
            assert!((mode["decay"].as_f64().unwrap() / decay - 1.).abs() < 0.05);
            assert!(mode["confidence"].as_f64().unwrap() > 0.9);
        }
        assert!((result["attackStart"].as_f64().unwrap() - 0.12).abs() < 0.001);
        let recipe = &result["recipe"];
        assert!(super::super::super::synthesis::generate(recipe).is_ok());
    }

    #[test]
    fn requires_evidence_of_decay_and_valid_settings() {
        let samples = (0..24000).map(|i| (i as f32 * 0.2).sin()).collect();
        let audio = Audio {
            channels: vec![samples],
            rate: 48000.,
        };
        let mut result = json!({});
        fit(&audio, &json!({}), 0, 24000, &mut result).unwrap();
        assert!(result["recipe"].is_null(), "{result}");
        assert!(result["modes"].as_array().unwrap().is_empty());
        fit(&audio, &json!({}), 0, 100, &mut result).unwrap();
        assert!(result["reason"].as_str().unwrap().contains("short"));
        assert!(fit(&audio, &json!({"maxModes":1.5}), 0, 24000, &mut result).is_err());
        assert!(fit(&audio, &json!({"fftSize":1025}), 0, 24000, &mut result).is_err());

        let mut seed = 19u32;
        let mut noise = vec![0.; 24000];
        for (i, sample) in noise[1200..].iter_mut().enumerate() {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let value = seed as f64 / u32::MAX as f64 * 2. - 1.;
            *sample = (value * (-(i as f64) / 5000.).exp()) as f32;
        }
        let noise = Audio {
            channels: vec![noise],
            rate: 48000.,
        };
        fit(&noise, &json!({}), 0, 1200, &mut result).unwrap();
        assert!(result["attackStart"].is_null());
        fit(&noise, &json!({}), 0, 24000, &mut result).unwrap();
        assert!(result["recipe"].is_null(), "{result}");
    }
}
