# 0014: Invites as QR codes

Status: accepted for development

## Decision

**One form for both uses.** An invite is `TACITA:` followed by base32 of a version, the
destination, the identity and the key package. QR codes store uppercase letters and
digits in little space, so the same text is shown as a code and sent as a message. It
is about 700 characters instead of 860, and the code has 77 squares per side.

**Reading happens on the device, with open code.** The camera comes from the Flutter
team's plugin, the reading from `rxing`, compiled into our Rust code. Pictures are
neither saved nor sent. The app asks for the camera only when someone chooses to scan,
and pasting an invite always works.

**No microphone, no files.** The camera plugin brings permissions to record and play
videos: the app removes them.

**Scanning is not accepting.** The relay is still shown first
([ADR 0013](0013-mobile-app.md)).

## Alternatives

- **`mobile_scanner`:** the usual choice, but on Android it relies on Google's ML Kit,
  which is closed source.
- **`rqrr`:** a smaller reader. On 200 simulated pictures it read 74, `rxing` all 200.
- **A link that opens the app:** convenient, but any app may claim the same kind of
  link and receive the invite.
- **Leaving out what can be rebuilt,** such as the repeated identity: slightly smaller
  codes, but tied to how the MLS library arranges its data.

## Consequences

- Invites in the previous form are refused. Both sides must update.
- Whoever sees the code can use it first. Comparing codes is still needed, because the
  person who shows an invite does not know who used it.
- The reader handles untrusted pictures. It is safe Rust, and tests feed it noise and
  damaged codes.
