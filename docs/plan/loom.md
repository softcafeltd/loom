# Loom: product plan

*Living document. Status values: `NOT STARTED` / `IN PROGRESS` / `BLOCKED` / `IN REVIEW` / `DONE`. A phase cannot be marked `DONE` until every exit-criteria box in it is ticked. Task IDs are stable once published. To resume, read the dashboard and take the next unblocked phase.*

Last updated: 2026-12-24 · **6 / 7 phases done** · L0 to L5 are done; L6 is in review. Everything is on `main`

## Resume here

All seven phases are built. The owner asked for the merge on 2026-12-24, and `main` holds them together with the security work in [security.md](security.md).

L6 stays in review because three things need the owner or a build server:

1. Get CI green on Windows, macOS and Linux. The third run passed 13 of 14 jobs; the macOS test with all features failed on test certificates that Apple does not accept. See S6.8 in [security.md](security.md).
2. Start the release workflow by hand once, from `loom-foundation` as a rehearsal, because a run from `main` publishes. It builds, signs and packages both programs for the three systems and tries each `loom-cli` download (L6.2, L6.4).
3. Check the name "Loom" as a trademark before a public launch (G5).

## Progress dashboard

| Phase | Name | Status | Blocks | Depends on |
|---|---|---|---|---|
| L0 | Clean import and baseline | DONE | all | plan approval |
| L1 | Rebrand and identity purge | DONE | L2 to L6 | L0 |
| L2 | Audit and cleanup | DONE | L3, L5 | L1 |
| L3 | Performance | DONE | L6 | L2 |
| L4 | "Dye house" signature look | DONE | L6 | L1, G2 |
| L5 | GraphQL explorer, import and export | DONE | L6 | L2 |
| L6 | Release readiness | IN REVIEW | release | L3, L4, L5 |

| Gate | Condition | Status |
|---|---|---|
| G1 | Old-name search (contents, file names and built programs) returns zero | met: zero in the source and in the release builds of both programs, 2026-12-24 |
| G2 | You approve the mockups before any screen changes | met: approved by the owner on 2026-12-23 |
| G3 | MIT notice present in `THIRD_PARTY_NOTICES.md` | met |
| G4 | You approve any new dependency; `cargo deny check` passes | met: no phase added a dependency without approval, and the check passes |
| G5 | Trademark check on the name "Loom" before public launch (yours) | not met |

## Context

Loom is a new, standalone, premium API client: a native Rust desktop app and `loom-cli`, a command-line runner for the same collections. Offline-first, no account, no telemetry. It starts from an existing codebase, but must read as a fresh product with no trace of the old name. Outcome: a clean `loom` repository that builds, passes tests and lints without warnings, has its own visual identity, and adds a GraphQL explorer and wider import/export.

### Audit findings

| Finding | Evidence | Effect |
|---|---|---|
| Working directory is not a copy | Only `LICENSE` (Apache-2.0) and `.gitignore` | L0 imports the code |
| Source is large and mostly complete | 661 tracked files, 10 crates, about 70k lines of Rust | Improve it; no rewrite |
| Old name is everywhere | 10 crates; data directory, database and lock file names; keyring service (`crates/loom-store/src/vault.rs:29`); User-Agent (`crates/loom-http/src/client.rs:8`); HAR creator; multipart boundary; app ID (`src/app/mod.rs:531`); environment variables; export file names; CI; logos | L1 |
| Source is MIT with outside copyright | `LICENSE`, `NOTICE.md` | Decision 2 |
| CLI shares the app's engine | About 2,000 lines in one crate that does not depend on iced: `run`, `load`, `flow` and `mock`. Its 1,937-line test file is the only end-to-end cover for contracts, per-request timeouts, `pm.sendRequest`, flows, script order and gRPC in runs | Keep; rename in L1, package in L6 |
| Panic risk is low | About 30 `unwrap`/`expect`/`unreachable` in production code, mostly for cases that cannot fail; no TODOs | L2 is targeted |
| Lints do not gate the app | The imported CI workflow used `continue-on-error`; root package lacks `[workspace.lints]` | Main lint work in L2 |
| 19 migrations live in Rust code | `crates/loom-store/src/schema.rs` | One numbered SQL baseline |
| Release build favours size | `opt-level = 'z'`; LTO, strip and one codegen unit already set | Measure speed settings in L3 |
| Bodies stop at 10 MB | `crates/loom-core/src/run.rs:36` | Stream full responses to disk in L3 |
| Highlighting runs in the editor's draw path | `vendor/iced-code-editor/src/canvas_editor/canvas_impl.rs` | Measure before changing |
| Large files | `import/postman.rs` 3167 lines, `update/request.rs` 3102, `state/tabs.rs` 2240, `update/runner.rs` 1703, `message.rs` 1553 (some include tests) | Split in L2 |

