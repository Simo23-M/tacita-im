# Roadmap

There are no dates. A phase ends when its exit criterion is met.

| Phase | Contents | Exit criterion |
|---|---|---|
| **0. Foundations** | Threat model, decisions, license, Flutter-Rust spike | OpenMLS runs behind Flutter on Android, iOS and web |
| **1. Does it stand up?** | Core, server, 1:1 chat by QR code: command line first, then Android with notifications | Two phones exchange messages after both have been offline |
| **2. Daily use** | iOS with notifications, desktop, multi-device, backup and recovery | Used daily by a few testers |
| **3. Core features** | Groups, photos, files, voice notes | Stable closed beta |
| **4. Finding people** | Usernames, optional phone number, anti-spam | Bulk lookups are blocked |
| **5. Launch** | Web, external audit, reproducible builds, GDPR work | Serious audit findings are fixed |
| **6. Later** | Bluetooth mesh, third-party relays, advertising section | Each has its own design |

## Current status

- **Phase 0:** done except for the spike on iOS, which needs a Mac.
- **Phase 1:** the [core](../core/README.md), a relay that
  [saves what it receives](adr/0012-relay-storage.md), a
  [command-line client](../cli/README.md) and an [app](../app/README.md) for
  Android and [Linux](adr/0019-linux-app.md) work together in tests. Missing: trying them
  on two real devices.
- **Phase 3, in advance:** [groups](adr/0022-groups.md) and [photos](adr/0024-files.md),
  [voices and videos](adr/0025-voices-and-videos.md), in
  [almost any format](adr/0030-formats.md).
- **Phase 4, in advance:** [writing before the other person joins](adr/0026-first-messages.md)
  and [public ids](adr/0027-public-ids.md), and finding people by a
  [nickname](adr/0040-nicknames.md). Everyone [registers](adr/0041-users.md) on the global
  relay, once it has an address, and can keep a [recovery key](adr/0042-recovery-keys.md).
- **Phase 6, in advance:** [voice](adr/0028-calls.md) and [video calls](adr/0029-video-calls.md)
  between two people, and [calls in groups](adr/0031-group-calls.md), with
  [cameras](adr/0034-group-video.md) too.
- **Phase 2, in part:** [several devices](adr/0039-devices.md) for one person, a [profile](adr/0036-profile.md), a [list of
  relays](adr/0037-known-relays.md), [answers and receipts](adr/0035-answers-and-receipts.md)
  and [photos to open once](adr/0038-photos-to-open-once.md). Messages can be
  [deleted and reacted to](adr/0043-acts.md), or [disappear](adr/0044-disappearing-and-locking.md)
  by themselves, and a code can close the app. They can be
  [edited, forwarded, searched and copied to a file](adr/0045-finding-and-keeping.md),
  and whoever had read an edited one [is told](adr/0047-telling-of-edits.md).
  A chat can also [vote](adr/0046-polls.md), and have its own
  [wallpaper](adr/0048-wallpapers.md).
- **Phase 5, in advance:** the chats of a phone in a [browser](adr/0033-browser.md).

Until the audit is complete, Tacita is experimental and must say so in the app.

## Later features: constraints agreed now

**Bluetooth mesh.** Android first. iOS restricts Bluetooth in the background, so
there it can only be relied on with the app open.

**Third-party relays.** Forwarding between relays must be mandatory first, so a
contact running a relay cannot learn anyone's IP address
([ADR 0007](adr/0007-ip-addresses.md)).

**Advertising.** A separate section, off by default. People choose their own
categories, which stay on the device. The app downloads the whole catalogue and
filters it locally. No impression or click tracking; advertisers pay a flat fee
per period.
