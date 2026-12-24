# Loom: security hardening plan

*Living document. Status values: `NOT STARTED` / `IN PROGRESS` / `BLOCKED` / `IN REVIEW` / `DONE`. A phase cannot be marked `DONE` until every exit-criteria box in it is ticked. Task IDs are stable once published. To resume, read the dashboard and take the next unblocked phase.*

Last updated: 2026-12-24 · **5 / 6 phases done** · Review finished at commit `f35053f`; S1 to S5 are done; S6 waits for a green CI run, a run of the release workflow and signing certificates

**This file describes flaws of versions before S1 to S6. It has been public since the push of 2026-12-24, together with the fixes. No version with these flaws was ever released.**

## Resume here

All of S1 to S6 is on `main`. What is left, in order:

1. Get CI green on Windows, macOS and Linux (S6.8).
2. Run the release workflow from `loom-foundation`. That is a rehearsal and publishes nothing (S6.9).
3. Add the signing certificates (S6.3, owner).
4. Do the manual checks at the end of this file.
5. Release from `main`. This publishes at once, without a draft.
6. Have an independent penetration test done before use in a bank (SG5, owner).

## Progress dashboard

| Phase | Name | Status | Blocks | Depends on |
|---|---|---|---|---|
| S1 | Vulnerable dependencies | DONE | S6 | plan approval |
| S2 | Credential leaks | DONE | S6 | plan approval |
| S3 | Untrusted repositories and files | DONE | S6 | S1 |
| S4 | Network settings and local servers | DONE | S6 | S2 |
| S5 | Data at rest | DONE | S6 | plan approval, D3 |
| S6 | Build chain, managed policy and retest | IN REVIEW | bank rollout | S1 to S5 |

| Gate | Condition | Status |
|---|---|---|
| SG1 | The owner approves this plan | met: approved by the owner on 2026-12-24 |
| SG2 | `cargo deny check` passes and no shipped library has a known, reachable vulnerability | met on 2026-12-24 |
| SG3 | Every proven finding has a test that fails without its fix | met on 2026-12-24 |
| SG4 | Release programs are built by CI and signed | not met: needs a rehearsal of the release workflow and the owner's certificates |
| SG5 | An independent penetration test has no open high finding | not met (the owner or the bank arranges it) |

## Context

Loom may be used inside a bank's internal network. It holds credentials, talks to internal services, and opens collections and Git repositories written by other people. The review covered four attackers: a hostile or taken-over server, the author of a hostile collection or repository, another user of the same computer, and someone who tampers with the build.

No review can prove that a program has no vulnerabilities. This one covers the source at `f35053f`, the 887 locked packages and the bundled C libraries. It was done by the same assistant that worked on the code, so it does not replace SG5.

### Known vulnerabilities in dependencies

The lock file was matched against 3,364 crates.io advisories from OSV; bundled C libraries were compared with their own release notes.

| Library | Shipped | Result |
|---|---|---|
| libgit2 | 1.9.4 | **Affected.** Fixes in 1.9.5 (CVE-2026-53583 to CVE-2026-53587), 1.9.7 and 1.9.8 (checkout writing outside the working folder, unbounded memory, CVE-2026-154462). Loom calls checkout at `crates/loom-git/src/vcs/history.rs:260`. 1.9.8 is a compatible update |
| OpenSSL | 4.1.0 | 19 CVEs, fixed in 4.1.1 and 4.1.2. Compiled through `Cargo.toml:55`, but no TLS goes through it and the Windows program contains no OpenSSL version text. The crate has no 4.1.1 build. Remove it |
| quick-xml | 0.39.4 | RUSTSEC-2026-0194 and -0195. Linux build tool only, not shipped. A compatible update removes it |
| lru | 0.16.4 | RUSTSEC-2026-0253, needs unwinding after a panic; release builds abort instead. Not reachable |
| git2 | 0.21.0 | RUSTSEC-2026-0706, in a function that Loom does not call |
| SQLite | 3.54.1 | CVE-2026-154740 in FTS5, no released fix. Loom does not use FTS5; S6 compiles it out |
| AWS-LC | aws-lc-sys 0.47.0 | Not affected by the bulletins found |
| yaml-rust, bincode, unsafe-libyaml, paste, ttf-parser, rustybuzz and others | | Unmaintained, no known vulnerability |

### Audit findings

"Proven" means that a throwaway program reproduced it on 2026-12-24. "Read" means that it follows from the source and was not run.

