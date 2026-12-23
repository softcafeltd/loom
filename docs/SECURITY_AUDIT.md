# Security review

How Loom handles network access, secrets, scripts and HTTPS capture, and which risks remain. To report a vulnerability, follow [SECURITY.md](../SECURITY.md).

This is a review of the source code by the maintainers. No outside party has audited Loom, and a network capture of the running app is still to be done.

## Network access

| Area | Behaviour |
|---|---|
| Telemetry, updates | None. No analytics, crash-reporting or updater library is included. |
| Requests | Go only to addresses the user enters, directly or through an import, script, flow or proxy setting. |
| GraphQL schemas | Fetched only when the user presses the button, with the same checks as a request: protected environments, leaking secrets, proxy and certificates. |
| Links | The About page opens the SoftCafe website or an email in the default program, only on a click. |
| Git | Clone, fetch, pull and push run the system's `git`, only when the user presses the button. |
| Redirects | At most 10. When a redirect leaves the original site, headers the user supplied are dropped, `Authorization` included. |
| TLS | Certificates are checked. A setting can turn this off, and the status bar shows it while it is off. |
| Local servers | Mock servers and the capture proxy listen on `127.0.0.1` only. |

`tests/offline_guard.rs` fails when the code names an unapproved outside host, or when the dependencies include a git source, an updater or a telemetry library. `cargo deny check` covers advisories, licences and sources.

## Stored secrets

**What is protected.** Auth fields, cookies, credential headers, and variables marked secret are encrypted in `loom.db`. Names, URLs, bodies and everything else stay readable.

**Against whom.** Someone who gets a copy of the database, for example from a backup or a synced folder. Not against programs running as the same user, which can ask the keyring for the key as Loom does.

**How.** XChaCha20-Poly1305 with a random 256-bit key and a new random nonce for each value. The key is kept in Windows Credential Manager, macOS Keychain or the Linux Secret Service, under `com.softcafesolution.loom`, with a separate key for each data directory.

**Older copies.** A value typed before its variable was marked secret was stored readable until then. Loom overwrites replaced and deleted data in the database, and empties the database's journal when the app closes, so no readable copy stays in those files. After a crash the journal keeps it until the next normal close. Backups made in the meantime, and blocks an SSD has set aside, are outside Loom's reach.

**When it fails.**

- No keyring: secrets are stored unencrypted and the status bar says so. With **Require encryption** on, Loom opens read-only instead.
- Missing or wrong key: Loom opens read-only and asks for the recovery key. It never sends encrypted text as a credential.

**Command line.** `loom-cli` reads the same data and key, and never writes secrets. It stops with exit code 2 if the key is missing or wrong.

**Git and exports.** Credentials are removed unless the user chooses to include them in an export. Values of collection variables are kept, so secrets belong in an environment. Saved example responses have credential headers and token-like fields removed, but other content is kept.

**Remaining risks.**

- Secrets typed directly into a URL or body are stored as typed, in history too. The address kept with a GraphQL schema leaves out the query and any sign-in.
- A password inside a proxy address in Settings is stored unencrypted.
- Copying the recovery key puts it on the system clipboard.

## Files

- **Responses.** Loom keeps the first 10 MB of a body in memory. A larger one can be written to a file the user picks. The file appears under its name only when it is complete, and a cancelled or failed download leaves nothing behind.
- **Imports.** The Insomnia, Bruno, OpenAPI and GraphQL readers have seeded fuzz tests, because a release build ends on a panic. A Bruno folder is read without leaving it: links inside it are not followed.
- **OpenAPI export.** Credentials are always left out, whatever the "Include secrets" switch says. Loom also warns when a known secret is still in the text.

## Scripts

Scripts cannot read files or start programs. Their only network access is `pm.sendRequest`, at most 20 calls each. Loop, recursion and time limits stop runaway scripts. There is no memory limit.

## HTTPS capture

The capture proxy can decrypt HTTPS for hosts the user chooses. That needs a certificate authority, and a system that trusts it accepts any site signed with its key.

- The key is made on the user's machine when they first export the certificate. No key ships with Loom.
- The private key is stored only in encrypted form. Without a keyring, HTTPS capture is not available.
- Loom never installs the certificate. [The guide](https-capture.md) explains how to trust it in a single program, and how to remove it.
- Nothing is decrypted by default. Other connections pass through unread.
- Certificates of real servers are still checked, unless the user turned checking off.
- Captured traffic is kept in memory only.

**Remaining risk.** Someone who trusts the certificate system-wide, and then loses both the data directory and the keyring contents to an attacker, can be deceived by forged sites until they remove the certificate.
