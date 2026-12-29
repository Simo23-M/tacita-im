#!/bin/sh
# Starts a relay, and people who write to each other through the real app.
set -eu
cd "$(dirname "$0")/.."

data=$(mktemp -d)
log=$data/log
cargo build --locked --package tacita-relay
"${CARGO_TARGET_DIR:-target}/debug/tacita-relay" --data "$data/relay" --listen 127.0.0.1:18200 --global >"$log" 2>&1 &
relay=$!
trap 'kill "$relay"; rm -r "$data"' EXIT

address=
for _ in 1 2 3 4 5 6 7 8 9 10; do
  address=$(grep -oE '[^ ]+@127\.0\.0\.1:18200' "$log" | head -n 1) && [ -n "$address" ] && break
  sleep 1
done
[ -n "$address" ] || { cat "$log"; exit 1; }

cd app
for test in two_people two_devices first_start recovery; do
  LIBGL_ALWAYS_SOFTWARE=1 dbus-run-session -- xvfb-run --auto-servernum \
    flutter test "integration_test/${test}_test.dart" -d linux --dart-define=RELAY="$address"
done
