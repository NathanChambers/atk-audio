---
name: atk-audio
description: Use atk-audio to create, edit, audition, analyze, or render audio in a local project. Apply when the user invokes $atk-audio or asks to work with atk-audio sessions, assets, or the browser viewer.
---

# atk-audio

When project intent or source paths are missing and Workspace is available, run `atk workspace brief <task-id-or-asset-uri>`. Follow the relevant decision and reference links. Skip this step for standalone work or a current brief.

For an existing draft, use `session_inspect` to identify the affected layers and timing. Audition the changed passage in context. Use a spectrogram only for a specific frequency or timing question.

With dynamic MCP, call `select_workspace` with the absolute project root and session. For a new session set `create:true` and follow with the native creation command. Use `schema` for discovery, `execute` with a native JSON command in `request`, and `preview` for inline audio. To switch projects call `select_workspace` again. Follow an explicit user preference for either transport. If atk-audio cannot perform a required operation, explain the limitation and ask before switching to external authoring.

For recorded vehicle state, use `tools/telemetry.py` and `tools/README.md` in the Audio checkout. Check event counts, held-state retriggers and peaks, then audition the actual cue in context. UI can consume the same sample sequence.

- Check `atk-audio-cli --help` for commands and `atk-audio --help` for viewer options. Use the source checkout README for installation and the command reference.
- Run `atk-audio-cli` from the intended project directory or pass `--project DIR`. Use `project_list` to find saved assets and sessions. Use a distinct session ID for a new draft.
- For a fixed stdio MCP target, launch `atk-audio-cli --mcp --project DIR --session ID`. Use a separate process for each MCP target.
- Pass JSON through stdin or `--file FILE`. In PowerShell, use `'{"command":"project_list"}' | atk-audio-cli --project .`.
- Start a draft with `session_start` and its asset ID. Pass `--session ID` for draft operations.
- Batch commands with known inputs using MCP `batch` or a CLI JSON array. Split batches when a later command depends on a returned result. Earlier successful edits are saved when a later command fails.
- Use `batch_submit` with a stable `id` and native `commands` for long edits, renders, or analysis jobs. Keep `--project` and `--session` the same when polling `batch_status`. If acknowledgement is lost, check status or repeat the same ID and commands. Fetch individual replies by their one-based `reply` index. If a job is interrupted, inspect the saved draft and receipts before resubmitting any work.
- Use `session_render` for WAV exports and `spectrogram` or waveform analysis for PNG inspection. Supply a fresh path as MCP `output_path` or CLI `--output FILE`.
- Set `output_path` on each background export and resolve relative paths from the project root. Use `editor_lease` to renew or pin a job host during a long editing session or close it after the active job drains.
- Publish with `session_publish` when publication is requested. If another session advanced the asset revision, inspect the current asset before deciding how to reconcile the draft.
- When the user wants browser playback, run `atk-audio` from the project directory or pass the directory as a path, such as `atk-audio "D:/Game Audio"`.
- Use `atk-audio --project DIR` for the equivalent named option. Add `--port PORT` when a different port is needed.
- Share the URL printed by the read-only viewer. The CLI and MCP authoring commands work while the viewer is closed.