| ID | Severity | Finding | Evidence | Basis |
|---|---|---|---|---|
| F1 | High | After a redirect to another host, Loom answers that host's Digest challenge with the user name and a password hash that can be cracked offline | `crates/loom-http/src/transport.rs:196` | Proven |
| F2 | High | "Allowed hosts" is checked only for requests sent from a tab. `pm.sendRequest`, the collection runner, flows, load tests and `loom-cli` never check it, so an imported script can send secrets anywhere | `src/app/request_ops.rs:318`, `crates/loom-http/src/fetch.rs` | Script path proven, others read |
| F3 | Medium | `https:///evil.test/` passes the allowed-hosts check and goes to `evil.test` | `crates/loom-core/src/leaks.rs:249` | Proven |
| F4 | High | A pull puts local secrets back into a request even when the pulled version has a new URL, so the next send gives the secret to the new host. Imported and pulled scripts run on send without a question | `crates/loom-git/src/vcs/secrets.rs:24`, `src/app/update/git/sync.rs:212` | Read |
| F5 | High | libgit2 1.9.4 opens and checks out untrusted repositories | `crates/loom-git/src/vcs/history.rs:260` | Version confirmed; eight hostile checkouts on Windows did not escape |
| F6 | Medium | Fetch, pull and push run the system `git` with the repository's own configuration, which can name programs to run | `crates/loom-git/src/vcs/remote.rs:74` | Read |
| F7 | Medium | A 967 KB spreadsheet response used about 510 MB of memory. Larger files can end the program | `src/services/spreadsheet.rs:71` | Proven |
| F8 | Medium | Scripts have no memory limit: a one-line script used 740 MB in 0.2 s. A script stopped after 15 s keeps using a processor core | `crates/loom-js/src/lib.rs:13` | Proven |
| F9 | Medium | "Open in browser" leaves the response in the temp folder for good, under a predictable name, and runs its scripts as a local file | `src/app/update/response.rs:214` | Read |
| F10 | Medium | WebSocket and Socket.IO ignore the custom CA, client certificate, TLS version and proxy settings. gRPC and MQTT ignore the proxy | `crates/loom-http/src/websocket.rs:48` | Read |
| F11 | Medium | The capture proxy has no login. On a shared computer another user can send through it with this user's client certificate and proxy login | `src/app/update/capture/proxy.rs:82` | Read |
| F12 | Medium | URLs, bodies, history, saved responses and the proxy password are stored unencrypted. Without a system keyring, secrets are too, unless "Require encryption" is on; it is off by default | `crates/loom-store/src/history.rs`, `src/state/network.rs` | Read |
| F13 | Medium | Release builds do not use `--locked`, actions are pinned by tag instead of commit, and there is no component list or provenance. The local build is unsigned and contains the builder's folder paths | `.github/workflows/release.yml:111` | Read; paths and signature checked |
| F14 | Low | The mock server lets any website read its answers by default and does not check the Host header | `crates/loom-core/src/mock/mod.rs:62` | Read |
| F15 | Low | TLS options that cannot be used fall back to the defaults, which drops a TLS 1.3-only setting. Certificates are still checked | `src/app/mod.rs:447` | Read |
| F16 | Low | Repository files and `loom-cli` sources are read without a size limit, and a symlinked `global.json` is followed | `crates/loom-git/src/vcs/files.rs:436`, `crates/loom-cli/src/source.rs:166` | Read |
| F17 | Low | Sealed values are not tied to their field, so someone who can write the database can swap them | `crates/loom-store/src/vault.rs:101` | Read |
| F18 | Low | A custom data folder gets no access restriction on Windows. The default folder inherits a private one | `crates/loom-store/src/data_dir.rs:132` | Read; default folder checked |
| F19 | Low | Secrets given to `loom-cli` as arguments show in the process list | `crates/loom-cli/src/args.rs` | Read |
| F20 | Medium | Found in the retest. Linux programs contain libdbus 1.14.4, and CVE-2026-143951 (fixed in 1.16.6) lets another program on the same bus forge a reply. Loom uses the session bus only. Fixed in S6.7 | `Cargo.toml`, `keyring` features | Read |

### Checked and found sound

