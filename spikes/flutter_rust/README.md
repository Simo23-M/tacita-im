# Spike: OpenMLS behind Flutter

**Throwaway code.** It answers one question for
[ADR 0003](../../docs/adr/0003-flutter-ui.md): can Flutter drive OpenMLS on every
target platform? Do not build the app on top of it.

Two in-memory clients form an MLS group. One encrypts a message, the other
decrypts it, and Flutter shows the result.

## Results

Flutter 3.50.4, flutter_rust_bridge 2.13.0, OpenMLS 0.10.0.

| Target | Result |
|---|---|
| Rust unit tests | Pass (round trip, tampering, replay, no plaintext on the wire) |
| Linux desktop | Integration tests pass |
| Web (Chromium) | Works, only with cross-origin isolation headers |
| Android (arm64) | Release APK builds with the Rust core included; not yet run on a device |
| iOS, macOS | Not tested: needs a Mac |
| Windows | Not tested |

## Findings to carry into the real app

1. **The bridge's default setup leaks internals.** `setup_default_user_utils()`
   prints OpenMLS trace logs to the console, also in release builds. The real
   core needs explicit logging that is off in release.
2. **Flutter web contacts Google by default** to download its rendering engine.
   Always build with `--no-web-resources-cdn`. A test should fail on any request
   to a third-party host.
3. **Web hosting must send** `Cross-Origin-Opener-Policy: same-origin` and
   `Cross-Origin-Embedder-Policy: credentialless` (or `require-corp`). Without
   them the page stays blank. Browsers other than Chromium are untested.
4. **The web build needs nightly Rust**, because threads require rebuilding the
   standard library. The version must be pinned for reproducible builds.
5. The WebAssembly core is about 3 MB before compression, without `wasm-opt`.

## Run it

```bash
cargo test --manifest-path rust/Cargo.toml
```

```bash
flutter test integration_test/simple_test.dart -d linux
```

For the web, install `wasm-pack`, `wasm-bindgen-cli` 0.2.118 and nightly Rust with
`rust-src`, then:

```bash
flutter_rust_bridge_codegen build-web --release
```

```bash
flutter build web --release --no-web-resources-cdn
```

Serve `build/web` with the two headers above.

For Android, with the SDK and NDK installed:

```bash
flutter build apk --release --target-platform android-arm64
```

The APK must show `OK: ciao da Tacita` on a phone. It is signed with a debug key.
