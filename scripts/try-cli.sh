#!/usr/bin/env bash
set -euo pipefail

folder="$1"
version="$2"
program="$(find "$folder" -type f \( -name loom-cli -o -name loom-cli.exe \) | head -1)"
[[ -n "$program" ]] || { echo "loom-cli is not in the package" >&2; exit 1; }
for notice in LICENSE THIRD_PARTY_NOTICES.md RUST_LICENCES.md; do
  [[ -s "$(dirname "$program")/$notice" ]] || { echo "$notice is missing" >&2; exit 1; }
done

shown="$("$program" --version)"
[[ "$shown" == *"$version"* ]] || { echo "expected version $version, got: $shown" >&2; exit 1; }

work="$(mktemp -d)"
port=18473
server=""
trap '[[ -z "$server" ]] || kill "$server" 2> /dev/null || true; rm -rf "$work"' EXIT
cat > "$work/shop.json" <<EOF
{
  "info": {
    "name": "Shop",
    "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"
  },
  "item": [
    {
      "name": "List yarns",
      "request": { "method": "GET", "url": "{{base}}/yarns" },
      "response": [
        {
          "name": "Two yarns",
          "originalRequest": { "method": "GET", "url": "{{base}}/yarns" },
          "code": 200,
          "status": "OK",
          "header": [{ "key": "Content-Type", "value": "application/json" }],
          "body": "[{\"id\":1},{\"id\":2}]"
        }
      ]
    }
  ]
}
EOF

"$program" mock "$work/shop.json" --port "$port" > "$work/mock.log" 2>&1 &
server=$!
for _ in $(seq 50); do
  if "$program" run "$work/shop.json" --var "base=http://127.0.0.1:$port" > "$work/run.log" 2>&1; then
    cat "$work/run.log"
    status=0
    "$program" run "$work/shop.json" --request Nothing > /dev/null 2>&1 || status=$?
    [[ "$status" == 2 ]] || { echo "a missing request gave status $status, not 2" >&2; exit 1; }
    echo "loom-cli $version works"
    exit 0
  fi
  sleep 0.2
done
cat "$work/mock.log" "$work/run.log" >&2
exit 1