- Certificates are checked by default, and turning that off shows in the app. Redirects drop credential headers for another host and refuse HTTPS to HTTP with a body.
- Secrets use XChaCha20-Poly1305 with random nonces and a key in the system keyring. SQL uses parameters. Reports escape their content.
- JSON Schema `$ref` cannot read files or URLs: those features are off at `crates/loom-core/Cargo.toml:16`.
- The proxy and mock server listen on `127.0.0.1` only. HTTPS interception is off by default.
- Workspace code forbids `unsafe`, with one justified exception. The Windows program has ASLR and DEP; Control Flow Guard is off.
- No telemetry, no updater. A pattern search of the current source found private keys only in test fixtures. The full Git history was not searched by content.

## Decisions log

| ID | Decision | Rationale | Status |
|---|---|---|---|
| D1 | Remove OpenSSL instead of updating it | Nothing uses it and no fixed crate exists | AGREED |
| D2 | A request blocked by "Allowed hosts" fails in the runner, flows, load tests, scripts and `loom-cli`; tabs keep the question | Nobody is there to answer in a run | AGREED |
| D3 | Seal history, saved responses and the proxy password with the existing vault instead of adding SQLCipher | No new dependency. Request names and URLs in collections stay readable | AGREED |
| D4 | No new dependency in any phase | Gate G4 | AGREED; one exception, D6 |
| D5 | Build SQLite without full-text search | CVE-2026-154740 has no released fix, and Loom does not use the module | AGREED |
| D6 | Add the package `async-fs` | The Rust D-Bus library needs it, and it removes libdbus with CVE-2026-143951 | AGREED |

# Phase S1: Vulnerable dependencies

`Status: DONE` · Blocks S3, S6 · Depends on plan approval · Est: small

- [x] S1.1 Update the lock file within compatible versions: libgit2 1.9.8, quick-xml 0.39.4 gone, current TLS and HTTP crates.
- [x] S1.2 Drop `vendored-openssl` and confirm that `openssl-sys` leaves the graph on all three systems.
- [x] S1.3 Remove advisory exceptions that no longer apply from `deny.toml`; give a reason for each one left. `cargo deny` does not report lru (no unwinding in release builds), so it needs no exception.
- [x] S1.4 Regenerate the licences. The script now lists the packages that are really linked instead of every optional one.

## 1. Backend Architecture
No API change. Git, HTTP and storage tests run again on the new versions.

## 2. Database Schema & Flyway Migrations
None.

## 3. Frontend Integration Requirements
None.

**Exit criteria**
- [x] `cargo deny check` passes, and the OSV match lists nothing reachable
- [x] All tests pass with and without optional features

# Phase S2: Credential leaks

`Status: DONE` · Blocks S4, S6 · Depends on plan approval · Est: medium

- [x] S2.1 (F1) Answer a Digest challenge only on the origin the user addressed.
- [x] S2.2 (F3) Read the host with the same URL parser that sends the request; treat an unreadable host as not allowed.
- [x] S2.3 (F2) Enforce allowed hosts in one place that the runner, flows, load tests, `pm.sendRequest` and `loom-cli` share, on redirects too.
- [x] S2.4 (F4) When a pull changes where a request goes, do not put its secret back without a question.
- [x] S2.5 (F4) Ask before scripts from an import or a pull run for the first time, and again when they change.
- [x] S2.6 (F19) Let `loom-cli` read secrets from environment variables, and document it.

## 1. Backend Architecture
A host rule in `loom-core` beside `find_leaks`. The transport applies it per hop. `loom-cli` exits with a failure that names the host.

## 2. Database Schema & Flyway Migrations
`3__collection_reviews.sql`: one row for each collection, and one for the global scripts, that has something nobody has looked at yet: whether it has new scripts, and its new hosts. A collection without a row is trusted, so existing data runs unchanged. The row goes when the user trusts it or deletes the collection.

## 3. Frontend Integration Requirements
One question before the first send from a changed collection. It lists the new hosts and says whether there are new scripts. Every message that can send passes the same check in `src/app/update/review.rs`. A host that is not allowed fails the request with "Not sent: … is not in the allowed hosts of …".

**Exit criteria**
- [x] Each of F1 to F4 has a test that fails without the fix
- [x] Existing collections run unchanged when "Allowed hosts" is empty

# Phase S3: Untrusted repositories and files

`Status: DONE` · Blocks S6 · Depends on S1 · Est: medium