Line counts come from reading.

### Results so far

| Check | Original code | After the rename |
|---|---|---|
| Tests, default features | 1,713 passed, 0 failed, 14 ignored | 1,715 passed, 0 failed, 14 ignored (2 new) |
| Tests, `--no-default-features`, app and `loom-cli` | not run | 704 passed, 0 failed, 13 ignored (all benchmarks) |
| Formatting | 635 differences, all in the vendored editor | clean; the vendored editor is excluded with its own `rustfmt.toml` |
| Clippy, all features | no errors, 35 code warnings, all in the app | no errors, the same 35 warnings, matched by lint, file and source line |
| `cargo deny check` | not run | passes; warns about 5 withdrawn (yanked) dependency versions |
| Old name in `loom.exe` and `loom-cli.exe` | not applicable | 0 matches |

Measured on Windows 11 with Rust 1.100.1 and debug builds. macOS and Linux have not been built. Linking several test programs at once ran this 32 GB computer out of memory, so builds here use at most 5 parallel jobs.

## Decisions log

| # | Decision | Rationale | Status |
|---|---|---|---|
| 1 | Import tracked files only, without git history | Old history carries the old name and authors | AGREED |
| 2 | Old product name, URLs and fork story appear nowhere. `THIRD_PARTY_NOTICES.md` keeps the MIT text and its two original copyright lines | MIT requires this notice while substantial portions of that code remain, however much is added. It names a person, not the old product. Removing it needs the copyright holders' written permission, or replacing all of that code | AGREED |
| 3 | Licence is GPL-3.0-or-later, with `TRADEMARKS.md` and a contributor licence agreement | Your answer. Published versions of Loom that others change must stay open; names and logos stay yours; MIT code may be included with its notice. A lawyer should review the agreement text | AGREED |
| 4 | Ship two programs: the Loom desktop app and `loom-cli` | Your answer on 2026-12-23, replacing the earlier "desktop only". The CLI runs collections, flows, load tests and mock servers in a terminal or CI | AGREED |
| 5 | No old data support | Your answer. Migrations collapse and old-format readers go | AGREED |
| 6 | Look: "Dye house". `loom.jpeg` is the final logo and may be adapted to fit the app (vector redraw, transparent background, simpler small sizes); its shape and colours stay recognisable | Your answer | AGREED |
| 7 | New features: GraphQL explorer, more import/export | Your answer. Workspaces and OAuth2 browser login are out of scope | AGREED |
| 8 | Publisher is SoftCafe IT Solution Ltd; repository `softcafeltd/loom`; version `0.1.0`. App ID `com.softcafesolution.loom` is used for the macOS bundle, Linux desktop entry, Windows installer, keyring entry and data folder | Your choice of ID. The data folder uses the full ID so it cannot clash with another application named Loom | AGREED |
| 9 | Cargo package and binary are `loom`, library crates `loom-core`, `loom-http` and so on; display name "Loom"; none published to crates.io | Cargo package names cannot contain dots, so the app ID cannot be the package name; `loom` is taken on crates.io | AGREED |
| 10 | New code has no comments. Existing doc comments stay unless stale or branded | Your code rules; bulk stripping would lose useful knowledge | AGREED |
| 11 | Work on branch `loom-foundation`, with one commit for each finished phase. Nothing is pushed until you ask. You asked for the merge into `main` on 2026-12-24 | You review before anything is public | AGREED |
| 12 | About page shows company name, logo, copyright, website and support email | Your answer. Address and phone are left out because changing them would need an app release | AGREED |
| 13 | Keep Git (Source Control): it gives collections version history and team sharing through any Git host, without a Loom account | You asked to keep it if useful | AGREED |
| 14 | No tool or request type is removed | No section was named for removal | AGREED |
| 15 | `loom-cli` is a separate, small download for each platform | CI machines need it without the desktop app | AGREED |
| 16 | Interface typeface is Atkinson Hyperlegible Next, bundled in three weights | You approved it with the mockups. It keeps similar letters and digits apart, and its licence (OFL 1.1) allows bundling | AGREED |
| 17 | No icon rail: text tabs for Collections, History and Environments, labelled rows for the tools | You approved it with the mockups. Every panel stays one click away and has a name | AGREED |
| 18 | PUT and PATCH have their own colours, and Send has a deeper fill in Loom Dark | You approved it with the mockups. White text on Send stays readable | AGREED |
| 19 | Release builds use `opt-level = 3` | Actions are about a third faster than with `z` or more, and the build takes as long. The app grows by about 16 MB. Figures are in `docs/PERFORMANCE.md` | AGREED |
| 20 | Connecting has its own limit of 15 seconds, which is not a setting. Idle connections keep the defaults of the HTTP library | A dead address fails early even when the request may take minutes. A limit for the whole request exists already, so a second setting would only confuse | AGREED |
| 21 | Where a body is saved is a property of the transport, beside the event sink, not of `SendOptions` | `SendOptions` belongs to `loom-core`, which does no I/O. A run or a script can then never write a file by accident | AGREED |
| 22 | GraphQL is read by a small parser of our own in `loom-graphql`, without a new dependency | Compared with `apollo-compiler`, `apollo-parser`, `graphql-parser` and `async-graphql-parser`. None accepts `{{variables}}` in a query or tells what fits at a cursor, so the harder half would have been ours anyway. G4 is not touched | AGREED |
| 23 | The suggestion list is an overlay of the app, not the editor's language-server popup | The popup needs the language-server feature and a running server. The editor widget gained only the marks under mistakes and one call that replaces a range as a single undo step | AGREED |
| 24 | Fixtures for Insomnia and Bruno come from the test files of those projects, with their MIT licences beside them | They are real files written by those apps, and hold no private data | AGREED |
| 25 | The licences of the Rust libraries come from `scripts/licences.py`, not from `cargo-about` | It reads what `cargo metadata` and the downloaded sources already hold, so no tool has to be added or approved (G4). CI checks that the file is up to date | AGREED |
| 26 | A data folder is known to the keyring by its resolved path, whether or not it exists yet | The first start used the typed path and the second the resolved one, so the second start did not find the key. A key saved under the old name is copied to the new one, and the old one stays | AGREED |
| 27 | Replaced and deleted data is overwritten in the database, and the journal is emptied on exit | A value typed before its variable was marked secret stayed readable in the journal | AGREED |

