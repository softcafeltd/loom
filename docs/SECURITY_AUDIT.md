# Security review

How Loom handles network access, secrets, scripts and HTTPS capture, and which risks remain. To report a vulnerability, follow [SECURITY.md](../SECURITY.md).

This is a review of the source code by the maintainers. No outside party has audited Loom, and a network capture of the running app is still to be done. An idle Loom opened no network connection in 45 seconds of watching its sockets on Windows.

## Network access

| Area | Behaviour |
|---|---|
| Telemetry, updates | None. No analytics, crash-reporting or updater library is included. |
| Requests | Go only to addresses the user enters, directly or through an import, script, flow or proxy setting. |
| GraphQL schemas | Fetched only when the user presses the button, with the same checks as a request: protected environments, leaking secrets, proxy and certificates. |
| Links | The About page opens the SoftCafe website or an email in the default program, only on a click. |
| Git | Clone, fetch, pull and push run the system's `git`, only when the user presses the button. Hooks, `core.fsmonitor`, submodules and `ext::` addresses are always off. |
| Redirects | At most 10. When a redirect leaves the original site, headers the user supplied are dropped, `Authorization` included. |
| TLS | Certificates are checked. A setting can turn this off, and the status bar shows it while it is off. The certificate authority, client certificate and TLS version from Settings apply to HTTP, WebSocket, Socket.IO, gRPC and MQTT. A setting that cannot be used is an error, never skipped. |
| Company proxy | Every protocol goes through the proxy set in Settings, and so do connections of the capture proxy. Only this computer and the listed hosts are reached directly. Without that setting, the proxies named by the environment apply, except to the capture proxy; MQTT follows only `ALL_PROXY`. |
| Local servers | Mock servers and the capture proxy listen on `127.0.0.1` only. Mocks answer only calls addressed to this computer by name, and other web pages can read the answers only when that is turned on. The capture proxy needs a login with a password that is new at every start. |

`tests/offline_guard.rs` fails when the code names an unapproved outside host, or when the dependencies include a git source, an updater or a telemetry library. `cargo deny check` covers advisories, licences and sources, and CI looks for new advisories every day.

**Allowed hosts.** An environment can list the hosts its secrets may reach. A request from a tab asks before it goes elsewhere; runs, flows, load tests, scripts and `loom-cli` refuse.

**Policy.** An administrator can limit the hosts, and decide about encryption, certificate checks, scripts, capture and history, in a file that users cannot change. It is checked where connections are opened, so no protocol goes around it. A policy that cannot be read stops everything. [managed-computers.md](managed-computers.md) describes it.

## Stored secrets

**What is protected.** These are encrypted in `loom.db`:

- auth fields, cookies, credential headers and variables marked secret
- request bodies, form fields and saved example responses
- history, runner and load test results, and recorded baselines
- open tabs and all settings, which include the proxy password
- capture rules

These stay readable, so that collections survive a lost key: names, addresses, query parameters, scripts, other headers, variables not marked secret, flows, mocks, API descriptions and the list of Git repositories. Repositories themselves are ordinary files.

**Against whom.** Someone who gets a copy of the database, for example from a backup or a synced folder. Not against programs running as the same user, which can ask the keyring for the key as Loom does.

**How.** XChaCha20-Poly1305 with a random 256-bit key and a new random nonce for each value. Each value is tied to its table, row and field, so a copy put anywhere else does not open. The key is kept in Windows Credential Manager, macOS Keychain or the Linux Secret Service, under `com.softcafesolution.loom`, with a separate key for each data directory.

**Data of older versions.** It is encrypted in this form at the first start, after a copy is made as `loom.db.pre-vault`. The copy is deleted at the next successful start. An interrupted conversion goes on at the next start. Older versions of Loom can then only read the data, not change it.

**Older copies.** A value typed before its variable was marked secret was stored readable until then. Loom overwrites replaced and deleted data in the database, and empties the database's journal when the app closes, so no readable copy stays in those files. After a crash the journal keeps it until the next normal close. Backups made in the meantime, and blocks an SSD has set aside, are outside Loom's reach.

**When it fails.**

- No keyring: with **Require encryption** on, as it is for every new data folder, Loom saves nothing and says so. With it off, data is stored unencrypted and the status bar says so.
- Missing or wrong key: Loom opens read-only and asks for the recovery key. It never sends encrypted text as a credential.

**History.** It can be turned off, or deleted after a number of days, under **Settings > Security**. By default the newest 100 requests are kept, without credentials.

