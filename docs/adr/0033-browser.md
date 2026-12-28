# 0033: The chats of a phone in a browser

Status: accepted for development

## Context

Writing at a computer without installing anything. The threat model already says what is
wrong with it: whoever serves a page can change its code at any visit.

## Decision

**The page is a window on the phone.** The phone, or the Linux app, keeps the keys and the
only copy of the chats. The page asks it for what it shows, and tells it what to do. There is
nothing to synchronize: what is read, written or deleted on one side is so on the other. Contacts
see no new device, and need no new version.

**A QR code links them.** The page shows it and the phone reads it. It has the key of the relay
that served the page, a public key made on the spot and a secret of 16 bytes. The phone refuses
the code of a relay that it does not use, and asks before going on, since a stranger could
send a code of their own.

**They meet in a room of the relay,** with two seats. Its number is a hash of the code. The page
arrives with a WebSocket, the phone as in a call ([ADR 0028](0028-calls.md)).

**What passes is encrypted from one to the other.** X25519 between the key in the code and one
of the phone, with the secret mixed in, HKDF, then ChaCha20-Poly1305. Each time they meet again
the keys are new and count from zero. The first phone that proves to know the code is the only
one for that page. Messages are filled up to multiples of 512 bytes. All of this is in the
crate `browser/`, the same code on both sides.

**The page can do only what is on a list.** Reading and writing chats, contacts and groups. It
cannot call, record, send videos, take the database key, or link another browser.

**The page keeps nothing.** If it is closed or loaded again, it needs a new code. The phone shows
that it is linked and can end it.

| Moment | How long |
|---|---|
| The phone looks for the page | 30 s |
| Without the page before the phone says that it is away | 150 s |
| Without the page before it is over | 1 hour |
| In any case | 12 hours |

**The relay serves the page too,** at another address given with `--web`. The page asks nobody
else for anything, not even for letters: a Content-Security-Policy makes browsers enforce it.
HTTPS is up to a web server in front of the relay.

## Alternatives

- **The browser as a device of its own,** with its keys in the page's storage: it would work with
  the phone off. But the page's owner could take keys that last, instead of seeing what is on
  screen. A browser cannot check the relay's key either, and accounts with more devices do not
  exist yet ([roadmap](../roadmap.md)). It remains possible later.
- **A direct connection with WebRTC:** faster, but it reveals each side's address to servers
  that help them find each other, and often needs a relay anyway.
- **A browser extension,** whose code does not change at each visit: safer, and to be installed. The
  same code could become one.

## Consequences

- **The phone must be on and connected.** On Android it already stays so for notifications. If
  they are off, the page stops when the system stops the app.
- **Whoever serves the page can betray it.** A page that has been changed could read what is on
  the screen, ask for the rest of the chats while it is linked, and write in their owner's name. It
  could not take the keys, or go on after the link ends.
- The relay learns that two IP addresses are of the same person, when, and how much passes.
- Photos are made smaller by the browser, which reads fewer formats than the app.
- Voices and videos play if the browser knows their format.
- The page is about 50 MB on the relay, mostly letters of all the languages. A browser takes
  only those it needs.
- Relays must be updated.