**Approaches considered.** *Import then transform* (chosen) keeps about 70k lines of tested behaviour. *Clean-room rewrite* would remove the MIT notice, but discards that work. *Import with git history* keeps the old name in every past commit.

---

# Phase L0: Clean import and baseline
Status: DONE · Blocks: all · Depends on: plan approval · Est: small

- [x] L0.1 Create the branch. Export the source's committed `HEAD` with `git archive`; the source folder stays untouched.
- [x] L0.2 Leave out old `docs/plan/*`, `NOTICE.md`, `CHANGELOG.md`, `docs/github-action.md`, and the old logos and artwork. `vendor-crates`, `target` and `.opencode` are untracked, so they do not come across.
- [x] L0.3 Set `LICENSE` to GPL-3.0; merge the two `.gitignore` files; write `THIRD_PARTY_NOTICES.md` (MIT notice, editor widget, fonts, icons, and the missing JetBrains Mono licence text).
- [x] L0.4 Record baseline test, clippy and fmt results. Do not commit the import until L1 is done, so the old name never enters history. Binary size and cold start moved to L3.1, where they are first needed.

## 1. Backend Architecture
No behaviour change.
## 2. Database Schema & Flyway Migrations
None.
## 3. Frontend Integration Requirements
None.

**Exit criteria**
- [x] Workspace builds; existing test failures, if any, are listed (there are none).
- [x] G3 met.

# Phase L1: Rebrand and identity purge
Status: DONE · Blocks: L2 to L6 · Depends on: L0 · Est: medium

- [x] L1.1 Keep the command-line tool as `loom-cli`: rename its crate, binary, help text, report titles and tests. Commands and exit codes stay `run`, `load`, `flow`, `mock` and 0, 1, 2. It reads the same data directory, `loom.db` and keyring entry as the app. Write `docs/cli.md`, including use in CI.
- [x] L1.2 Rename all ten crate folders, packages, imports and lockfile entries.
- [x] L1.3 Rename runtime identifiers: `com.softcafesolution.loom` data directory and keyring service, `loom.db`, `loom.lock`, User-Agent, HAR creator, generated multipart boundary, app ID, log prefixes, temp names, export names (`*.loom.json`, `loom-ca.pem`). Test and tooling variables become `LOOM_*`; benchmark variables become `LOOM_BENCH_*`.
- [x] L1.4 Rename text in UI copy, test names, fixtures, `build.rs`, Linux packaging, release workflow, issue templates and the vendored editor's README and comments. Its author credit and licence stay.
- [x] L1.5 Write fresh `README.md`, `CONTRIBUTING.md`, `CHANGELOG.md`, `ROADMAP.md`, `SECURITY.md`, `CLAUDE.md` and `docs/`. State only what is verified; remove unmeasured comparison claims.
- [x] L1.6 Replace all old artwork with PNG and ICO icons made from `loom.jpeg`. L4 replaces them with clean vector versions.
- [x] L1.7 Rebuild the About page (layout below). Website and email open only on click, and a failed open shows a message with the address to copy. Add `softcafesolution.com` to the allowed hosts in `tests/offline_guard.rs`; the app itself never contacts it.
- [x] L1.8 Add an "Open-source licences" view in About that shows `THIRD_PARTY_NOTICES.md`, embedded in the binary. The notice must reach people who only download the app.
- [x] L1.9 Set company name and copyright in the Windows file details, macOS bundle, Linux package and `Cargo.toml` authors.

