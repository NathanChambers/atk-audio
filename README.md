# atk-audio

Design and analyze sound effects with an AI agent. Audition saved arrangements in a local browser viewer.

## What you can do

- Synthesize sounds, import WAV sources, and arrange clips on tracks.
- Audition layers with mute and solo, adjust controls live, and preview saved automation presets.
- Export stereo WAV files and inspect waveforms, spectrograms, or structured audio measurements.

See [event and control replay](tools/README.md) for mapping recorded state to native drafts and comparing rendered cues.

## Install

Install a stable Rust toolchain. The browser viewer uses AudioWorklet for playback. From the atk-audio source checkout, run:

```sh
cargo install --path . --locked
```

Cargo installs `atk-audio-cli` for your agent and `atk-audio` for the browser viewer. Both go in Cargo's bin directory, usually `~/.cargo/bin`.

## Use with an agent

Add the [`atk-audio` skill](.agents/skills/atk-audio/SKILL.md) using your agent's skill installation instructions. Open the agent in your project directory and give it a task.

> Create a short UI confirmation sound, show me a spectrogram, and export it as WAV.

### Reconnect to a long session job

Select the draft with `--project DIR --session ID`. Send `batch_submit` with a stable `id` and an ordered array of native `commands`. If the client disconnects before receiving an acknowledgement, send the same ID and commands again or query `batch_status` with the ID. Include `reply: 1` to retrieve the first command's saved response after it finishes. Use `output_path` on individual commands that write files and resolve relative paths from the project root.

`editor_lease` can report status, renew the idle interval, pin or unpin the host, or close it after the active job finishes. These controls are also available through MCP. Existing synchronous commands and batches keep their reply formats.

Audio project writes use an operating-system lock on `.audio/write-lock`. The operating system releases the lock when a writer exits, and the lock file stays in the project. If an older Audio version left a directory at that path, stop all writers for the project and remove only that empty directory before retrying with the updated CLI. Use the updated CLI for subsequent writes. Older releases treat the lock file as busy.

## Open the viewer

Run `atk-audio` from your project directory. Open the printed URL to see a picker for saved assets and sessions. Choose one, then press **Play** to hear the arrangement and use **Solo** to audition individual tracks.

To browse the read-only viewer from another device on a trusted local network, run `atk-audio --lan`. Open `http://<host-LAN-IP>:<port>` on the other device using the host’s IPv4 address and the port printed at startup. The ordinary HTTP LAN URL lets you browse saved sessions and assets. In-browser auditioning uses AudioWorklet and requires a secure browser context, such as the printed loopback URL on the host or a trusted HTTPS origin.

## Learn more

- [Usage and command reference](docs/usage.md) for draft sessions, publishing, analysis, presets, and debug recordings.
- [Validation suite](src/fixtures/validation-suite.json) for examples of synthesized sounds and track arrangements.

## Related tools

- [atk-mesh](https://github.com/NathanChambers/atk-mesh)
- [atk-ui](https://github.com/NathanChambers/atk-ui)

## License

[MIT](LICENSE)

### Viewer snapshots

Open **Snapshots** in the local viewer. The name is optional. Use **Copy reference** to paste the snapshot name and ID into an agent conversation. Use **Restore** or **Delete** to manage captures. A capture includes the selected clip and track, its time range, the audition preset and playhead. Restore leaves playback paused. Saved snapshots are stored separately from the audio documents in `.atk-viewer/atk-audio`.

The CLI and MCP expose `list_viewer_sessions`, `viewer_context`, `list_viewer_snapshots`, and `viewer_snapshot`. Pass the copied ID to `viewer_snapshot`. `viewer_context` can omit the ID when only one viewer tab is active.
