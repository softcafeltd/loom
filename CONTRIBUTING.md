# Contributing to Loom

Thank you for helping. By taking part you agree to the [Code of Conduct](CODE_OF_CONDUCT.md).

- **Bugs and ideas:** [open an issue](https://github.com/softcafeltd/loom/issues/new/choose).
- **Vulnerabilities:** report them privately, as described in [SECURITY.md](SECURITY.md).
- **Code:** small fixes can go straight to a pull request. Discuss features and behaviour changes in an issue first.

## Set up

Follow [Build from source](README.md#build-from-source), then read the [development guide](docs/DEVELOPMENT.md).

Before you push:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-targets
```

Run `cargo deny check` as well if you changed dependencies.

## Project rules

- **Local first.** No telemetry, no update check, no network call the user did not ask for. `tests/offline_guard.rs` checks this.
- **Layers.** Crates under `crates/` never depend on the user interface. Dependencies point from the app and `loom-cli` down to `loom-core`.
- **Saved formats are stable.** `src/golden_tests.rs` pins them. If one fails, fix the code unless you meant to change the format.
- **Never panic on input.** Release builds abort on a panic.
- **No `unsafe`, no git dependencies, no submodules.**
- **Tests.** A fix comes with a test that fails without it.

## Pull requests

1. Branch from `main` and keep to one fix or feature.
2. Add tests, and a line in [CHANGELOG.md](CHANGELOG.md) if users will notice the change.
3. Write commit messages in the [Conventional Commits](https://www.conventionalcommits.org/) style, for example `fix: keep cookies across redirects`.
4. Fill in the pull request template. Checks must pass.

AI-assisted changes are welcome. You are responsible for every line: understand it, run it, and be ready to explain it.

## Contributor licence agreement

Loom is licensed under the [GPL, version 3 or later](LICENSE). SoftCafe IT Solution Ltd. may also offer Loom under other terms, so contributors need to sign a contributor licence agreement before their first change is merged.

The agreement text is being prepared. Until it is published, we can discuss and review pull requests but cannot merge outside contributions.

Never put real credentials or private collections in issues, tests or fixtures.