## 1. Backend Architecture
Same crate boundaries: `cli`, `core`, `formats`, `git`, `http`, `js`, `load`, `serve`, `store`, `testkit`.

Risk: changing the boundary or User-Agent length alters byte counts and signatures expected by tests. Each such fixture is reviewed by hand, never bulk-accepted.
## 2. Database Schema & Flyway Migrations
Database file name only.
## 3. Frontend Integration Requirements
Window title, Start card, dialogs and error text say "Loom". About page:

```
[Loom logo]  Loom 0.1.0
             A native API client. Everything stays on this machine.

[SC logo]    Made by SoftCafe IT Solution Ltd.
             softcafesolution.com    info@softcafesolution.com

(c) 2026 SoftCafe IT Solution Ltd.          Open-source licences
```

The website's SC logo is only 180 x 180 px. An SVG or larger original is needed from SoftCafe for a sharp result; the 180 px file is used until then.

**Exit criteria**
- [x] G1 met: case-insensitive search for the name and its space, hyphen and underscore variants, over contents, file names and strings in the built binary. The search is run by hand, since a committed test would itself contain the old name.
- [x] Old organisation, author and URL search matches only `THIRD_PARTY_NOTICES.md` and vendored credit.
- [x] Check, tests and clippy are no worse than the L0 baseline.

# Phase L2: Audit and cleanup
Status: DONE · Blocks: L3, L5 · Depends on: L1 · Est: large

- [x] L2.1 Replace the 19 migrations with a baseline SQL file. The existing golden schema test proves the columns, indexes and foreign keys match.
- [x] L2.2 Remove readers for old saved formats (session split, legacy goldens) and the saved setting `auto_check_updates`, which nothing uses. Keep "legacy" handling that belongs to Postman compatibility, such as old `postman.*` script globals and form-data imports.
- [x] L2.3 Delete unused store functions after confirming no caller, including tests: `update_collection`, `update_group`, `update_group_placement`, `set_active_environment`, `delete_requests_for_collection`, `raw_content_type`.
- [x] L2.4 Put the app package on `[workspace.lints]`, fix all warnings, and make CI fail on them. Also fix the unused `repository` and `homepage` fields in `[workspace.package]`, which Cargo warns about. Formatting already passes and is required by CI.
- [x] L2.5 Replace production `unwrap`/`expect` that input or the environment can reach with typed errors. For the rest, restructure so no panic is needed. Return `thiserror` types where the store and HTTP APIs still return `Result<_, String>`.
- [x] L2.6 Split the large files by responsibility, moving tests beside them. Behaviour stays the same. UI components follow one folder per component where files are touched.
- [x] L2.7 Check dependencies with `cargo machete` or an equivalent. A manual search found none clearly unused. Replace the 5 yanked versions that `cargo deny` reports (`serde`, `serde_core`, `serde_derive`, `pin-project-lite`, `owned_ttf_parser`).

## 1. Backend Architecture
UI depends on state, state on services, services on crates; `loom-core` does no I/O.
## 2. Database Schema & Flyway Migrations
`crates/loom-store/migrations/1__baseline.sql`, embedded with `include_str!`. The current runner stays: ordered, one transaction per file, tracked in `PRAGMA user_version`.
## 3. Frontend Integration Requirements
None visible.

**Exit criteria**
- [x] `cargo clippy --workspace --all-targets --all-features -- -D warnings` and `cargo fmt --all --check` pass.
- [x] All tests pass with default features and with `--no-default-features`.
- [x] No reachable panic remains in production code.

### What L2 changed

| Task | Result |
|---|---|
| L2.1 | `migrations/1__baseline.sql`. Compared with a real version 19 database, all 22 schema objects are identical. `adopt_pre_baseline_database` in `schema.rs` marks an existing version 19 database as baselined, so data written before L2 opens as before |
| L2.4 | About 1,300 findings fixed after the app joined `[workspace.lints]`. CI has one failing clippy step for the whole workspace. A lint is switched off only with `#[expect(..., reason = "...")]` |
| L2.5 | The store returns `DbError`. HTTP returns `ClientError`, `ConnectError`, `CookieError`, `WebSocketError`, `SocketIoError`, `MqttError`, `GrpcError` and `SendError`. Messages kept their wording. The script `fetch` port keeps a text error, because scripts only see text |
| L2.6 | `message`, `update/request`, `update/runner`, `state/tabs` and the Postman importer are folders. No production file from the audit is over 1,000 lines |
| L2.7 | `serde_json` removed from `loom-serve`, the only unused dependency. The 5 yanked versions are replaced |

