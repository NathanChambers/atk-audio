# Event and control replay

Run from the toolkit root with Python 3.10+ and the checkout Audio release CLI.

    python -B atk-audio/tools/telemetry.py atk-audio/tests/fixtures/drive.json atk-audio/tests/fixtures/samples.json
    python -B atk-audio/tools/test_telemetry.py

Open the printed temporary project via the ATK Audio viewer, session `replay`. Select the telemetry preset. The CLI saves an editable draft and renders preview.wav. comparison.json includes the control lanes, trigger times and native feature analysis. The companion uses public commands for all project changes. It never publishes.

The ATK UI instrument tests can reuse the same telemetry format. The sample times are compressed synthetic states for testing. They have no acceleration or driving simulation significance. Supply strictly increasing seconds starting at zero, all before the configured duration. Every bound field must be present. The setup array accepts source_generate, track_add, clip_add, control_add and mapping_set commands. Use a new recipe to change timbre or mappings.

- A binding with only field creates a numeric automation lane for an existing slider. The native player interpolates between samples.
- equals or at_least fires the named trigger on entry into the matching state, including an initially active state. It fires again only after leaving the state. Filter threshold chatter upstream when necessary.
- Call `compile_preset(config, samples)` to obtain a native preset_set request for an existing arrangement with the same controls.

Use `--reference FILE.wav` to compare the rendered mix with a local reference using native features. Match clip boundaries and source content first. Pitch delta in cents compares medians from voiced frames, omitted when either file lacks pitch. Onset count includes any sound detected in the mix. Check the actual onset lists for timing. These diagnostics do not measure timbral similarity or artistic preference.
