# CLAUDE.md

Guidance for Claude Code when working in this repository.

Loom is a native, offline-first API client by SoftCafe IT Solution Ltd.: a desktop app (iced, no webview) in `src/`, the `loom-cli` program, and library crates in `crates/`. Read `docs/DEVELOPMENT.md` before a non-trivial change. The roadmap and its status are in `docs/plan/loom.md`; cite its task IDs in commits.

## Commands

Rust 1.91+ (edition 2024) and a C compiler; CMake as well on Linux and macOS.

- Test everything: `cargo test --workspace --all-targets`
- Test without optional features: `cargo test --no-default-features -p loom -p loom-cli`
- Format: `cargo fmt --all --check`
- Lint: `cargo clippy --workspace --all-targets --all-features -- -D warnings`. CI requires this. Every package uses `[workspace.lints]`; switch a lint off only with `#[expect(..., reason = "...")]`.
- After dependency changes: `cargo deny check`

A plain `cargo build` or `cargo test` covers only the app package.

## Architecture

- Nothing in `crates/` depends on iced. `loom-core` has the domain model and ports, and does no I/O. The other crates implement its ports. The app and `loom-cli` combine them.
- The app is Elm-style: one `AppState`, one `Message` enum, reducers in `src/app/update/`, and views in `src/ui/` that only read state.
- Side effects return `Task::perform(...)` and re-enter as messages. `JobManager` drops results of an old generation.
- Sending: pre-request scripts, then `{{variables}}`, then the transport, then test scripts. Scripts run global, collection, folders, request.
- SQLite is the source of truth, written on a `StoreThread`. The Git store is a version layer with secrets removed.
- The app and `loom-cli` share `loom_store::APP_ID` for the data directory and the keyring entry.

## Rules

- Release builds use `panic = "abort"`. Never panic on input.
- `--no-default-features` must keep compiling and passing.
- `src/golden_tests.rs` pins saved formats. A failure means a saved file changed shape: fix the code. Only for an intended change run `LOOM_BLESS=1 cargo test`, then review the fixture diff. Never bless to make a refactor pass.
- `tests/offline_guard.rs` fails on unapproved outside hosts, git dependencies, and updater or telemetry crates. Links open only on a click.
- A file that cannot be read as a Loom collection must never be overwritten or deleted.
- `vendor/iced-code-editor` is outside the workspace and is not reformatted.
- Keep `THIRD_PARTY_NOTICES.md` complete, and run `python scripts/licences.py` after a dependency change. The app shows both files under About.
