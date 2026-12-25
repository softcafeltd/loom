<p align="center"><img src="public/icon.png" width="112" alt="Loom logo"></p>

# Loom: open-source API client for Windows, macOS and Linux

[![CI](https://github.com/softcafeltd/loom/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/softcafeltd/loom/actions/workflows/ci.yml)
[![Licence: GPL-3.0-or-later](https://img.shields.io/badge/licence-GPL--3.0--or--later-blue)](LICENSE)

Loom is a fast, offline-first desktop app for testing REST, GraphQL, gRPC, WebSocket and MQTT APIs. It is a native, open-source alternative to Postman, written in Rust: no account, no telemetry, no browser engine.

Loom keeps your collections, environments and history on your own machine, and opens the Postman, Insomnia and Bruno collections, cURL commands and OpenAPI files you already have.

It comes as a desktop app and as `loom-cli`, which runs the same collections in a terminal or CI.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/app-dark.png">
  <img src="docs/images/app-light.png" alt="Loom with a collection on the left, a GET request in the middle and its JSON response on the right">
</picture>

Made by [SoftCafe IT Solution Ltd.](https://softcafesolution.com/)

> Current release: [Loom 0.1.0](https://github.com/softcafeltd/loom/releases/latest) for Windows, macOS and Linux. Loom is young and under active development.

[Download](#download) · [Features](#features) · [Command line](#command-line-and-ci) · [Is Loom for you?](#is-loom-a-postman-alternative-for-you) · [FAQ](#faq) · [Build from source](#build-from-source)

## Download

Get the files from the [latest release](https://github.com/softcafeltd/loom/releases/latest).

| System | Desktop app | Command line |
|---|---|---|
| Windows (x86_64) | `loom-windows-x86_64.zip` | `loom-cli-windows-x86_64.zip` |
| macOS (Apple silicon and Intel) | `Loom-macos-universal.dmg` | `loom-cli-macos-universal.zip` |
| Linux (x86_64) | `loom-linux-x86_64.tar.gz` | `loom-cli-linux-x86_64.tar.gz` |

The Windows and macOS builds of 0.1.0 are not code-signed, so SmartScreen or Gatekeeper warns when you first open them. Each release lists SHA-256 checksums, and you can check that a file was built by this repository:

```sh
gh attestation verify <file> --repo softcafeltd/loom
```

On Linux, `./install-desktop-entry.sh` in the extracted folder adds Loom to the application menu. Loom does not update itself; install new versions from the releases page.

## Features

### Protocols

| Protocol | What you can do |
|---|---|
| HTTP / REST | Query and path parameters, headers, cookies. Bodies: JSON, XML, HTML, text, JavaScript, URL-encoded, multipart and binary |
| GraphQL | Queries and variables, schema explorer, completion and validation |
| gRPC | Unary and streaming calls, with the schema from server reflection or `.proto` files |
| WebSocket and Socket.IO | Connect, send messages, read the message log |
| MQTT | Publish and subscribe, QoS levels and retained messages |
| Server-Sent Events | Watch events as they arrive |

Per-request timeouts, proxies, custom certificate authorities and client certificates (mutual TLS) are supported.

### Authentication

Bearer token, Basic, Digest, API key, Cookie, JWT, OAuth 2.0 (existing token, client credentials, password grant) and AWS Signature v4. A request can inherit auth from its folder or collection.

### Organise your work

- Collections and folders, with saved example responses
- Environments, global and collection variables, `{{variable}}` syntax, and values generated on each send
- Request history, and tabs that come back when you reopen the app
- Command palette (Ctrl/Cmd+K) to search requests and run commands
- Find and replace across the whole workspace
- Light and dark themes

### Read responses

- Formatted JSON with a JSONPath filter, and search in the body
- Headers, cookies, what was actually sent, and test results
- Compare responses, including the same request sent in two environments
- Preview of spreadsheet files (xlsx, xls, xlsb, ods)
- Save a response of any size to a file

### GraphQL schema explorer

Fetch a schema from the server or open one from a file, browse its types, add fields to the query, get names suggested and see mistakes marked while you type. A fetched schema stays available offline.

### Testing and automation

- **Checks without code:** status, time, size, header, body or JSONPath, with equals, contains, less than, exists, matches JSON schema and more
- **JavaScript** pre-request and test scripts with the Postman `pm.*` API ([guide and limits](docs/scripting.md))
- **Collection runner:** iterations from a CSV or JSON file, delays and saved reports
- **Contract testing** against an OpenAPI document, and comparison with a recorded baseline
- **Visual flows:** chain requests with conditions, loops, delays, variables and scripts
- **Load testing:** virtual users, ramp stages or a fixed request rate, with pass or fail thresholds such as `p95<500ms`

### Mock server and capture proxy

- Local mock server that answers with your saved examples
- Proxy that captures the calls of other programs, HTTPS included ([guide](docs/https-capture.md)), with breakpoints, rules that change calls, and HAR export

### Import, export and code generation

| | Formats |
|---|---|
| Import | Postman collections and environments, Insomnia 4 and 5, Bruno, OpenAPI and Swagger, HAR, cURL, HTTPie |
| Export | Loom, Postman, OpenAPI 3, HAR, cURL |
| Generate code | JavaScript (fetch, axios), Python (requests), Go (net/http), Rust (reqwest), Java (HttpClient), C# (HttpClient), PHP (cURL) |

### Git

Keep collections in any Git repository and work with it from the Source Control panel. Credentials are removed from the files first.

### Security

- Saved credentials, bodies, history and settings are encrypted with a key held by your operating system's keyring
- Warnings before a secret would leave in a URL or go to an unexpected host
- Confirmation before changing data in an environment marked as protected, and an optional list of allowed hosts
- Imported scripts and hosts are held until you have looked at them
- Scripts run in a separate process with a memory limit
- A computer-wide policy for administrators ([Loom on managed computers](docs/managed-computers.md))

## Command line and CI

`loom-cli` runs collections, flows, load tests and mock servers without the app. It reads Loom, Postman, Insomnia and Bruno files, writes table, JSON, JUnit and HTML reports, and exits with a non-zero status when a test fails.

```sh
loom-cli run collection.json --env Staging --reporter junit --out results.xml
loom-cli load collection.json --vus 50 --duration 2m --threshold "p95<500ms"
```

See the [command-line guide](docs/cli.md) for a GitHub Actions example.

## Is Loom a Postman alternative for you?

Loom fits if you want an API client that works without an account, keeps data on your own machine, shares collections through Git, and runs the same tests in CI. You can import your Postman collections and environments, and Postman `pm` scripts usually run as they are.

Loom is not the right choice yet if you need:

- Cloud sync, hosted team workspaces or hosted documentation
- OAuth 2.0 sign-in through the browser with automatic token refresh (planned)
- Separate workspaces (planned)
- Scripts that use `pm.vault`, `pm.visualizer`, or libraries such as lodash and moment
- A mobile or web version
- A long track record: 0.1.0 is the first release

## FAQ

**Is Loom free?** Yes. It is free software under the GPL, version 3 or later.

**Does it work offline?** Yes. Loom connects only where you send it.

**Do I need an account?** No.

**Can I move from Postman, Insomnia or Bruno?** Yes. Import a collection and its environments, read the import notes, and check your scripts against the [scripting limits](docs/scripting.md).

**Is it an Electron app?** No. It is a native app written in Rust with the iced toolkit.

## Privacy

Loom sends the requests you ask for, and nothing else: no account, no analytics, no update check. A link opens your browser only when you click it. The test `tests/offline_guard.rs` fails if a telemetry library or an unapproved outside host is added to the code. See the [security audit](docs/SECURITY_AUDIT.md).

## Build from source

You need [Rust](https://www.rust-lang.org/tools/install) 1.91 or newer and a C compiler (on Windows, the MSVC build tools). Linux and macOS also need CMake.

```sh
git clone https://github.com/softcafeltd/loom
cd loom
cargo run --release
```

Build the command-line tool with `cargo build --release -p loom-cli`.

On Debian or Ubuntu, install these first:

```sh
sudo apt-get install -y \
  libxkbcommon-dev libxkbcommon-x11-dev libxi-dev libx11-dev \
  libxcb1-dev libxcb-xkb-dev \
  pkg-config cmake build-essential
```

`cargo build --release --no-default-features` leaves out JavaScript scripting, MQTT and gRPC.

## Keyboard

Use Ctrl on Windows and Linux, Cmd on macOS. Settings, Shortcuts has the full list.

| Action | Keys |
|---|---|
| Send | Ctrl/Cmd+Enter |
| Command palette | Ctrl/Cmd+K |
| New tab, close tab | Ctrl/Cmd+T, Ctrl/Cmd+W |
| Save | Ctrl/Cmd+S |
| Focus the URL | Ctrl/Cmd+L |
| Copy as cURL | Ctrl/Cmd+E |
| Import cURL from the clipboard | Ctrl/Cmd+I |
| Filter a JSON response | Ctrl/Cmd+J |

## Contributing

Found a bug or missing a feature? [Open an issue](https://github.com/softcafeltd/loom/issues/new/choose). To change the code, start with the [contributing guide](CONTRIBUTING.md). Report security problems privately, as the [security policy](SECURITY.md) describes.

## Learn more

- [Command line](docs/cli.md) and [scripting](docs/scripting.md)
- [Development guide](docs/DEVELOPMENT.md): architecture, storage and testing
- [Loom on managed computers](docs/managed-computers.md)
- [Roadmap](ROADMAP.md)
- [Changelog](CHANGELOG.md)

## Licence

Copyright (c) 2026 SoftCafe IT Solution Ltd. and contributors.

Loom is free software under the [GNU General Public License, version 3 or later](LICENSE). Third-party notices are in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) and [RUST_LICENCES.md](RUST_LICENCES.md). The Loom and SoftCafe names and logos are covered by [TRADEMARKS.md](TRADEMARKS.md).

"Postman" is a trademark of Postman, Inc. Loom is independent and is not affiliated with or endorsed by Postman, Inc.
