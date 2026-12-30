# Threat model

Status: draft. This describes the intended design, not something already built.

## What we protect

| Asset | Goal |
|---|---|
| Message and attachment contents | Readable only on the devices of the participants |
| Who talks to whom | The delivery service is never told; see the limits below |
| Group names and member lists | Not stored in readable form by the server |
| Contacts and address book | Never uploaded without an explicit choice |
| Advertising interests | Never leave the device |
| Keys and local history | Encrypted at rest on the device |

## IP address commitment

**Tacita never shares a device's IP address with contacts, group members, the
directory or other relays.** Only the relay a device connects to sees it, because
no direct connection can work otherwise. That relay uses it to carry the
connection and limit abuse, and does not record it beyond what requirement 5
allows. See [ADR 0007](adr/0007-ip-addresses.md).

This covers what Tacita's software and service do. It cannot bind a relay run by
someone else, or the networks a connection crosses.

## Adversaries in scope

**The server operator, or whoever breaks into or seizes the server.** Assumed to
be malicious. They may read everything stored, log everything in transit, and
drop, delay, reorder or replay messages. They must not read contents, forge
messages, or silently add a device to a conversation.

**A network observer.** Sees that a device connects to Tacita, when, and how much
data it exchanges. Can recognise a call by its steady traffic, and one with
pictures. Must not learn contents or queue addresses.

**A malicious contact or group member.** Can leak whatever they receive. Must not
impersonate others, crash the app with crafted input, read messages sent before
they joined or after they were removed, or learn another person's IP address,
even by running their own relay. In a group, must not change the members or the rules
beyond what the administrators allow ([ADR 0022](adr/0022-groups.md)).

**An impostor.** Can take any name. Must not obtain the badge of a web domain
that they do not control, nor write more than a company may after showing one
([ADR 0023](adr/0023-badges.md)). A domain that only resembles another is not stopped:
the app shows it in full.

**A bulk scraper or spammer.** Must not enumerate phone numbers or usernames at
scale, or write to people who never agreed to be contacted. Whoever creates a
[public id](adr/0027-public-ids.md) agrees, until they remove it: strangers can then send
one short request each, and at most 100 wait. The same goes for whoever has a
[nickname](adr/0040-nicknames.md), which is every [user](adr/0041-users.md). Only a whole one
can be looked for, and each address can do it 100 times an hour.

**A thief with a locked device.** Must not read local history without unlocking it.
Where a passphrase protects it, a weak one can be guessed offline.

**Someone who picks up an unlocked device.** Must not see the chats if its owner has chosen a
[code for the app](adr/0044-disappearing-and-locking.md), nor find it by trying. This does not stop
whoever can read the app's memory or files.

Whoever keeps a stolen device offline keeps what is on it, also after its owner has removed
it from their devices ([ADR 0039](adr/0039-devices.md)). It receives nothing more.

**Someone who finds a [copy of the chats](adr/0045-finding-and-keeping.md).** Must not read it without
its key, nor change it without being noticed. With the key they read everything in it, but cannot
write in anyone's name.

**A temporary compromise of device keys.** Past messages already deleted from the
device stay protected (forward secrecy), except for the first text sent to a public id
([ADR 0027](adr/0027-public-ids.md)). Security recovers once the device
renews its keys, which happens as people write, if the attacker only listened
(post-compromise security, [ADR 0018](adr/0018-renewing-keys.md)).

## Out of scope

- **A global adversary** correlating traffic across the network.
- **Hiding a device's IP address from its own relay.** People who need that can
  use a VPN, or Tor through the app's SOCKS5 proxy setting.
- **An unlocked device without a code for the app, or an infected one.**
- **Recipients** who screenshot, copy or forward, or whose app has been modified to ignore
  that a message was [deleted](adr/0043-acts.md), [edited](adr/0045-finding-and-keeping.md) or [should disappear](adr/0044-disappearing-and-locking.md).
- **Legal or physical coercion** to unlock a device.
- **Availability:** a hostile server can refuse to deliver. It cannot do so
  without the missing messages eventually being noticeable.

## What the server still learns

These limits must be stated plainly to users.