The panic audit covered `unwrap`, `expect`, `panic!`, `unreachable!`, every string slice, every index, and calls that panic on their arguments. It found one panic a user could reach: a load test above 1,000,000,000 requests a second gave the timer a zero period. A test in `crates/loom-load/tests/engine.rs` covers the fix.

### L2 verification

Run on 2026-12-23 on Windows 11 with debug builds. macOS and Linux have not been built.

| Check | Result |
|---|---|
| `cargo test --workspace --all-targets` | 1,702 passed, 0 failed, 18 ignored. Tests for removed code are gone, so the total is lower than after L4 |
| `cargo test --no-default-features -p loom -p loom-cli` | 690 passed, 0 failed, 17 ignored |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | Passes |
| `cargo fmt --all --check` and `cargo deny check` | Pass, with no yanked versions |
| Saved formats | `session_full.json` and `db_rows.json` changed on purpose in L2.2; no other golden file changed |
| 172 screenshots against L4 | 164 identical. The other 8 differ only in a relative time and in the position of the moving shuttle |

# Phase L3: Performance
Status: DONE · Blocks: L6 · Depends on: L2 · Est: medium

- [x] L3.1 Extend the existing harness (`src/app/boot/bench.rs`): release binary size, cold start, idle memory, 1/10/100 MB responses, typing in a large JSON body, 5,000-request sidebar.
- [x] L3.2 Compare `opt-level` 3, `s` and `z` on speed, size and build time, then choose. Keep LTO, strip, one codegen unit and `panic = "abort"`.
- [x] L3.3 Stream full responses to a file, so bodies over 10 MB can be saved whole while the viewer shows the first part. Cancelling removes the partial file.
- [x] L3.4 Add a separate connect timeout and review idle-pool settings. Whole-request deadline and cancellation already exist.
- [x] L3.5 Move highlighting and font setup off the UI thread if measurements show blocked frames. Loading the syntax definitions blocked one frame, so it moved to a thread of its own. Highlighting itself is already limited to 8 ms a frame, and fonts are set up before the window opens.
- [x] L3.6 Remove clones on hot paths only, starting with `state/tabs.rs` (108), `update/runner.rs` (79) and `update/request.rs` (64).

## 1. Backend Architecture
`SendOptions` gains a connect timeout and an optional body destination; `loom-http/src/response.rs` writes chunks to it.
## 2. Database Schema & Flyway Migrations
None.
## 3. Frontend Integration Requirements
Save-full-response action with progress and cancel.

**Exit criteria**
- [x] Before and after figures recorded in `docs/PERFORMANCE.md`; no benchmark regresses.
- [x] 100 MB response: no frame over 32 ms and memory stays bounded.

### Results of L3

| Check | Result |
|---|---|
| Tests, default features | 1,715 passed, 0 failed, 20 ignored (benchmarks and screenshots) |
| Tests, `--no-default-features`, app and `loom-cli` | 696 passed, 0 failed, 19 ignored |
| Before and after | `docs/PERFORMANCE.md` |
| Longest frame while a 100 MB response arrives and is shown | 11.9 ms; 23.5 ms before |
| Screenshots against L2 | 168 of 172 identical, 8 new; the other 4 differ only in the moving shuttle |

The benchmark used to draw the editor without telling it its height, which no real frame does, and so reported frames of 800 ms that the app never had. Frames in the benchmark now follow the same steps as in the app, and the "before" programs were measured again.

# Phase L4: "Dye house" signature look
Status: DONE · Blocks: L6 · Depends on: L1, G2 · Est: large

- [x] L4.1 Mock up the main request screen, Start screen and logo in light and dark. **Stop for your approval (G2).**
- [x] L4.2 Redraw the supplied logo (`loom.jpeg`, 1024 x 1024, no transparency) as SVG, then produce PNG, ICO, macOS icon and wordmark. Simplify the gradients for 16 and 32 px sizes. Move the original to `assets/brand/`.
- [x] L4.3 "Loom Light" and "Loom Dark" as defaults. Keep Midnight, Nord, Dracula, Kanagawa and Solarized. Remove Violet, Amber, Light and the two "Apple" themes.
- [x] L4.4 Make the interface calmer without removing tools: the mockups separate everyday panels (Collections, History, Environments) from tools (Mocks, Capture, Source Control), and Source Control's empty state explains in one sentence what it is for. Apply tokens and type to every screen; rewrite empty and error states to say what happened and what to do next.
- [x] L4.5 Loading motion: a shuttle crossing one thread under the URL bar. Honour a reduced-motion setting.
- [x] L4.6 Keyboard pass: visible focus and full reach for new and changed controls; shortcut list matches behaviour.

