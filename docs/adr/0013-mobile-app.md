# 0013: The mobile app

Status: accepted for development

## Decision

**Layers.** `core` holds the rules and the database, `net` sends and receives in the
background, `app/rust` translates for Dart, Flutter draws. The command-line client uses
the same `core` and `net`. Dart never sees keys, except the one below.

**The database key** is 32 random bytes, encrypted with a key in the Android Keystore
through `flutter_secure_storage`. The app never replaces a missing key and never
deletes data by itself: the plugin does so by default when an error occurs, and that
is switched off.

**No backups.** Android's cloud backup and phone-to-phone transfer are off. An old
database would bring back used keys ([ADR 0010](0010-local-storage.md)).

**Leaving few traces.** Messages do not appear in the list of recent apps (Android 13
and later), and the keyboard is asked not to learn from what is typed.

**The relay is shown before accepting an invite,** because it will see the device's IP
address ([ADR 0007](0007-ip-addresses.md)).

## Alternatives

- **Our own Keystore code:** fewer dependencies, but easy to get wrong across the many
  Android versions.
- **A passphrase at every start:** stronger if the phone is taken while unlocked, but
  tiring. Could be offered as an option.

## Consequences

- **There are no notifications.** Messages arrive while the app is open, or as soon as
  it is opened again. Notifications without revealing activity need their own decision.
- Invites travel as text through another app, which can read them. That is why people
  compare codes. Scanning a QR code in person would avoid it, but needs a shorter invite.
- Losing or resetting the phone loses all chats.
- Chats and unused invites cannot be deleted yet.