| Who | What they can observe |
|---|---|
| Your relay | Your IP address, connection times (all day, if background messages are on), activity of the queues you read, padded message sizes, that something leaves shortly after something arrives, such as a [receipt](adr/0035-answers-and-receipts.md), how many parts of files you store and read |
| A recipient's relay, once third-party relays exist | Activity of the recipient's queue and which relay forwarded a message, but not the sender's IP address |
| Your relay, by correlation | Likely links between queues used by the same IP address or at the same times |
| Your relay, during a call | Which IP addresses are in the same room, two or those of a group, when, for how long, and how much their pictures move. In a group, also which address watches which camera. Not what they say or show, or who is speaking ([ADR 0028](adr/0028-calls.md), [ADR 0029](adr/0029-video-calls.md), [ADR 0031](adr/0031-group-calls.md), [ADR 0034](adr/0034-group-video.md)) |
| Your relay, if it finds your public id | That the id belongs to your IP address, and how many requests arrive. Not what they say |
| The global relay | That a user exists, from the day they register until they delete themselves, how many there are, and the IP addresses each comes from. Not their name or picture ([ADR 0041](adr/0041-users.md)) |
| Whoever has your recovery key | Everything needed to be you from then on, for the relay and for your contacts. Not your chats of before ([ADR 0042](adr/0042-recovery-keys.md)) |
| The relay where you have a nickname, which is the global one if there is one | That someone at your IP address holds it. It is not told the nickname, but can guess it by trying ([ADR 0040](adr/0040-nicknames.md)) |
| The global relay or, without one, every relay you know, when you search | That your IP address is looking for a nickname, and which one if it can guess it |
| Your relay, if you have several devices | Their IP addresses, and likely that they are of one person: the same messages go to all. In a call, how many devices ring ([ADR 0039](adr/0039-devices.md)) |
| The relay, when a browser is linked | That two IP addresses are the phone and the browser of one person, when, and how much passes between them |
| Phone directory (opt-in, not built) | Which phone numbers are registered |
| A public DNS server, for companies only | The IP address of the company's device and its domain, once a week. Never its customers |
| SMS provider (opt-in) | Phone numbers being verified |
| Apple, once there is an iOS app | Which devices receive Tacita pushes, and when |
| Google | Nothing about messages: Android uses no push service ([ADR 0015](adr/0015-notifications.md)) |
| App stores | Who installed the app |

Queue addresses are random and not tied to an account. That removes the *record*
of who talks to whom; it does not make correlation impossible.

Envelopes are sealed for their queue, so nothing in them links the two directions of
a conversation ([ADR 0009](adr/0009-sealed-envelopes.md)). While there is only one
relay, IP addresses and timing still can.

## Platform caveats

- **Web:** whoever serves the page can change the code on any visit, so the web
  client cannot fully protect against a malicious operator. The page is a window on a
  phone: it has none of its keys, keeps nothing, and the phone can close it at any time
  ([ADR 0033](adr/0033-browser.md)). While it is open, a page that has been changed could
  read what it shows and write in the owner's name.
- **Bluetooth mesh:** nearby observers can detect that a device runs Tacita and
  may track it. Needs its own threat model before implementation.

## Deniability

MLS messages are signed, so a participant could show others cryptographic
evidence of what a key wrote. This is weaker deniability than Signal's 1:1
protocol. We accept it and will not claim otherwise.

## Requirements that follow

1. Contacts can compare a safety code, and see a notice when a contact's devices change.
2. Every device added to an account is visible to its owner and contacts.
3. Message sizes are padded to fixed buckets.
4. Push messages contain no content, sender or conversation identifier. What the
   device shows by itself may name the sender, never the content.
5. Servers write no IP addresses to disk. Abuse protection keeps them in memory
   only, for at most a day ([ADR 0017](adr/0017-relay-limits.md)).
6. All parsing of remote input, pictures included, happens in memory-safe code and is
   fuzzed. Voices and videos are the exception: the system's decoders read them, and only
   after the person asks ([ADR 0025](adr/0025-voices-and-videos.md)). So are the voice and
   the pictures of a call, once it is answered ([ADR 0028](adr/0028-calls.md),
   [ADR 0029](adr/0029-video-calls.md), [ADR 0034](adr/0034-group-video.md)). What a person chooses to send can be
   in many more formats, and becomes one of these few ([ADR 0030](adr/0030-formats.md)).
7. Files leave without what the phone hides in them: place, date, device
   ([ADR 0024](adr/0024-files.md)).
8. No analytics or crash reporting without opt-in. A person can write a report, reads all of
   it, and publishes it by themselves ([ADR 0032](adr/0032-problem-reports.md)).
9. No feature may expose a device's IP address to a contact. Calls go through a
   server, and link previews are never fetched automatically by the recipient.

## Open questions

- How to admit senders to a queue without identifying them (anonymous tokens?).
- Whether to offer sealed backups on the server or only local ones.
