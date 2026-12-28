#!/bin/sh
# Shows the chats of the real app in a real browser, through a real relay. First build the
# page with app/tool/build_page.sh, and make sure that node finds playwright-core.
set -eu
cd "$(dirname "$0")/.."

data=$(mktemp -d)
log=$data/log
cargo build --locked --package tacita-relay
"${CARGO_TARGET_DIR:-target}/debug/tacita-relay" --data "$data/relay" --listen 127.0.0.1:18201 \
  --web 127.0.0.1:18202 --web-files app/build/web >"$log" 2>&1 &
relay=$!
trap 'kill "$relay"; rm -r "$data"' EXIT

address=
for _ in 1 2 3 4 5 6 7 8 9 10; do
  address=$(grep -oE '[^ ]+@127\.0\.0\.1:18201' "$log" | head -n 1) && [ -n "$address" ] && break
  sleep 1
done
[ -n "$address" ] || { cat "$log"; exit 1; }

meeting=$data/meeting
mkdir "$meeting"
node app/integration_test/in_browser.js http://127.0.0.1:18202/ "$meeting" &
page=$!
result=0
(cd app && LIBGL_ALWAYS_SOFTWARE=1 dbus-run-session -- xvfb-run --auto-servernum \
  flutter test integration_test/in_browser_test.dart -d linux \
  --dart-define=RELAY="$address" --dart-define=MEETING="$meeting") || result=1
if [ $result = 1 ]; then kill "$page" 2>/dev/null || true; fi
wait "$page" || result=1
if [ -n "${PICTURES:-}" ]; then cp "$meeting"/*.png "$meeting"/*.html "$PICTURES" 2>/dev/null || true; fi
exit $result