What was built, and what is left:

| Task | Built | Left |
|---|---|---|
| L4.2 | Vector mark, small mark, wordmarks and app icons in `assets/brand/`; new PNG, ICO and ICNS files in `public/`; the release workflow uses the ICNS file. The original is `assets/brand/original.jpeg` | The macOS icon has not been seen on a Mac (L6) |
| L4.3 | Both Loom themes, new typeface, old theme choices keep their index. Contrast tests pass for both themes | Nothing |
| L4.4 | Sidebar tabs and tool rows, calmer title bar and tab strip, plain pane tabs, response toolbar, Start screen with a URL field, new empty and error texts. Failure and "Not sent" cards scroll in small windows. Source Control always has a built-in local repository, so its explanation sits above the clone field instead of in an empty state | Nothing |
| L4.5 | Shuttle under the URL bar; "Reduce motion" switch under Settings, Appearance, saved with the session | Nothing |
| L4.6 | Focus ring, Tab reach, and Enter or Space for the new and changed controls (`src/ui/widgets/key_target.rs`); the shortcut list has six more entries | Nothing |

### L4 verification

Run on 2026-12-23 on Windows 11 with debug builds. macOS and Linux have not been built.

| Check | Status |
|---|---|
| Full app tests, default features | Passes: 667 passed, 0 failed, 17 ignored (13 benchmarks and 4 screenshot runs), after the last fixes |
| `cargo test --no-default-features -p loom -p loom-cli` | Passes: 707 passed, 0 failed, 17 ignored, after the last fixes |
| `cargo test --workspace --all-targets` | Passes: 1,718 passed, 0 failed, 18 ignored, after the last fixes |
| `cargo clippy` on `crates/*` with `-D warnings` | Passes |
| `cargo clippy -p loom --all-targets` | 34 warnings in the app, against 35 before L4 (L2.4) |
| `cargo fmt --all --check` and `cargo deny check` | Pass |
| Screenshots in both themes at 1280 x 800 and 960 x 700 | Reviewed: 43 screens in each of the four sets |

The screenshot review found five faults, all fixed and checked in a new set:

- The URL placeholder wrapped and ran out of its field at 960 px. iced ignores the no-wrap setting for editor placeholders, so the hint is now a separate clipped line with shorter text (`url_hint` in `src/ui/request/url_bar.rs`).
- The "Import cURL / Postman / OpenAPI" menu entry showed the shortcut of a different command.
- The switches in the Import dialog had no space between them.
- The SoftCafe logo had white lines at its top and bottom edge, visible in dark themes.
- The Source Control panel heading was capitalised differently from its sidebar row.

Approved palette (2026-12-23):

| Role | Loom Light | Loom Dark |
|---|---|---|
| Frame: title bar, sidebar, tab strip, status bar | `#F4F6F9` | `#18202B` |
| Page: request and response panes | `#FFFFFF` | `#1D2734` |
| Field / raised surface | `#F4F6F9` / `#FFFFFF` | `#273344` / `#2C394B` |
| Line / strong line | `#DFE4EC` / `#B9C3D1` | `#2F3C4E` / `#47576E` |
| Text / muted / subtle | `#18202B` / `#526073` / `#5F6D82` | `#EEF2F7` / `#A6B3C4` / `#8D9BAE` |
| Accent / Send fill / selection | `#4B2FD0` / `#4B2FD0` / `#E9E5FB` | `#AC9DFF` / `#6246EA` / `#332F63` |
| GET / POST | `#0E6F7A` / `#7D5E00` | `#5CC8D4` / `#E3C04F` |
| PUT / PATCH | `#2A5DB0` / `#8A3B86` | `#8DB4F5` / `#DDA0DA` |
| DELETE and errors / success | `#B0282F` / `#1C7257` | `#F08A86` / `#6CCBA6` |
| Client errors and JSON numbers | `#A04A12` | `#F0A56B` |
| Brand orange, for the logo, shuttle and warp threads only | `#FF6F3C` | `#FF6F3C` |

Approved typeface: Atkinson Hyperlegible Next (SIL Open Font License 1.1).

Approved layout: no icon rail. The sidebar has text tabs for Collections, History and Environments at the top, and labelled rows for Mocks, Capture, Source Control and Settings at the bottom. Pane tabs are plain text with an accent underline. Method names are coloured text without a tinted box.

Colour carries meaning; everything around it stays quiet. The shuttle is the only decorative motion. JetBrains Mono stays for code and Noto Sans as language fallback.

