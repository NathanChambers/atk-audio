# atk-audio

- Keep the Cargo package responsible for the command interface, project validation, and all writes to `.audio/`.
- Use `src/cli.rs` for JSON input, command dispatch, and output files. Keep project persistence and edit rules in the Rust library.
- Keep `atk-audio` and `web/` read-only. The server serves bundled assets, saved JSON, and source WAVs. The browser owns only transient audition and presentation state.
- Keep native audio processing in `src/audio/`. Return audio and metadata to the command layer for persistence.
- Preserve existing `.audio/` documents and command JSON when changing internals. Coordinate concurrent edits and keep publication revision checks.
- Use `cargo test --locked` for the binaries, then run `node tests/project.test.mjs` for CLI, audio engine, and browser mixer regression checks. Exercise writes in an isolated project.

## Repository scope

Keep tool and viewer code, build files, required runtime assets, skills,
user documentation, maintenance utilities and automated tests here.
Keep editable projects, example batches, session data, captures, exports,
operator studies and reports outside this checkout.

Run trials in an OS temporary directory with explicit checkout release
binary paths. Keep reusable authoring projects in a separate workspace.
Use minimal synthetic test inputs or dedicated fixtures in `tests/fixtures/`.
Tests must work without personal projects or local sessions.

Before committing, inspect tracked, untracked and ignored files. Check
that no local state, browser logs, crash dumps or build output is staged.
