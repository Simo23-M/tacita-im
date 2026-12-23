# 0003: Flutter for the UI

Status: accepted, pending the [spike](../../spikes/flutter_rust/README.md)

## Context

One developer, a minimal visual style, and four targets: Android, iOS, desktop and web.

## Decision

Build one Flutter UI and connect it to the Rust core with `flutter_rust_bridge`.

## Alternatives

- **Native UIs:** the best platform integration, but several codebases for one person.
- **Tauri:** a web UI everywhere; mobile background work and Bluetooth look riskier.
- **React Native:** desktop and web need additional projects, and its Rust bridge
  has been described by its own documentation as early-stage.

## Consequences

- Some native code is still needed: notifications, key storage, Bluetooth, and
  the iOS extension that decrypts notifications.
- The bridge is a dependency on the critical path, so its API is kept small:
  commands in, state out.

## Revisit if

The bridge cannot run OpenMLS reliably on the web or on iOS.