## 1. Backend Architecture
None.
## 2. Database Schema & Flyway Migrations
None; theme choice is already in the session.
## 3. Frontend Integration Requirements
Work through existing tokens in `src/ui/theme.rs` and `src/ui/components/`, not per-screen colours.

**Exit criteria**
- [x] G2 met; theme contrast tests pass for both Loom themes.
- [x] Screenshots of every main screen reviewed in both themes, at 1280 px and at a narrow width.

# Phase L5: GraphQL explorer, import and export
Status: DONE · Blocks: L6 · Depends on: L2 · Est: large

- [x] L5.1 New `loom-graphql` crate: schema from introspection JSON or SDL, type lookup, completion at cursor, validation. Queries containing `{{variables}}` must still work.
- [x] L5.2 Choose the parser: compare maintained crates with a small in-house parser. Ask before adding a dependency (G4).
- [x] L5.3 Fetch a schema only when asked, through the normal send path, so auth, proxy, protected-environment and secret-leak checks apply. Load from file for servers with introspection off.
- [x] L5.4 Explorer panel (search, types, fields, insert field), editor autocomplete and inline validation.
- [x] L5.5 Insomnia import (v4 JSON, v5 YAML) and Bruno import (exported JSON, `.bru` folder).
- [x] L5.6 Map OpenAPI security schemes to Bearer, Basic, API key and OAuth2 settings, using variables for secrets.
- [x] L5.7 Export a collection as OpenAPI 3 (JSON or YAML), listing anything that cannot be represented. Secrets are never written.
- [x] L5.8 `loom-cli` accepts Insomnia and Bruno sources wherever it accepts a collection file.

## 1. Backend Architecture
Importers implement the existing `Importer` trait and join `FormatRegistry` (`import/registry.rs`); Bruno folders need one extra entry point that reads a directory. Security mapping extends `import/swagger.rs`. Unsupported items become warnings that name the item, as today.
## 2. Database Schema & Flyway Migrations
`2__graphql_schemas.sql`: `graphql_schemas(id TEXT PRIMARY KEY, collection_id TEXT REFERENCES collections(id) ON DELETE CASCADE, endpoint TEXT NOT NULL, source TEXT NOT NULL, fetched_at INTEGER NOT NULL)`, plus a unique index on `(IFNULL(collection_id, ''), endpoint)`.
## 3. Frontend Integration Requirements
Schema states: none, loading, ready with fetch time, failed with reason. Stale results are dropped through the existing `JobManager`. The vendored editor's completion overlay is reused if it can work without its language-server feature.

**Exit criteria**
- [x] Fixtures from real Insomnia and Bruno exports import with expected results.
- [x] Seeded fuzz tests show the new parsers never panic.
- [x] An exported OpenAPI file imports back with the same methods, paths, parameters and auth types.
- [x] Explorer, completion and validation work against a local test server.

### Results of L5

| Check | Result |
|---|---|
| Tests, default features | 1,782 passed, 0 failed, 20 ignored (benchmarks and screenshots) |
| Tests, `--no-default-features`, app and `loom-cli` | 712 passed, 0 failed, 19 ignored |
| Schema, explorer, completion and validation | app tests against a local GraphQL server; five new screens in both themes and two widths, looked at |
| Insomnia, Bruno | a version 4 and a version 5 Insomnia export, a Bruno export and a Bruno folder import as expected, also through `loom-cli` |
| OpenAPI | an exported file imports back with the same methods, paths, parameters and auth types |
| Parsers | seeded fuzz tests found no panic |

Checked by tests and rendered screens. Nobody has tried the explorer by hand yet; that is part of the smoke checklist.

# Phase L6: Release readiness
Status: IN REVIEW · Blocks: release · Depends on: L3, L4, L5 · Est: medium

- [x] L6.1 Run the verification table and smoke checklist; add tests for gaps in variables, serialisation and request/response handling.
- [ ] L6.2 Windows, macOS and Linux packages named Loom. The release workflow is manual at first, not on every push. The workflow is written; it has not run yet.
- [x] L6.5 Generate licence notices for every Rust dependency and include them in the licences view and in both downloads. The current file covers the application code, the editor and the fonts only. Ask before adding a tool such as `cargo-about`.
- [ ] L6.4 Build, sign and publish `loom-cli` for the same platforms, with the licence files, and test its download in a CI job. The jobs are written, and the download test passes on Windows with a package made by hand; the workflow has not run yet.
- [x] L6.3 Update `docs/SECURITY_AUDIT.md`, screenshots and changelog.

## 1. Backend Architecture
Fixes only.
## 2. Database Schema & Flyway Migrations
None.
## 3. Frontend Integration Requirements
Fixes only.

**Exit criteria**
- [ ] Every verification row passes and G1 to G4 are met. G5 is yours before public launch.

### Results of L6

