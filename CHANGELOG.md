# Changelog

Notable changes to Loom. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and Loom follows [Semantic Versioning](https://semver.org/) from 1.0.

## [Unreleased]

## [0.2.0] - 2026-12-29

### Added

- OAuth 2.0 sign-in through the system browser (authorization code with PKCE), from a request or from the auth settings of a collection or folder. The redirect address is `http://127.0.0.1:8765/callback`, with a port you can change. While Loom waits, you can cancel or copy the login link.
- An access token with a refresh token is renewed before it expires, in the app, the runner, flows, load tests and `loom-cli`. The auth tab shows the expiry, with "Refresh now" and "Clear token". `loom-cli` does not save renewed tokens, and says so when the server replaces the refresh token.
- Postman, Insomnia and Bruno imports keep the authorization address, and Postman and OpenAPI exports write it.
- Typing `{{` lists the variables in scope, with their scope and value. Pick one with the arrow keys and Enter or Tab, or with the mouse. It works in the URL, parameters, headers, bodies, authorization fields, variable values, WebSocket, Socket.IO, gRPC and MQTT.
- A variable can refer to other variables, such as `{{base_url}}/v1`, up to 10 levels. One that refers back to itself is left as written. `pm.variables.replaceIn` in scripts follows the same rule.

### Changed

- A variable value that contains `{{name}}` is now expanded. Version 0.1.0 sent it as written.
- The list at the field replaces the row of variable buttons under the URL bar.

### Security

- Refresh tokens are encrypted, and kept out of Git and exports.
- The authorization address of an imported collection is listed with its other hosts for review.
- The D-Bus library is updated, so that one unusual message can no longer cut Loom off from the system bus on Linux (RUSTSEC-2026-0724). Saved keys are still found.

## [0.1.0] - 2026-12-24

### Added

- First version of the Loom desktop app.
- `loom-cli`, which runs collections, flows, load tests and mock servers from a terminal or CI.
- About page with company details and open-source licences.
- GraphQL schema explorer, with names suggested and mistakes marked while typing. A schema comes from the server or from a file, and stays available offline.
- Import from Insomnia (version 4 and 5 exports) and Bruno (an exported file or a collection folder), with their environments.
- Export of a collection as OpenAPI 3, in JSON or YAML. Loom lists what the format cannot hold, and never writes secrets.
- `loom-cli` runs Insomnia and Bruno collections, and takes `--env` from the file when it has an environment of that name.
- "Send again and save" writes a response of any size to a file. The viewer keeps showing the first 10 MB.
- `--data-dir <folder>` starts the app on another data folder.
- The release workflow also builds `loom-cli` for Windows, macOS and Linux, and tries each download before publishing.
- The licences view and every download include the licence of each Rust library in Loom.
- Responses in Latin-1, Windows-1252 and UTF-16 are shown as text. Saving one keeps its original bytes.

### Changed

- OpenAPI import turns security schemes into Bearer, Basic, API key or OAuth 2.0 settings with variables in place of secrets. Paths use `/pets/:id`, requests take the auth of their collection, and optional query parameters come switched off.

### Security

- Scripts and spreadsheets run in a separate process that ends at 256 MB of memory.
- Git hooks never run, and Loom asks before it uses a repository whose own settings can start programs.
- Branches with symbolic links, submodules or names that clash are not checked out.
- "Open in browser" shows a response without its scripts and remote content, and deletes the file afterwards.
- Files over 100 MB are refused in repositories and by `loom-cli`.
- WebSocket and Socket.IO use the certificate authority, client certificate and TLS version from Settings. WebSocket, Socket.IO, gRPC, MQTT and captured HTTPS connections use the proxy.
- TLS settings that cannot be used stop a request instead of being replaced by the defaults.
- Bodies, saved responses, history, run results, open tabs and settings are encrypted, not only credentials. The first start converts existing data and keeps a copy until the next one. Older versions can then read the data but not change it.
- An encrypted value opens only in the field it was saved in.
- New data folders require encryption. Without a system keyring, nothing is saved until **Require encryption** is turned off.
- History can be turned off or deleted after a number of days.
- On Windows, a data folder outside the user's profile is limited to the user.
- An administrator can set a policy for a computer: allowed hosts, encryption, certificate checks, scripts, capture and history. It applies to the app, `loom-cli` and Git.
- `loom-cli` refuses to record a baseline unencrypted where encryption is required.
- Linux builds reach the keyring through a Rust D-Bus library instead of libdbus 1.14.4, which has a known flaw (CVE-2026-143951). Saved keys are still found, and `libdbus-1-dev` is no longer needed to build.
- SQLite is built without full-text search, which Loom does not use and which has an unfixed flaw.
- Releases come with checksums, a list of components and build provenance, and contain no paths of the build computer.
- The capture proxy needs a login, and shows the client certificate only when asked to.
- New mocks no longer let web pages of other origins read their answers, and no mock answers calls that name another host. `loom-cli mock` has `--cors` to allow web pages.

### Fixed

- The second start on a new data folder no longer says that the vault key doesn't match. The key was filed under two names, one before the folder existed and one after. A key saved under the old name is found and kept.
- A value marked as secret after it was typed no longer stays readable in the database's journal once Loom is closed. Deleted values are overwritten.
- Typing while a dialog is open no longer changes the request behind it.
- `loom-cli <command> --help` shows the help of that command.
- Source Control shows the name of a changed flow, and the right branch before the first commit.

[Unreleased]: https://github.com/softcafeltd/loom/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/softcafeltd/loom/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/softcafeltd/loom/releases/tag/v0.1.0
