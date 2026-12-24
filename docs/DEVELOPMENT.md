# Loom development guide

How Loom is built, and what to know before a non-trivial change. Read it together with [CONTRIBUTING.md](../CONTRIBUTING.md). If something here is out of date, fix it in the same change as the code.

## Toolchain

- Rust 1.91 or newer.
- A C compiler. SQLite and libgit2 are built from source. TLS is rustls; Loom does not contain OpenSSL.
- CMake on Linux and macOS.
- On Linux, the packages listed in [README.md](../README.md#build-from-source).

A plain `cargo build` or `cargo test` at the root covers only the app. Add `--workspace` for the crates.

The default features are `js-scripts` (JavaScript engine), `mqtt` and `grpc`. `--no-default-features` must keep compiling and passing its tests. Without a feature, the related action fails with a message that says so.

To build on a machine without internet, run `scripts/vendor.sh` or `scripts/vendor.ps1` on a connected machine, copy the checkout including `vendor-crates/`, and build with `cargo --config .cargo/offline.toml build --release`.

## Layout

The app is in `src/`. Everything below the user interface is in `crates/`, and none of it depends on iced.

| Crate | What it owns |
|---|---|
| `loom-core` | Domain model, ports (`HttpTransport`, `ScriptHost`, storage), variables, checks, flows, the run engine. No I/O. |
| `loom-formats` | cURL, Postman, Insomnia, Bruno, OpenAPI, HAR and HTTPie import, exports, code generation, reports. |
| `loom-graphql` | GraphQL schemas from introspection or SDL, completion at the cursor, validation. |
| `loom-http` | HTTP transport on reqwest and rustls, cookies, Digest and AWS signing, WebSocket, Socket.IO, MQTT, gRPC. |
| `loom-js` | `JsHost`, the script engine on boa, and the `pm` API in `prelude.js`. |
| `loom-sandbox` | The second process for scripts and spreadsheets: a heap with a fixed limit, and the messages to and from it. |
| `loom-load` | Load test engine. |
| `loom-serve` | Mock server and capture proxy, bound to `127.0.0.1`. |
| `loom-store` | SQLite storage, migrations, the encrypted vault, the data directory lock. |
| `loom-git` | The Git working tree with one JSON file per collection. |
| `loom-cli` | The `loom-cli` program: `run`, `load`, `flow` and `mock`. See [cli.md](cli.md). |
| `loom-testkit` | Test fixtures and local test servers. Development only. |

Inside `src/`:

| Module | What it holds |
|---|---|
| `app/` | `AppState`, start-up, the reducers in `update/`, sending requests, saving the session. |
| `state/` | Runtime state that the reducers change and the views read. |
| `ui/` | Views. They read state and emit messages, and never change state. |
| `services/` | App-side access to the crates, plus file reading and spreadsheet preview. |
| `jobs/` | Per-tab bookkeeping for background work. |

## How the app works

One `AppState`, one `Message` enum, one `update` function that hands each message family to a reducer in `src/app/update/`, and one `view`.

**Side effects never run in a reducer.** They go out as `Task::perform` and return as a message. `JobManager::start` cancels the previous job in a slot and raises its generation. A result with an old generation is dropped, which is how a second Send replaces the first.

**Work on untrusted input that can use much memory runs in a worker.** `main` calls `loom_sandbox::run_worker` first: with a worker's flag, the same program does that one job and ends. A new job is a `Job` in `WORKERS`. Unit tests have no worker program, so they run scripts on a thread.

**Unsafe code is denied in every package.** The one exception is the counting allocator in `loom-sandbox`, and `tests/sandbox.rs` fails when another appears.

**Nothing ticks while the window is idle.** Frames are requested only while something animates.

### Sending a request

1. `tab.to_request()` builds the request and fills in inherited auth.
2. Pre-request scripts run on a blocking task: global, collection, folders from the outermost in, then the request.
3. `{{variables}}` are resolved, so values the scripts set are used.
4. Loom asks before a change goes to a protected environment, and before a secret would leak. A collection that an import or a pull changed is held back in `src/app/update/review.rs` until the user trusts its new scripts and hosts. The transport checks the allowed hosts once more, on every redirect (`HostRule` in `loom-core`).
5. The transport sends the request. Test scripts run on the response, and the request is added to history.

Collection runs, flows and load tests use the same `Runner` from `loom-core`, in the app and in `loom-cli`.

### GraphQL schemas

A schema is fetched only when the user asks. The fetch takes the same way as a request: pre-request scripts, auth, the question for a protected environment, the check for leaking secrets, proxy and certificates. It has its own job slot, so the tab keeps its response. Schemas are kept in the `graphql_schemas` table by collection and endpoint. The endpoint is stored as typed, with variable names and without its query or sign-in.

`loom-graphql` reads queries that contain `{{variables}}`, and never fails on an unfinished one. The editor widget draws the marks under mistakes (`CodeEditor::set_marks`). The suggestion list is ours (`src/ui/widgets/suggestion_host.rs`), and is an overlay of the app.

### Storage

SQLite is the source of truth. Start-up reads it once, then every write is queued on a `StoreThread`, so the interface never waits for the disk. The session is saved 1.5 seconds after the last change.

The data directory is `com.softcafesolution.loom` inside the operating system's data folder. `loom --data-dir <folder>` uses another one, which keeps experiments away from your own data. Give `loom-cli` the same option when you try things out: a source that is not a file is looked up in the data directory, which opens it and brings its database up to date. One process writes to it; a second one opens it read-only. The database is `loom.db`.

The schema is in `crates/loom-store/migrations/`, one SQL file for each version. File names start with an ascending number. To change the schema, add the next file and list it in `MIGRATIONS` in `schema.rs`; never edit a released one.

Credentials are sealed by `loom_store::vault` with a key from the operating system's keyring. `loom_core::secrets` decides which fields count as credentials, for the vault, Git and exports alike.

The Git store is a version layer on top. Secrets are blanked when files are written, and `keep_local_secrets` keeps the local values when they are read back. A file that cannot be read as a Loom collection is never overwritten or deleted.

## Rules worth knowing

- **Release builds abort on a panic.** Return errors, and never panic on input. The crates return typed errors; the app turns them into text where it shows them.
- **Large responses.** The transport keeps the first 10 MB of the decoded body. **Send again and save** writes the whole body to a file as it arrives (`loom-http/src/download.rs`): first to a temporary file beside the chosen one, which is removed on cancel or failure and renamed when complete. Formatting runs on a blocking worker, never in a view.
- **Two deadlines.** Connecting may take 15 seconds (`CONNECT_TIMEOUT`). The whole request has its own timeout, set in the request or in Settings.
- **Errors must not leak URLs.** reqwest's messages can contain secrets in the URL. Use `SendError`, which gives a category and the deepest cause.
- **Add the scheme after resolving variables.** A variable can hold a host or a full URL, so `resolve_url` decides about `https://` only after substitution.
- **Scripts have limits.** They run in a second process (`loom-sandbox`) with a 15 second deadline and 256 MB of memory, plus loop and recursion limits.
- **The policy is checked where connections open.** `ClientOptions` carries the policy of the computer, and `loom-http` applies it in `guard.rs` and `connect::open`. A new protocol must connect through one of them. Debug builds read the policy from `LOOM_TEST_POLICY` when it is set; release builds do not.
- **The editor is vendored.** `vendor/iced-code-editor` contains our changes to [iced-code-editor](https://github.com/LuDog71FR/iced-code-editor) and is outside the workspace.
- **No git dependencies or submodules.**
- **Licence texts.** `RUST_LICENCES.md` holds the licence of every Rust library in the programs, and of the C libraries they bundle. After a dependency change, run `python scripts/licences.py`. CI fails when the file is out of date. The app shows it under About, next to `THIRD_PARTY_NOTICES.md`.

## Testing

```sh
cargo test --workspace --all-targets
cargo test --no-default-features -p loom -p loom-cli
```

**Golden files.** `src/golden_tests.rs` pins every saved and exported format against `tests/fixtures/golden/`. A failure means that a saved file changed shape. Fix the code, unless you meant to change the format. Only then run `LOOM_BLESS=1 cargo test`, which is refused when `CI` is set, run the tests again without it, and review the fixture changes.

**Fuzz tests.** The parsers are tested with a seeded generator, so runs repeat exactly. `LOOM_FUZZ_CASES` raises the number of cases.

**Wire tests.** `crates/loom-http/tests/` sends requests to local servers and checks the bytes. `crates/loom-cli/tests/cli.rs` runs collections, flows, load tests and mocks from end to end.

**Screenshots.** `src/gallery.rs` draws every main screen in Loom Light and Loom Dark, at 1280 x 800 and 960 x 700. Set `LOOM_BENCH_SHOTS` to an existing folder and run `cargo test -p loom --bin loom -- --ignored gallery`. Review the PNG files after a visual change.

**Benchmarks.** `src/app/boot/bench.rs` times start-up, everyday actions with 50 tabs and 5,000 requests, closing, and responses of 1, 10 and 100 MB. They only run when asked:

```sh
LOOM_BENCH_DATA=<folder> cargo test --release -p loom --bin loom app::boot::bench -- --ignored --nocapture --test-threads=1
```

The folder may hold a copy of a `loom.db`, or be empty. On Windows, `scripts/measure.ps1 -Program <loom.exe>` starts a built program on an empty data directory and prints its size, time to the first window and idle memory. Results are in [PERFORMANCE.md](PERFORMANCE.md). Compare two builds on a quiet machine, and run them in turns.

**Offline guard.** `tests/offline_guard.rs` fails on unapproved outside hosts, git dependencies, and updater or telemetry crates.

## Releases

`.github/workflows/ci.yml` builds, lints and tests every pull request and every push to `main` on Windows, macOS and Linux. It publishes nothing.

`.github/workflows/release.yml` is started by hand. It tests, builds the app and `loom-cli` for Windows, macOS and Linux, and tries each `loom-cli` download with `scripts/try-cli.sh`. It publishes a GitHub release only from `main`, and only when everything passed. The version comes from `Cargo.toml`, or from the version you enter.

`scripts/release.py build` makes the programs, in CI as on your computer: with locked dependencies, Control Flow Guard on Windows, and no paths of the build computer. It fails when it finds such a path. `scripts/release.py components <file>` writes the list of components.

Actions are fixed by commit. To update one, look up the commit of the new version with `git ls-remote --tags` and change the comment behind it too.

Publish only what this workflow built. A program contains the paths its libraries were compiled from, so a build from your own computer would show your user name.

Builds are unsigned until these are set in the repository settings:

- **Windows** (Azure Artifact Signing), variables: `AZURE_CLIENT_ID`, `AZURE_TENANT_ID`, `AZURE_SUBSCRIPTION_ID`, `AZURE_SIGNING_ENDPOINT`, `AZURE_SIGNING_ACCOUNT`, `AZURE_CERT_PROFILE`. The Entra app needs a federated credential for `repo:softcafeltd/loom:ref:refs/heads/main`.
- **macOS** (Developer ID and notarization), variable: `APPLE_TEAM_ID`. Secrets: `APPLE_CERT_P12_BASE64`, `APPLE_CERT_PASSWORD`, `APPLE_API_KEY_P8_BASE64`, `APPLE_API_KEY_ID`, `APPLE_API_ISSUER_ID`.

## Known rough edges

- `TabSnapshot::from` lists request fields by hand. Add new fields there or they are lost on restart.
- A conflicting Git pull has to be resolved in a terminal.
- Git hooks, Git LFS's among them, do not run for what Loom does.
- Start-up builds the editors of every restored tab, including tabs that are not visible.
