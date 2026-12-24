# Capture and inspect HTTPS traffic

Loom's capture proxy passes HTTPS connections through without reading them. To see inside the connections to hosts you choose (**Hosts** in the **Capture** view, **Decrypt HTTPS for**), a program has to trust the certificate Loom signs with. Loom never installs that certificate for you.

HTTPS capture needs encrypted storage (**Settings > Security**), because the certificate's private key must never be on disk unencrypted. It is not available on a computer without an OS keyring.

Only programs that know the proxy's login can use it. **Copy proxy settings** in the Capture view gives them the address with the login, or the user name and password for a program that asks. The password is new each time Loom starts.

## 1. Export the certificate

Open **Settings > Security > HTTPS capture certificate** and choose **Export certificate…**. The first export creates the certificate. The page shows its name and SHA-256 fingerprint, so you can recognise it later.

> **Trust it as narrowly as you can.** A system that trusts this certificate accepts any site signed with Loom's key. Prefer the per-program settings below, and remove the certificate when you are done.

## 2. Trust it in one program (recommended)

| Program | Setting |
|---|---|
| curl | `curl --cacert loom-ca.pem -x http://loom:PASSWORD@127.0.0.1:PORT https://…` |
| Node.js | `NODE_EXTRA_CA_CERTS=loom-ca.pem` |
| Python requests | `REQUESTS_CA_BUNDLE=loom-ca.pem` |
| Python (ssl), OpenSSL tools | `SSL_CERT_FILE=loom-ca.pem` |
| Go (Linux) | `SSL_CERT_FILE=loom-ca.pem` |
| Git | `git -c http.sslCAInfo=loom-ca.pem …` |
| Java | `keytool -importcert -file loom-ca.pem -alias loom -keystore capture.jks`, then `-Djavax.net.ssl.trustStore=capture.jks` |
| Firefox | Settings, Privacy & Security, Certificates, View Certificates, Authorities, Import |

`REQUESTS_CA_BUNDLE` and `SSL_CERT_FILE` replace the usual list of authorities, so the program then trusts only hosts that Loom intercepts.

## 3. Trust it in the whole system

Only when a program has no setting of its own.

**Windows (current user):**

```
certutil -user -addstore Root loom-ca.pem
```

Remove it: run `certmgr.msc`, open Trusted Root Certification Authorities, Certificates, and delete "Loom Local Proxy CA …".

**macOS (login keychain):**

```
security add-trusted-cert -r trustRoot -k ~/Library/Keychains/login.keychain-db loom-ca.pem
```

Remove it: open Keychain Access, find "Loom Local Proxy CA …" and delete it.

**Debian, Ubuntu:**

```
sudo cp loom-ca.pem /usr/local/share/ca-certificates/loom-ca.crt
sudo update-ca-certificates
```

Remove it: delete that file and run `sudo update-ca-certificates --fresh`.

**Fedora, RHEL:**

```
sudo cp loom-ca.pem /etc/pki/ca-trust/source/anchors/loom-ca.pem
sudo update-ca-trust
```

Remove it: delete that file and run `sudo update-ca-trust`.

## When a program still refuses

Some programs accept only certificates they know (pinning), and some ignore the system's list. Loom notices the refused connection, marks the host, and passes its next connections through without decrypting them.

## Replacing the certificate

**Replace certificate** in the same place creates a new key and forgets the old one. Remove the old certificate from every program and system you added it to; the page shows its fingerprint. Then export and trust the new one.

## Changing calls

**Rules** in the Capture view apply to decrypted hosts as well. Give a rule that sets a credential, such as `Authorization`, the hosts it is for: without them it is added to every call that passes through.
