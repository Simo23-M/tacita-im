# The app

Flutter screens on top of the Rust core, for Android and Linux.

> Experimental: nothing has been audited.

| Path | What it does |
|---|---|
| `lib/src/screens` | The screens |
| `lib/src/model.dart` | What the screens show, read again at every change |
| `lib/src/media_image.dart` | Pictures, read by Rust ([ADR 0024](../docs/adr/0024-files.md)) |
| `lib/src/player.dart`, `recorder.dart` | Voices and videos ([ADR 0025](../docs/adr/0025-voices-and-videos.md)) |
| `linux/runner/converter.cc`, `Shrinker.kt` | Chosen videos, made right for everyone ([ADR 0030](../docs/adr/0030-formats.md)) |
| `lib/src/calls.dart`, `rust/src/sound.rs` | Calls, and the way of their sound ([ADR 0028](../docs/adr/0028-calls.md), [ADR 0031](../docs/adr/0031-group-calls.md)) |
| `lib/src/video.dart`, `rust/src/picture.rs` | The same for their pictures ([ADR 0029](../docs/adr/0029-video-calls.md)) |
| `lib/src/system.dart` | What Dart asks the system: notifications, running in the background |
| `android/app/src/main/kotlin` | Android's side of it, and the background service ([ADR 0015](../docs/adr/0015-notifications.md)) |
| `linux/runner` | The Linux side, with the window ([ADR 0019](../docs/adr/0019-linux-app.md)) |
| `linux/package` | The package for Debian and Ubuntu |
| `lib/src/layout.dart` | One column or two, depending on the window |
| `lib/src/open.dart` | The database key, kept by the system |
| `lib/l10n` | Texts in English and Italian |
| `rust/src/api.rs` | Everything Dart can call |
| `lib/src/rust` | Generated from `api.rs`. Do not edit |
| `rust_builder` | Compiles Rust during the Flutter build (Cargokit) |

## Try it on a phone

You need Flutter 3.50, the Android SDK with NDK, Rust, a C compiler, CMake, `make` and
Perl.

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

## Try it on Linux

You need Flutter 3.50, Rust, JDK 21 (one of Flutter's packages asks for a JDK) and:

```bash
sudo apt install clang cmake ninja-build pkg-config libgtk-3-dev libsecret-1-dev \
  libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev \
  gstreamer1.0-plugins-good gstreamer1.0-libav gstreamer1.0-plugins-bad \
  gstreamer1.0-plugins-ugly make perl
```

From this folder, to try it while developing. It keeps its messages apart from those of
the installed app:

```bash
flutter run -d linux
```

To build the package and an archive for other distributions:

```bash
linux/package/build.sh
```

```bash
sudo apt install ./build/linux/tacita_*.deb
```

It needs a keyring, such as GNOME Keyring or KWallet: most desktops have one. The
messages are in `~/.local/share/im.tacita.app`, and removing the package leaves them
there.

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
