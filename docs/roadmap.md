# Roadmap

There are no dates. A phase ends when its exit criterion is met.

| Phase | Contents | Exit criterion |
|---|---|---|
| **0. Foundations** | Threat model, decisions, license, Flutter-Rust spike | OpenMLS runs behind Flutter on Android, iOS and web |
| **1. Does it stand up?** | Core, server, 1:1 chat by QR code: command line first, then Android | Two phones exchange messages after both have been offline |
| **2. Daily use** | iOS, desktop, notifications, multi-device, backup and recovery | Used daily by a few testers |
| **3. Core features** | Groups, photos, files, voice notes | Stable closed beta |
| **4. Finding people** | Usernames, optional phone number, anti-spam | Bulk lookups are blocked |
| **5. Launch** | Web, external audit, reproducible builds, GDPR work | Serious audit findings are fixed |
| **6. Later** | Bluetooth mesh, third-party relays, advertising section, calls | Each has its own design |

## Current status

- **Phase 0:** done except for the spike on iOS, which needs a Mac.
- **Phase 1:** started. The [core](../core/README.md), a development relay and a
  [command-line client](../cli/README.md) exchange messages over
  [TLS](adr/0011-relay-connections.md) and keep them in an
  [encrypted database](adr/0010-local-storage.md). Next: the same
  between two real computers, then the Android app.

Until the audit is complete, Tacita is experimental and must say so in the app.

## Later features: constraints agreed now

**Bluetooth mesh.** Android first. iOS restricts Bluetooth in the background, so
there it can only be relied on with the app open.

**Third-party relays.** Forwarding between relays must be mandatory first, so a
contact running a relay cannot learn anyone's IP address
([ADR 0007](adr/0007-ip-addresses.md)).

**Calls.** Always through a server, because direct calls reveal IP addresses.

**Advertising.** A separate section, off by default. People choose their own
categories, which stay on the device. The app downloads the whole catalogue and
filters it locally. No impression or click tracking; advertisers pay a flat fee
per period.
