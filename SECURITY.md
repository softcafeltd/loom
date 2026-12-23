# Security policy

## Reporting a vulnerability

Please do not open a public issue. Use **Report a vulnerability** in the [Security tab](https://github.com/softcafeltd/loom/security) on GitHub, or email <info@softcafesolution.com>.

Include the version and platform, what the problem allows, and steps to reproduce it. Leave out real credentials and private data.

We will confirm that we received your report, tell you what we find, and agree a disclosure date with you. We credit reporters unless they prefer otherwise.

## Supported versions

Security fixes go into the latest release and the `main` branch.

## In scope

- The Loom app, `loom-cli` and the crates in `crates/`
- The release workflow and packaging files

We especially want to hear about secrets leaking into Git, exports or logs, scripts escaping their limits, unsafe file paths during import, network traffic nobody asked for, and crashes on crafted input.

Problems that need someone who can already run programs as your user are out of scope.

## Background

[docs/SECURITY_AUDIT.md](docs/SECURITY_AUDIT.md) describes how Loom handles network access, stored secrets, scripts and HTTPS capture.
