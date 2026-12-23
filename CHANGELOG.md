# Changelog

Notable changes to Loom. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and Loom follows [Semantic Versioning](https://semver.org/) from 1.0.

## [Unreleased]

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

### Changed

- OpenAPI import turns security schemes into Bearer, Basic, API key or OAuth 2.0 settings with variables in place of secrets. Paths use `/pets/:id`, requests take the auth of their collection, and optional query parameters come switched off.
