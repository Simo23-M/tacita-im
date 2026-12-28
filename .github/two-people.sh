#!/bin/sh
# Starts a relay, and two people who write to each other through the real app.
set -eu
cd "$(dirname "$0")/.."

data=$(mktemp -d)
log=$data/log
cargo build --locked --package tacita-relay
"${CARGO_TARGET_DIR:-target}/debug/tacita-relay" --data "$data/relay" --listen 127.0.0.1:18200 >"$log" 2>&1 &
relay=$!
trap 'kill "$relay"; rm -r "$data"' EXIT

address=
for _ in 1 2 3 4 5 6 7 8 9 10; do
  address=$(grep -oE '[^ ]+@127\.0\.0\.1:18200' "$log" | head -n 1) && [ -n "$address" ] && break
  sleep 1
done
[ -n "$address" ] || { cat "$log"; exit 1; }

cd app
LIBGL_ALWAYS_SOFTWARE=1 dbus-run-session -- xvfb-run --auto-servernum \
  flutter test integration_test/two_people_test.dart -d linux --dart-define=RELAY="$address"