- [x] S3.1 (F5) Refuse a checkout whose tree has symlinks, submodules or duplicate names.
- [x] S3.2 (F6) Run `git` with hooks, `core.fsmonitor`, submodules and `ext::` addresses off; ask before using a repository that makes a setting not known to be harmless.
- [x] S3.3 (F7) Parse spreadsheets in a process with a memory limit. This replaces the planned check of the unpacked size, which a file can state wrongly.
- [x] S3.4 (F8) Run scripts in a separate process with a memory limit, so that a stopped script ends. The engine has no memory limit of its own.
- [x] S3.5 (F9) Write previews to a private folder with a random name, disable scripts in them, and delete them at exit and at start.
- [x] S3.6 (F16) Limit file sizes and refuse symlinks in the Git store and `loom-cli`.

## 1. Backend Architecture
`loom-sandbox` starts the program a second time as a worker, whose heap ends the process at 256 MB. Its allocator is the only unsafe code, so the workspace lint went from `forbid` to `deny`. Checks on repositories are in `crates/loom-git/src/vcs/guard.rs`, previews in `src/services/previews.rs`. The unsafe `set_var` in the Linux start-up, which `forbid` had rejected there, is gone.

## 2. Database Schema & Flyway Migrations
None.

## 3. Frontend Integration Requirements
The Git panel lists the settings and offers "Cancel" and "Trust and continue"; `repos.json` keeps the answer in `trusted_settings`. Clear messages for a refused repository, an oversized sheet and a stopped script.

**Exit criteria**
- [x] The spreadsheet and script programs from the review stay under a fixed memory limit
- [x] A repository with a hostile configuration runs no program
- [x] No preview file is left after exit

# Phase S4: Network settings and local servers

`Status: DONE` · Blocks S6 · Depends on S2 · Est: medium

- [x] S4.1 (F10) Give WebSocket and Socket.IO the app's CA, client certificate, TLS version and proxy.
- [x] S4.2 (F10) Send gRPC and MQTT through the proxy, and refuse with a clear message a proxy of a kind that cannot be used. Undecrypted HTTPS connections through the capture proxy went around the company proxy too; they no longer do.
- [x] S4.3 (F15) Fail instead of falling back when TLS options cannot be used.
- [x] S4.4 (F11) Require a random login on the capture proxy, and do not lend it the client certificate by default.
- [x] S4.5 (F14) Turn cross-origin access off by default in new mocks, and check the Host header.

## 1. Backend Architecture
One connector in `loom-http` (`connect.rs`, `proxy.rs`) for every protocol that reqwest does not speak. It asks the proxy with `CONNECT`, and decides with the matcher that reqwest uses which hosts go direct.

## 2. Database Schema & Flyway Migrations
None. Saved mock settings keep their value; a mock without saved settings gets the new default.

## 3. Frontend Integration Requirements
"Copy proxy settings" has the login in every form. **Hosts** has a switch for the client certificate when one is set. TLS and proxy errors appear on send.

**Exit criteria**
- [x] Each protocol refuses an untrusted, expired and wrong-host certificate in a test
- [x] No protocol goes around a configured proxy in a test

# Phase S5: Data at rest

`Status: DONE` · Blocks S6 · Depends on plan approval, D3 · Est: large

- [x] S5.1 (F12) Seal history, saved responses, run results and the proxy password.
- [x] S5.2 (F12) Turn "Require encryption" on for new data folders.
- [x] S5.3 (F12) Add settings to keep no history and to delete history after a number of days.
- [x] S5.4 (F17) Tie each sealed value to its table, row and field; still read the old form.
- [x] S5.5 (F18) Restrict a custom data folder to the current user on Windows.

## 1. Backend Architecture
A second sealed format, `enc:v2:`, in `loom-store`. History, runs, baselines, capture rules and the session are sealed whole. In requests, credentials and content are sealed field by field, so names and addresses survive a lost key (D3). `sealing.rs` converts old data one table at a time after a backup.

## 2. Database Schema & Flyway Migrations
`4__sealed_content.sql`: the conversion steps already done. Deletion by age uses the existing `history_by_time` index. `vault_meta` holds whether encryption is required.

## 3. Frontend Integration Requirements
History settings under **Settings > Security**, with a plain statement of what is encrypted. No progress display: a 64 MB database converts in 2 seconds.

**Exit criteria**
- [x] A search of the database files finds no test secret, body or response
- [x] A database from before the change opens with all data, and an interrupted conversion continues

# Phase S6: Build chain, managed policy and retest

`Status: IN REVIEW` · Blocks bank rollout · Depends on S1 to S5 · Est: medium

