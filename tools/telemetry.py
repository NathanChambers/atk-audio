"""Compile recorded control samples to a native ATK Audio preset in a fresh project."""
import argparse
import json
import math
import os
from pathlib import Path
import statistics
import subprocess
import tempfile

CLI = Path(__file__).resolve().parents[1] / "target/release" / (
    "atk-audio-cli.exe" if os.name == "nt" else "atk-audio-cli")


def invoke(project, commands, *options):
    result = subprocess.run([CLI, "--project", project, "--session", "replay", *options],
                            input=json.dumps(commands, allow_nan=False), cwd=project,
                            capture_output=True, encoding="utf-8", timeout=90)
    replies = [json.loads(line) for line in result.stdout.splitlines()]
    if result.returncode or not replies or any(not row["ok"] for row in replies):
        raise RuntimeError(result.stderr[-500:] + result.stdout[-500:])
    return replies[-1]["result"]


def numeric(value):
    if type(value) not in (int, float) or not math.isfinite(value):
        raise ValueError("expected finite numeric sample")
    return value


def compile_preset(config, samples):
    seconds = numeric(config["seconds"])
    if not samples or samples[0]["time"] != 0:
        raise ValueError("start at time zero")
    previous = -1
    for row in samples:
        stamp = numeric(row["time"])
        if not previous < stamp < seconds:
            raise ValueError("timestamps must increase within the preset")
        previous = stamp
    triggers, lanes = [], []
    for control, spec in config["bindings"].items():
        field = spec["field"]
        if "equals" in spec or "at_least" in spec:
            if "equals" in spec and "at_least" in spec:
                raise ValueError("choose a single trigger condition")
            active = False
            for row in samples:
                value = row[field]
                match = (value == spec["equals"] if "equals" in spec else
                         numeric(value) >= numeric(spec["at_least"]))
                if match and not active:
                    triggers.append({"control": control, "time": row["time"]})
                active = match
        else:
            lanes.append({"control": control, "points": [
                {"time": row["time"], "value": numeric(row[field])} for row in samples]})
    return {"command": "preset_set", "id": "telemetry", "seconds": seconds,
            "lanes": lanes, "triggers": sorted(triggers, key=lambda event: event["time"])}


def describe(project, filename):
    data = invoke(project, {"command": "audio_analyze", "format": "features",
                            "scope": "wav", "location": str(filename), "hopMs": 20})
    pitch = [frame["pitch"]["fundamentalHz"] for frame in data["frames"] if frame.get("pitch")]
    return {"median_voiced_hz": statistics.median(pitch) if pitch else None,
            "onsets_s": [event["time"] for event in data["onsets"]]}


def replay(config, samples, reference=None):
    preset = compile_preset(config, samples)
    # Only allow arrangement construction commands. Never run arbitrary IO from recipes.
    allowed = {"source_generate", "track_add", "control_add", "clip_add", "mapping_set"}
    if any(item["command"] not in allowed for item in config["setup"]):
        raise ValueError("unsupported setup command")
    project = Path(tempfile.mkdtemp(prefix="atk-sound-"))
    invoke(project, [{"command": "session_start", "asset": "telemetry"},
                     *config["setup"], preset])
    filename = project / "preview.wav"
    result = invoke(project, {"command": "session_render", "preset": preset["id"]},
                    "--output", filename)
    report = {"project": str(project), "preset": preset, "render": result,
              "actual": describe(project, filename)}
    if reference:
        ref = report["reference"] = describe(project, Path(reference).resolve())
        actual = report["actual"]
        if ref["median_voiced_hz"] and actual["median_voiced_hz"]:
            report["pitch_delta_cents"] = 1200 * math.log2(
                actual["median_voiced_hz"] / ref["median_voiced_hz"])
        report["onset_count_delta"] = len(actual["onsets_s"]) - len(ref["onsets_s"])
    (project / "comparison.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("config", type=Path)
    parser.add_argument("telemetry", type=Path)
    parser.add_argument("--reference", type=Path)
    args = parser.parse_args()
    print(json.dumps(replay(json.loads(args.config.read_text(encoding="utf-8-sig")),
                            json.loads(args.telemetry.read_text(encoding="utf-8-sig")),
                            args.reference), indent=2))
