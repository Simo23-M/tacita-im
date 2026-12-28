#!/bin/sh
# Builds the page that shows the chats of a phone in a browser, into build/web/. A relay
# serves it: see server/README.md.
#
# It needs the wasm32-unknown-unknown target of Rust, and wasm-bindgen of the same version
# as in Cargo.lock.
set -eu
cd "$(dirname "$0")/.."

wanted=$(sed -n '/^name = "wasm-bindgen"$/{n;s/version = "\(.*\)"/\1/p}' ../Cargo.lock)
if [ "$(wasm-bindgen --version)" != "wasm-bindgen $wanted" ]; then
  echo "This needs: cargo install wasm-bindgen-cli --locked --version $wanted" >&2
  exit 1
fi

target=$(cargo metadata --format-version 1 --no-deps |
  sed 's/.*"target_directory":"\([^"]*\)".*/\1/')
RUSTFLAGS='--cfg getrandom_backend="wasm_js"' cargo build --release --locked \
  -p tacita-browser --target wasm32-unknown-unknown

flutter build web --release --target lib/main_web.dart --csp \
  --no-web-resources-cdn --no-wasm-dry-run
wasm-bindgen --target web --no-typescript --out-dir build/web/channel \
  "$target/wasm32-unknown-unknown/release/tacita_browser.wasm"

# The page asks nobody else for anything. Flutter would take from Google the letters that
# the system has not, so they stay beside it: the list is that of this version of Flutter.
fonts=${TACITA_FONTS:-build/web-fonts}
engine=$(dirname "$(readlink -f "$(command -v flutter)")")/../engine/src/flutter
engine=$engine/lib/web_ui/lib/src/engine
{
  grep -ohE "'[a-z0-9]+/v[0-9]+/[^']+'" "$engine/font_fallback_data.dart" | tr -d "'"
  grep -ohE 'roboto/v[0-9]+/[^'"'"']+' "$engine/canvaskit/fonts.dart"
} | sort -u > build/web-fonts.txt
[ -s build/web-fonts.txt ]
while read -r font; do
  [ -s "$fonts/$font" ] ||
    printf 'url = "https://fonts.gstatic.com/s/%s"\noutput = "%s"\n' "$font" "$fonts/$font"
done < build/web-fonts.txt > build/web-fonts.curl
if [ -s build/web-fonts.curl ]; then
  curl --fail --silent --show-error --create-dirs --parallel --retry 3 \
    --config build/web-fonts.curl
fi
rm -rf build/web/fonts
cp -r "$fonts" build/web/fonts

# Other ways of drawing, which this page does not use, and help for debuggers.
find build/web \( -name '*.symbols' -o -name '*.map' -o -name 'wimp.*' -o -name 'skwasm*' \) \
  -delete
rm -rf build/web/canvaskit/webparagraph build/web/flutter_service_worker.js
echo "The page is in app/build/web"