- [x] S6.1 (F13) Pin actions by commit, build with `--locked`, and use no shared cache in release jobs.
- [x] S6.2 (F13) Publish a component list, checksums and build provenance; remove builder paths; turn on Control Flow Guard.
- [ ] S6.3 (F13) Sign the Windows and macOS programs. This needs the owner's certificates.
- [x] S6.4 Read a policy file that only an administrator can change: require encryption and certificate checks, set allowed hosts, turn off scripts, capture or history.
- [x] S6.5 Update `docs/SECURITY_AUDIT.md`, and add a way to report vulnerabilities and an installation guide for banks.
- [x] S6.6 Repeat this review on the finished version, and add a daily advisory check to CI. The attack programs of the first review no longer work. New: F20.
- [x] S6.7 (F20) Reach the Linux keyring through zbus instead of libdbus, ban the C library in `deny.toml`, and test against a real Secret Service in CI.
- [ ] S6.8 Build, lint and test on Windows, macOS and Linux in CI, and fix what fails. Fixed so far: `actions/checkout` 4.4.0 cannot read a repository with SHA-256 object names (now 7.0.1), unused title bar code on macOS failed clippy, and test certificates lasted longer than the 825 days Apple allows (now one year, from `crates/loom-testkit/src/tls.rs`). The test jobs now run every test program even after one fails.
- [ ] S6.9 Rehearse the release workflow from a branch other than `main`: programs, checksums, component list and the `loom-cli` downloads. The provenance and publishing steps run only on `main`, so the first release is their first test.

## 1. Backend Architecture
The policy loads before settings and wins over them, in the app and in `loom-cli`. An unreadable policy stops sending instead of being ignored.

## 2. Database Schema & Flyway Migrations
None.

## 3. Frontend Integration Requirements
Settings fixed by the policy show as locked, with the reason.

**Exit criteria**
- [ ] CI is green on all three systems
- [ ] CI produces signed programs with a component list
- [ ] Gates SG2 to SG4 are met

## Verification

| Claim | How | Status |
|---|---|---|
| A foreign host gets no Digest answer | redirect test in `crates/loom-http/tests/wire.rs`, and the program of the review | DONE |
| No path sends a secret to a host that is not allowed | one test per sender: tab, runner, load test, script, live connections, gRPC, `loom-cli`, Git | DONE |
| The Linux keyring works without libdbus | builds for Linux on Windows; `the_secret_service_keeps_the_key` runs in CI | DONE |
| Hostile files stay within limits | tests with generated files; hostile scripts run through `loom-cli` | DONE |
| Stored data is unreadable without the key | byte search in `crates/loom-store/tests/sealing.rs` | DONE |
| The policy holds for every protocol | each of its 8 checks switched off makes a test fail | DONE |
| CI passes on Windows, macOS and Linux | [first run](https://github.com/softcafeltd/loom/actions/runs/51520562399) failed at the checkout; [second run](https://github.com/softcafeltd/loom/actions/runs/51524176749) passed 12 of 14 jobs, and two macOS jobs got no runner; [third run](https://github.com/softcafeltd/loom/actions/runs/51545436006) passed 13 of 14, and the macOS test with all features failed on test certificates. The fix waits for a run | IN PROGRESS |
| The release workflow works | a run on GitHub | NOT STARTED |
| No connection while idle | sockets of an idle release build watched for 45 s on Windows: none opened. A packet capture needs administrator rights and is still to be done | IN REVIEW |

Manual checks:

- [ ] Pull a repository in which a URL changed, and see the question
- [ ] Import a collection with a script, and see the question
- [ ] Use a company CA and proxy with each protocol
- [ ] Open a data folder from the previous version

## Critical files

- `Cargo.toml`, `Cargo.lock`, `deny.toml`
- `crates/loom-http/src/transport.rs`, `fetch.rs`, `websocket.rs`, `connect.rs`
- `crates/loom-core/src/leaks.rs`
- `crates/loom-git/src/vcs/history.rs`, `remote.rs`, `secrets.rs`, `files.rs`
- `crates/loom-js/src/lib.rs`
- `crates/loom-store/src/vault.rs`, `history.rs`, `data_dir.rs`, and its migrations
- `src/app/request_ops.rs`, `src/app/update/response.rs`, `src/services/spreadsheet.rs`
- `crates/loom-core/src/policy.rs`, `crates/loom-store/src/policy.rs`, `crates/loom-http/src/guard.rs`
- `.github/workflows/ci.yml`, `release.yml`, `advisories.yml`, and `scripts/release.py`
