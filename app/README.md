# The app

Flutter screens on top of the Rust core. Android is the first target; it also runs on
Linux, which is handy while developing.

> Experimental: nothing has been audited.

| Path | What it does |
|---|---|
| `lib/src/screens` | The screens |
| `lib/src/model.dart` | What the screens show, read again at every change |
| `lib/src/system.dart` | What Dart asks Android: notifications, sharing |
| `android/app/src/main/kotlin` | Android's side of it, and the background service ([ADR 0015](../docs/adr/0015-notifications.md)) |
| `lib/src/open.dart` | The database key, kept by the system |
| `lib/l10n` | Texts in English and Italian |
| `rust/src/api.rs` | Everything Dart can call |
| `lib/src/rust` | Generated from `api.rs`. Do not edit |
| `rust_builder` | Compiles Rust during the Flutter build (Cargokit) |

## Try it on a phone

You need Flutter 3.50, the Android SDK with NDK, Rust, a C compiler, `make` and Perl.

```bash
rustup target add aarch64-linux-android
```

Connect a phone with USB debugging on, then from this folder:

```bash
flutter run --release
```

To get a file to install by hand:

```bash
flutter build apk --release --target-platform android-arm64
```

The phone needs a relay it can reach: start one as explained in the
[command-line guide](../cli/README.md), on the same network. The app and the
command-line client can talk to each other, and the app can scan the code that the
other prints.

## Tests

Once after cloning, to fetch the packages and generate the texts:

```bash
flutter pub get
```

The screens, with a stand-in for the core:

```bash
flutter test
```

The whole app with the real core. Start a relay and use the address it prints:

```bash
flutter test integration_test -d linux --dart-define=RELAY=ADDRESS
```

## Changing what Dart can call

Edit `rust/src/api.rs`, then:

```bash
cargo install flutter_rust_bridge_codegen --version 2.13.0
```

```bash
flutter_rust_bridge_codegen generate
```
