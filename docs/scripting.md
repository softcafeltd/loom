# Pre-request and test scripts with the pm API

Pre-request and test scripts are JavaScript with the Postman `pm` API, so scripts from an imported Postman collection usually run as they are. An embedded interpreter runs them. They have no file access, and their only network access is `pm.sendRequest`.

## When scripts run

1. Pre-request scripts run.
2. `{{variables}}` in the request are filled in, so a value a script just set is the one that is sent.
3. The request is sent.
4. Test scripts run on the response. Results appear in **Tests**, and `console` output in **Console**.

Both kinds run in the same order: global script, collection script, each folder's script from the outermost in, then the request's own. Each script runs separately, so a `const` in one is not visible in the next. Share values with variables.

## Where scripts live

- **Request:** the Scripts tab.
- **Collection or folder:** its menu, **Scripts…**.
- **Global:** Settings, General, **Global scripts**.

## The `pm` API

| Object | What it has |
|---|---|
| `pm.environment` | `get`, `set`, `unset`, `has`, `replaceIn`, `toObject`, `clear`. Changes are saved to the active environment. |
| `pm.collectionVariables`, `pm.globals` | The same methods, on the collection's and the global variables. |
| `pm.variables` | The same methods. Reads look through local, data row, environment, collection, then global values. |
| `pm.iterationData` | The current data row in a collection run. |
| `pm.request` | `url`, `method`, `headers` (`add`, `upsert`, `remove`, `get`), `body.raw`. Writable in a pre-request script. |
| `pm.response` | Test scripts only: `json()`, `text()`, `code`, `status`, `headers`, `responseTime`, `to.have.status`, `to.have.header`, `to.have.body`, `to.have.jsonSchema`, `to.be.ok`. |
| `pm.test`, `pm.expect` | Named tests, with a chai-style subset of assertions. |
| `pm.info`, `pm.cookies` | Request and event details. Cookies are read-only. |
| `console` | `log`, `info`, `warn`, `error`, `debug`. |

The older `postman.*` functions, `tests["name"]`, `responseBody`, `responseCode`, `btoa` and `atob` also work.

`{{name}}` inside a script's strings is not expanded. Use `pm.variables.replaceIn("{{base_url}}/x")`.

A variable's value can refer to other variables, up to 10 levels. Requests and `replaceIn` follow the references, and leave one that refers back to itself as written.

## Sending a request from a script

`pm.sendRequest(request, callback)` takes a URL, or `{ url, method, header, body }` in Postman's shape. The callback receives `(error, response)`. It uses the same proxy, TLS settings and cookies as a normal send. A script can make 20 such calls. When the environment has allowed hosts, a call to any other host fails.

Scripts that an import or a repository brought in do not run until you agree: Loom asks before the first send, and again when they change.

```js
pm.sendRequest(pm.environment.get("base_url") + "/token", (error, response) => {
  if (error) throw error;
  pm.environment.set("access_token", response.json().token);
});
```

## Steering a collection run

- `pm.execution.setNextRequest("Name")` continues at that request; `null` ends the run.
- `pm.execution.skipRequest()` in a pre-request script sends nothing.

A run stops with an error after ten times its number of requests, so a script that jumps back to itself cannot run forever.

## `require()`

| Module | What works |
|---|---|
| `crypto-js` | MD5, SHA-1 and SHA-2 hashes, their HMACs, and the encoders. No ciphers, PBKDF2, SHA-3 or RIPEMD-160. |
| `uuid` | `v4`, `validate`, `NIL` |
| `tv4`, `ajv` | JSON Schema validation. References to outside URLs are refused. |

Not available: `pm.vault`, `pm.visualizer`, `setTimeout`, `URL`, `Buffer`, lodash, moment, cheerio and xml2js. Using one fails with an error that names it.

## Limits and errors

A script may run 5,000,000 loop iterations, 256 levels of recursion and 15 seconds, and may use 256 MB of memory. Scripts run in a separate process without access to your environment variables; one that takes too long or too much memory ends with that process, and Loom goes on.

An exception stops the script and shows which one failed. If a pre-request script fails, the request is not sent. A failed `pm.test` is shown as a failed test and does not stop anything.