**Data folder.** The default folder is in the user's profile. A folder elsewhere is limited to the user, the system and administrators; if that is not possible, Loom says so.

**Command line.** `loom-cli` reads the same data and key, and never writes secrets. It stops with exit code 2 if the key is missing or wrong.

**Git and exports.** Credentials are removed unless the user chooses to include them in an export. Values of collection variables are kept, so secrets belong in an environment. Saved example responses have credential headers and token-like fields removed, but other content is kept.

**Remaining risks.**

- Secrets typed directly into an address or a script are stored readable in the collection. The address kept with a GraphQL schema leaves out the query and any sign-in.
- Someone who can write to the database can put back an older copy of it, or delete data.
- Copying the recovery key puts it on the system clipboard.

## Files

- **Responses.** Loom keeps the first 10 MB of a body in memory. A larger one can be written to a file the user picks. The file appears under its name only when it is complete, and a cancelled or failed download leaves nothing behind.
- **Imports.** The Insomnia, Bruno, OpenAPI and GraphQL readers have seeded fuzz tests, because a release build ends on a panic. A Bruno folder is read without leaving it: links inside it are not followed.
- **OpenAPI export.** Credentials are always left out, whatever the "Include secrets" switch says. Loom also warns when a known secret is still in the text.

- **Previews.** "Open in browser" writes the response to `previews/` in the data folder, under a random name. The page runs no scripts and loads nothing from the network. Previews are deleted when Loom closes and when it starts.

## Git repositories from others

- **Settings.** A repository's own `.git/config` can name programs to run or send sign-ins elsewhere. Loom fetches, pulls and pushes only when it knows every such setting to be harmless; otherwise it lists them and asks. The answer holds for exactly those settings.
- **Hooks.** They never run, which includes those of Git LFS and of commit checkers. Use `git` itself where a hook is needed.
- **Checkout.** A branch that holds a symbolic link, a submodule, or two files whose names the file system cannot tell apart is refused before anything is written.
- **Working folder.** A repository whose settings place its files outside the opened folder is refused.
- **Files.** Links and files over 100 MB are not read, and never replaced or deleted.

## Scripts

Scripts cannot read files or start programs. Their only network access is `pm.sendRequest`, at most 20 calls each. Loop, recursion and time limits stop runaway scripts.

The app and `loom-cli` run scripts, and the app opens spreadsheets, in a second copy of the program that starts without the user's environment variables. That process ends when it uses more than 256 MB or takes too long, so a hostile script or file cannot take the computer's memory or bring Loom down. The process has the user's rights: it limits memory and time, and is not an operating-system sandbox.

## HTTPS capture

The capture proxy can decrypt HTTPS for hosts the user chooses. That needs a certificate authority, and a system that trusts it accepts any site signed with its key.

- The key is made on the user's machine when they first export the certificate. No key ships with Loom.
- The private key is stored only in encrypted form. Without a keyring, HTTPS capture is not available.
- Loom never installs the certificate. [The guide](https-capture.md) explains how to trust it in a single program, and how to remove it.
- Nothing is decrypted by default. Other connections pass through unread.
- Certificates of real servers are still checked, unless the user turned checking off.
- Captured traffic is kept in memory only.
- Servers see the user's client certificate for captured calls only when that is turned on under **Hosts**.

**Remaining risk.** Someone who trusts the certificate system-wide, and then loses both the data directory and the keyring contents to an attacker, can be deceived by forged sites until they remove the certificate.

## Libraries and builds

- **Known vulnerabilities.** Every Rust library, and the C code compiled into Loom, was compared with published advisories on 24 December 2026. One known flaw remains. The Linux programs contain libdbus 1.14.4 to reach the keyring, and CVE-2026-143951 lets another program on the same bus forge an answer to it. Loom uses only the session bus, which accepts only programs of the same user, and those can ask the keyring themselves. Windows and macOS builds do not contain it. SQLite is built without its full-text search, which has an open flaw (CVE-2026-154740) and which Loom does not use.
- **Memory safety.** Loom's own code is Rust and forbids `unsafe`, except in the allocator that limits memory. The C libraries are AWS-LC, SQLite, libgit2, zlib and Zstandard.
- **Releases.** CI builds them from locked versions, with actions fixed by commit and without a shared cache. Each release has checksums, a list of components and a proof of where it was built. The Windows programs use Control Flow Guard. The release notes say whether a program is signed.
