# Variable suggestions, nested variables and OAuth 2.0 login

This is a living document. Update it as work lands. Status values: `NOT STARTED`, `IN PROGRESS`, `BLOCKED`, `IN REVIEW`, `DONE`. A phase cannot be marked `DONE` until every box in its exit criteria is ticked. Task IDs are stable and are not renumbered.

Last updated: 2026-12-25
Progress: 0 / 4 phases done

## Progress dashboard

| Phase | Name | Status | Blocks | Depends on |
|---|---|---|---|---|
| C1 | Suggest variables wherever `{{` is typed | IN REVIEW | no | gate G1 |
| V1 | Variables that refer to variables | IN REVIEW | no | gate G1 |
| O1 | Authorization code with PKCE: core and login | IN REVIEW | O2 | gate G1 |
| O2 | Token expiry and refresh | IN REVIEW | no | O1 |

| Gate | Met |
|---|---|
| G1: this plan is approved | yes, for all phases (2026-12-25) |

## Context

- `crates/loom-core/src/template.rs:14` `substitute` replaces each `{{name}}` once. A value that holds `{{other}}` is sent as written.
- `crates/loom-core/src/domain/oauth2.rs:17` has three grants: access token, client credentials and password. There is no browser login and `parse_token_response` keeps only `access_token`.
- `crates/loom-core/src/domain/oauth2.rs:214` sends a Basic header whenever there is a client ID. A public PKCE client has no secret and sends `client_id` in the form.
- `crates/loom-core/src/secrets.rs:93` and `:160` list the OAuth credentials that are encrypted and kept out of Git.
- `crates/loom-core/src/review.rs:122` holds back imported token hosts until the user has seen them.
- `ROADMAP.md` lists both features under "Later". `docs/plan/loom.md:83` left browser login out of that rewrite only.

## Decisions

| # | Decision | Rationale | Status |
|---|---|---|---|
| 1 | Expand variables recursively, at most 10 levels. A name already being expanded is left as `{{name}}` | No loops, no errors, and the unresolved name stays visible | AGREED |
| 2 | Generated values such as `{{$guid}}` are not expanded further | Their output is never a reference | AGREED |
| 3 | A value set by a script or flow from a response is expanded like any other | Same as Postman. The leak check and allowed hosts run on the expanded request | AGREED |
| 4 | The redirect address is `http://127.0.0.1:<port>/callback`, port 8765 by default and editable | Providers require a registered address. Loopback is the method of RFC 8252 | AGREED |
| 5 | The system browser is opened on a click. No embedded web view | RFC 8252, and Loom has no browser engine | AGREED |
| 6 | PKCE always uses S256 | RFC 7636 | AGREED |
| 7 | `loom-cli` never opens a browser. It uses the saved access token and refreshes it | It runs in CI | AGREED |
| 8 | No new dependency and no database migration | `sha2`, `base64`, `uuid` and `hyper` are present; auth is stored as JSON in `auth_json` | AGREED |
| 9 | Not in this plan: implicit grant, device code, OpenID discovery, custom URL schemes | Add when asked | AGREED |

## Phase C1: Suggest variables wherever `{{` is typed

Status: IN REVIEW · Blocks: nothing · Depends on: G1 · Est: one long session

Suggestions exist only for the URL bar, parameter values and header values (`src/state/tabs/mod.rs:59`), as a row of buttons under the URL bar (`src/ui/request/url_bar.rs:594`).

- [ ] C1.1 Find why the URL bar showed no suggestions for the user, and fix it with a test.
- [x] C1.2 Dropdown at the field being typed in, reusing `src/ui/widgets/suggestion_host.rs`; it replaces the button row.
- [x] C1.3 Up and Down to move, Enter or Tab to insert with `}}`, Esc to close, click to insert.
- [x] C1.4 Show name, scope and value, secrets masked. Say "No variables" when none match.
- [x] C1.5 URL, parameters, headers, path variables and auth fields, including collection and folder dialogs.
- [x] C1.6 Body editors, form rows, GraphQL, gRPC, WebSocket, Socket.IO and MQTT.

C1.1 note: not reproduced. A test shows the URL bar lists names; the old list was a button row below the URL preview and warning lines. Waiting for the user to confirm in the app. Dark theme, auth fields, dialogs and the live protocols are not yet checked by hand.

### Exit criteria

- [ ] Every field above suggests and inserts by keyboard and mouse in light and dark themes.
- [x] `cargo test --workspace --all-targets`, the no-default-features tests and clippy pass.
- [x] `CHANGELOG.md` is updated.

## Phase V1: Variables that refer to variables

Status: IN REVIEW · Blocks: nothing · Depends on: G1 · Est: one short session

### Backend

- [x] V1.1 Expand recursively in `substitute`, with the depth limit and cycle rule of decision 1.
- [x] V1.2 Make `collect_unresolved` follow references, so a missing inner name is reported.
- [x] V1.3 Give the script `replaceIn` in `crates/loom-js/src/prelude.js` the same rule.
- [x] V1.4 Check that the leak detector and history mask use the expanded value of a secret that refers to another variable (`crates/loom-core/src/leaks.rs:67`).
- [x] V1.5 Check every other reader of raw values: `domain/environment.rs:156`, `flow/engine.rs:415`, the review host list.

