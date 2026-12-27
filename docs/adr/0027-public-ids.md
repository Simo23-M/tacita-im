# 0027: Public ids and requests

Status: accepted for development

## Context

An invite works once and must be passed privately. Some people want to be found by anyone:
a shop, an association, whoever prints a business card. And whoever writes to them should
not have to wait to be accepted before saying what they want.

## Decision

**A device can have one public id.** It is off until its owner creates it. It holds the
address of a queue, its key and the identity, in the same form as an invite
([ADR 0014](0014-qr-codes.md)). It does not expire, and works for everyone who has it.

**Whoever has it sends one request:** a text, a name, and an invite made for this answer.
The recipient reads it at once, and can:

| Choice | What happens | What the sender learns |
|---|---|---|
| Accept | A chat starts, with that text as its first message | That it was accepted |
| Delete | The request disappears | Nothing |
| Block | The same, and no other arrives from that device | Nothing |

What the sender writes after it waits on their device, as before any chat
([ADR 0026](0026-first-messages.md)).

**The relay does not change.** To it a request is one more envelope, sealed for the queue
([ADR 0009](0009-sealed-envelopes.md)).

**Each request is signed** with the identity in its invite, together with the queue it is
for. So nobody can write as someone else, or pass on a request that they received. The
relay cannot repeat one that has been answered. And only the identity that was asked can
start the chat: an invite that leaks from a request is useless.

**Strangers have little room:**

- One request waits for each identity. Another takes its place, without a new alert.
- At most 100 wait. The others are lost.
- The text is at most 4 KiB, and files cannot be sent.
- A request is refused if its invite leads to another relay, which would learn the IP
  address of whoever accepts ([ADR 0007](0007-ip-addresses.md)).
- All of them share one notification, which does not say what they contain.

**A company can publish an id, but not send requests.** Customers write first, and the
limits on answers stay the same ([ADR 0023](0023-badges.md)).

**The id can be replaced or removed.** The relay then deletes its queue. Chats, and
requests that have already arrived, remain.

## Alternatives

- **Invites that work many times:** all who use one would share its key package, and MLS
  wants each used once.
- **Key packages stored on the relay:** the first text would have forward secrecy. The
  relay would have to know which device they belong to, and anyone could use them all up.
- **A short name instead of a code:** easier to remember, but someone must keep the list
  and could lie about it. It is the next step of phase 4, on top of this one.
- **Proof of work for each request:** it costs little to a spammer with a server, and much
  to an old phone.

## Consequences

- **The first text has no forward secrecy.** Whoever obtains the keys of the queue, and
  had copied the envelope, can read it. Everything after it is protected as usual.
- **The relay can connect a published id to its owner's IP address,** and count the
  requests that arrive. It cannot read them or see who sent them, except by their IP
  address. The app says so before creating the id.
- **Blocking stops a device, not a person.** A new identity costs nothing. Someone
  determined can also fill the 100 places. The remedy is to change the id.
- A block made on a request cannot be undone in the app.
- A request can be accepted for about 12 weeks. After that its key package has expired.
- If two people write to each other's id at the same moment, they can end up with two
  chats.
- Names in requests are not checked. The app says so.
- Older apps answer that a public id is not valid, and ask to be updated.
