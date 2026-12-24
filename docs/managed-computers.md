# Loom on managed computers

For administrators who install Loom in a bank or another organisation. How Loom protects data, and what it does not protect, is in [SECURITY_AUDIT.md](SECURITY_AUDIT.md).

## 1. Check the download

Every release has `SHA256SUMS` and `loom-components.cdx.json`, a CycloneDX list of every library in Loom that vulnerability scanners can read.

```
sha256sum --check --ignore-missing SHA256SUMS
gh attestation verify loom-windows-x86_64.zip --repo softcafeltd/loom
```

The second command proves that the file was built by the release workflow of this repository, and names the commit. The release notes say whether the programs are signed. If your organisation allows only signed programs, sign an unsigned build with your own certificate, or build it yourself with `python scripts/release.py build`.

## 2. Install it where users cannot change it

| System | Program | Policy |
|---|---|---|
| Windows | `C:\Program Files\Loom\` | `C:\Program Files\Loom\policy.json` |
| macOS | `/Applications/Loom.app` | `/Library/Application Support/Loom/policy.json` |
| Linux | `/opt/loom/` | `/etc/loom/policy.json` |

Unpack the program there as an administrator. Only administrators may have write access to the program and to the policy. Loom does not update itself: install new versions the same way.

## 3. Write the policy

```json
{
  "require_encryption": true,
  "require_valid_certificates": true,
  "allowed_hosts": ["*.bank.example", "10.20.0.5:8443", "proxy.bank.example:3128", "localhost", "127.0.0.1"],
  "allow_scripts": true,
  "allow_capture": false,
  "allow_history": false
}
```

| Rule | Effect | Without it |
|---|---|---|
| `require_encryption` | Nothing is saved on a computer without a system keyring | The user decides; on for new data |
| `require_valid_certificates` | Certificate checks cannot be turned off, and `loom-cli --insecure` is an error | The user decides |
| `allowed_hosts` | Loom connects only to these hosts | Every host |
| `allow_scripts` | When `false`, a request that has a script fails | Allowed |
| `allow_capture` | When `false`, the capture proxy does not start | Allowed |
| `allow_history` | When `false`, sent requests are not recorded. Entries already there stay until they are cleared | Allowed |

An entry of `allowed_hosts` is `api.bank.example`, `api.bank.example:8443` or `*.bank.example`, which does not include `bank.example` itself. An address is an entry too, but a range such as `10.0.0.0/8` is not. The list covers requests of every protocol, redirects, `pm.sendRequest`, runs, load tests, captured programs and Git. Add these when they are needed:

- the company proxy, because everything passes through it
- the Git server
- `localhost` and `127.0.0.1`, for Loom's own mock servers

The app and `loom-cli` read the policy when they start, before any setting. Settings that it decides show as locked. If the file cannot be read, or has a rule that Loom does not know, nothing is sent and the status bar says so. Check a new policy on one computer first: `loom-cli run <collection>` prints what is wrong.

## 4. Know the limits

The policy stops mistakes, and collections or scripts that try to send data elsewhere. It does not stop a user who can run other programs, or a changed copy of Loom. For that, allow only approved programs (AppLocker, App Control for Business or the like), and filter traffic in the network as well.

The list of hosts does not cover proxies that are set in the user's own Git configuration.

## 5. Look after the data

- The data is in the user's profile: `%APPDATA%\com.softcafesolution.loom` on Windows. The key is in the system keyring. A copy of the folder alone does not show bodies, history or credentials, but names, addresses and scripts are readable.
- Without the key the encrypted data is lost. Ask users to keep the recovery key from **Settings > Security** in the password store of the organisation.
- For a company certificate authority, use the system's trust store. Loom reads it.
- Do not install the certificate for HTTPS capture for a whole computer.

## 6. Before you rely on it

The maintainers reviewed the code themselves. Have an independent penetration test done before Loom handles production data. To report a problem, follow [SECURITY.md](../SECURITY.md).