| Check | Result |
|---|---|
| Tests, default features | 1,790 passed, 0 failed, 20 ignored (benchmarks and screenshots) |
| Tests, `--no-default-features`, app and `loom-cli` | 714 passed, 0 failed, 19 ignored |
| Lints, format, dependencies | no warnings with and without optional features; `cargo fmt` and `cargo deny check` pass |
| Release programs on Windows | built with the final sources; old-name search zero in both |
| Smoke checklist | done on the release build by a script that clicks and types in its window, against a local server. The full list ran on the release build from before the last fixes; the final build repeated sending, secrets, restart, second window, keyboard use and the `loom-cli` runs |
| Screenshots against L5 | 184 of 200 identical; the other 16 differ only in the moving shuttle and in the branch name before the first commit |

The smoke checklist found faults that the tests had missed. Each is fixed and has a test:

- The second start on a new data folder could not find the vault key and opened read-only.
- A value marked secret after it was typed stayed readable in the database's journal.
- Typing while a dialog was open changed the request behind it.
- Source Control showed a changed flow by its file name, and always `main` before the first commit.

Not done here: builds on macOS and Linux, signing, and a look at the macOS icon. They need the release workflow.

---

## Verification

Run after every phase and report failures as they are. Build tests once, then run independent suites at the same time.

| Claim | How | Status |
|---|---|---|
| Compiles | `cargo check --workspace --all-targets --all-features` | DONE for L1 to L6 |
| Tests pass | `cargo test --workspace --all-targets`; again with `--no-default-features -p loom -p loom-cli` | DONE for L1 to L6 |
| No warnings | clippy with `-D warnings`; `cargo fmt --all --check` | DONE for L2 to L6: no warnings in any package |
| Dependencies and licences | `cargo deny check` | DONE for L1 to L6 |
| No old name | G1 search | DONE for L1 to L6 (source and release programs) |
| Company links open only on click; licences view shows the MIT notice | app tests and smoke check | DONE for L1: app tests and rendered screens pass, both links clicked by hand on 2026-12-23 |
| No hidden traffic | `tests/offline_guard.rs` | DONE for L1 to L6. The idle release build held no network connection, and its servers listen on 127.0.0.1 only |

**Manual smoke checklist** (release build, empty data directory; run on Windows on 2026-12-24)
- [x] First launch creates `com.softcafesolution.loom/loom.db`; a second window opens read-only.
- [x] About page shows company details; both links and the licences view work. The links were clicked by hand in L1, not again.
- [x] Send GET and POST; cancel a slow request; save a response over 10 MB.
- [x] Bearer, Basic, API key and OAuth2 client credentials reach a local server correctly.
- [x] Variables, secrets and environments survive a restart; secrets are encrypted on disk.
- [x] Import and export Postman, cURL, OpenAPI, Insomnia and Bruno. Postman import and Loom export in the window; the other formats through the tests.
- [x] Collection runner, mock server, capture proxy, flow and load test each run once.
- [x] `loom-cli` runs a collection saved in the app and one from a file; `load`, `flow` and `mock` each run once; exit codes are 0, 1 and 2 as documented. All with the release program.
- [x] Main workflow works by keyboard only, in both themes.

## Critical files

Paths after rename: `Cargo.toml`, `build.rs`, `src/app/mod.rs`, `src/app/boot.rs`, `src/app/update/request/`, `src/state/tabs/`, `src/ui/theme.rs`, `src/ui/fonts.rs`, `src/ui/start/`, `src/ui/sidebar/nav/`, `src/ui/components/shuttle/`, `src/ui/widgets/key_target.rs`, `src/gallery.rs`, `assets/brand/`, `src/ui/splash.rs`, `crates/loom-cli/`, `crates/loom-store/migrations/`, `crates/loom-store/src/{schema,data_dir,vault}.rs`, `crates/loom-http/src/{client,download,response,transport}.rs`, `src/app/update/download.rs`, `src/app/boot/bench.rs`, `scripts/measure.ps1`, `docs/PERFORMANCE.md`, `crates/loom-formats/src/import/{registry,swagger}.rs`, `crates/loom-formats/src/import/postman/`, `crates/loom-graphql/`, `crates/loom-formats/src/import/{insomnia,bruno}/`, `crates/loom-formats/src/import/swagger/export.rs`, `src/ui/request/graphql/`, `src/ui/widgets/suggestion_host.rs`, `src/app/update/graphql/`, `vendor/iced-code-editor/`, `.github/workflows/`, `packaging/linux/`, `THIRD_PARTY_NOTICES.md`, `RUST_LICENCES.md`, `scripts/licences.py`, `scripts/try-cli.sh`, `crates/loom-core/src/charset.rs`, `src/ui/settings/licences.rs`.