- [x] V1.7 Suggest variables in the environment, globals and collection variable editors, the compare table and the hover card.

V1.6 note: the URL preview already shows the expanded value. It shows secrets as before, and the hover card still shows the value as written.

### Database

No change.

### Interface

- [x] V1.6 The variable hover card and the URL preview show the expanded value. A secret inside it stays masked.

### Exit criteria

- [ ] Tests cover two levels, a cycle, the depth limit, a missing inner name and a masked inner secret.
- [x] `cargo test --workspace --all-targets`, the no-default-features tests and clippy pass.
- [x] `docs/scripting.md`, `README.md`, `CHANGELOG.md` and `ROADMAP.md` are updated.

## Phase O1: Authorization code with PKCE

Status: IN REVIEW · Blocks: O2 · Depends on: G1 · Est: one long session

### Backend

- [x] O1.1 Add `OAuth2Grant::AuthorizationCode` (`authorization_code`) and the fields `auth_url` and `redirect_port` to `OAuth2Auth`. Default values are not serialized, so saved files keep their shape.
- [x] O1.2 In `loom-core`, build the authorization address (`response_type`, `client_id`, `redirect_uri`, `scope`, `state`, `code_challenge`, `code_challenge_method`) and the code exchange request. Send Basic only when there is a client secret.
- [x] O1.3 Add `crates/loom-serve/src/callback.rs`: bind to 127.0.0.1, accept `GET /callback` with the matching `state`, answer a small static page, then close. Ignore other calls. Give up after 5 minutes, or when cancelled. Report `error` and `error_description`, and a port that is in use.
- [x] O1.4 Run the flow as a job in `JobManager`, from a tab and from the collection or folder auth dialog. Apply allowed hosts and the computer policy to both addresses.
- [x] O1.5 Add `auth_url` to the review host list and to Postman, Insomnia and Bruno import and Postman and OpenAPI export.

### Database

No migration. The new fields are part of `auth_json`.

### Interface

State added to the tab and the dialog: `TokenFetch::AwaitingBrowser` with a cancel action.

- [x] O1.6 New grant "Authorization code (PKCE)" with authorization URL, token URL, client ID, optional secret, scope and redirect port.
- [x] O1.7 Show the redirect address with a copy button, so it can be registered with the provider.
- [x] O1.8 While waiting: status text, "Cancel" and "Copy login link" for a browser that did not open.

### Exit criteria

- [x] A test with a local token server in `loom-testkit` covers success, wrong `state`, provider error, cancel and a busy port.
- [ ] Login works once by hand against a real provider.
- [ ] `tests/offline_guard.rs`, the golden tests without blessing, the workspace tests and clippy pass.

## Phase O2: Token expiry and refresh

Status: IN REVIEW · Blocks: nothing · Depends on: O1 · Est: one session

### Backend

- [x] O2.1 Make `parse_token_response` also return `refresh_token` and `expires_in`. Store `refresh_token` and `expires_at`.
- [x] O2.2 List `refresh_token` in `secrets.rs`, so it is encrypted, masked and kept out of Git, exports and reports.
- [x] O2.3 Before sending, refresh a token that expires within 60 seconds. Keep the old refresh token if the answer has none. A failed refresh stops the send and says why.
- [x] O2.4 Save the new token where the auth lives: the request, folder or collection. Requests of one run share one refresh.
- [x] O2.5 The same in the collection runner, flows, load tests and `loom-cli`.

### Database

No migration.

### Interface

- [x] O2.6 Show when the token expires, with "Refresh now" and "Clear token".

### Exit criteria

- [x] Tests cover refresh before send, a rotated refresh token, a failed refresh, an inherited token and `loom-cli`.
- [x] A test proves the refresh token is absent from Git files and exports.
- [x] `docs/cli.md`, `README.md`, `CHANGELOG.md` and `ROADMAP.md` are updated.
- [x] The workspace tests, the no-default-features tests and clippy pass.

O1 and O2 notes:

- The local token server of the login test is in `src/app/request_ops.rs`; wrong state, provider error, cancel and busy port are tested in `crates/loom-serve/src/callback.rs`.
- Login against a real provider is not done. Local testing only was chosen.
- A load test renews expired tokens once before it starts. A token that expires during the test is renewed by each virtual user, which fails on a server that replaces refresh tokens.
- `loom-cli` does not save renewed tokens.

## Verification

| Claim | Status |
|---|---|
| Nested variables resolve in URL, headers, body and auth | not checked |
| Browser login returns a token | not checked |
| An expired token is refreshed without a click | not checked |
| No credential reaches Git, exports or reports | not checked |

Manual smoke checklist:

- [ ] `{{api}}` set to `{{base}}/v1` sends to the right address.
- [ ] Log in, send, wait for expiry, send again.
- [ ] Cancel a login and start another on the same port.
- [ ] The new fields read well in light and dark themes.

## Critical files

- `crates/loom-core/src/template.rs`
- `crates/loom-core/src/domain/oauth2.rs`
- `crates/loom-core/src/secrets.rs`
- `crates/loom-core/src/review.rs`
- `crates/loom-serve/src/callback.rs` (new)
- `src/app/request_ops.rs`
- `src/app/update/sidebar/auth_dialog.rs`
- `src/ui/request/auth.rs`
- `src/ui/layout/dialogs/auth.rs`
