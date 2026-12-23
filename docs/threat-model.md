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

## Adversaries in scope

**The server operator, or whoever breaks into or seizes the server.** Assumed to
be malicious. They may read everything stored, log everything in transit, and
drop, delay, reorder or replay messages. They must not read contents, forge
messages, or silently add a device to a conversation.

**A network observer.** Sees that a device connects to Tacita, when, and how much
data it exchanges. Must not learn contents or queue addresses.

**A malicious contact or group member.** Can leak whatever they receive. Must not
impersonate others, crash the app with crafted input, or read messages sent
before they joined or after they were removed.

**A bulk scraper or spammer.** Must not enumerate phone numbers or usernames at
scale, or write to people who never agreed to be contacted.

**A thief with a locked device.** Must not read local history without unlocking it.

**A temporary compromise of device keys.** Past messages already deleted from the
device stay protected (forward secrecy). Security recovers once the device
updates its keys and the attacker is gone (post-compromise security).

## Out of scope

- **A global adversary** correlating traffic across the network. Tacita does not
  hide IP addresses; people who need that should use a VPN or Tor.
- **An unlocked or malware-infected device.**
- **Recipients** who screenshot, copy or forward.
- **Legal or physical coercion** to unlock a device.
- **Availability:** a hostile server can refuse to deliver. It cannot do so
  without the missing messages eventually being noticeable.

## What the server still learns

These limits must be stated plainly to users.

| Who | What they can observe |
|---|---|
| Delivery service | IP addresses, connection times, queue activity, padded message sizes |
| Delivery service, by correlation | Likely links between queues used by the same IP address or at the same times |
| Directory (opt-in) | Which phone numbers and usernames are registered |
| SMS provider (opt-in) | Phone numbers being verified |
| Apple and Google | Which devices receive Tacita pushes, and when |
| App stores | Who installed the app |

Queue addresses are random and not tied to an account. That removes the *record*
of who talks to whom; it does not make correlation impossible.

## Platform caveats

- **Web:** whoever serves the page can change the code on any visit, so the web
  client cannot fully protect against a malicious operator. It is offered as a
  linked device, with a visible warning.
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
4. Push notifications contain no content, sender or conversation identifier.
5. Servers keep no IP logs beyond what short-lived abuse protection needs.
6. All parsing of remote input happens in memory-safe code and is fuzzed.
7. No analytics or crash reporting without opt-in.

## Open questions

- How to admit senders to a queue without identifying them (anonymous tokens?).
- How long undelivered messages and attachments are kept.
- Whether to offer sealed backups on the server or only local ones.
