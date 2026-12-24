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

> Loom is at version 0.1.0 and under active development. There is no packaged release yet; [build it from source](#build-from-source).

## What it does

**Send requests.** HTTP, GraphQL, WebSocket, Socket.IO, MQTT, gRPC (including streaming) and Server-Sent Events. Per-request timeouts, proxies, custom certificate authorities and mutual TLS.

**Stay organised.** Collections with folders, environments, global and collection variables, request history, and tabs that come back when you reopen the app. Ctrl/Cmd+K searches requests and runs any command.

**Authenticate.** Bearer, Basic, API key, cookie, JWT, OAuth 2.0 (existing token, client credentials, password), Digest and AWS Signature v4. Requests can inherit auth from their folder or collection.

**Keep secrets safe.** Saved credentials are encrypted with a key held by your operating system's keyring. Loom warns before a secret would leave in a URL or go to an unexpected host, and asks before changing data in an environment you marked as protected.

**Explore GraphQL.** Fetch a schema, or open one from a file, then browse its types, add fields to the query, get names suggested and see mistakes marked while typing.

**Test.** Write checks without code, or JavaScript with the `pm.*` API ([guide](docs/scripting.md)). Run whole collections, repeat them over a CSV or JSON file, compare with recorded responses, and check responses against an OpenAPI contract.

**Go further.** Local mock servers, a capture proxy ([HTTPS guide](docs/https-capture.md)), visual request flows and load tests.

**Automate.** `loom-cli` runs collections, flows, load tests and mock servers without the app, with JSON, JUnit and HTML reports ([guide](docs/cli.md)).

**Share with Git.** Commit collections to any Git repository from the Source Control panel. Credentials are removed from the files first.

**Move your work.** Import Postman, Insomnia, Bruno, OpenAPI/Swagger, HAR, cURL and HTTPie. Export Postman, OpenAPI 3, HAR, cURL and Loom's own format, or generate code in several languages.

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
