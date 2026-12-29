# 0041: Users and the global relay

Status: accepted for development

## Context

Nobody knew that a person used Tacita, unless they took a [nickname](0040-nicknames.md), which
was optional and different on each relay. It is the least that can be known. It also meant that
one could not count on finding anybody, that the same nickname could belong to several people,
and that the first thing to do in the app was to paste the address of a relay.

## Decision

**One relay is the global one.** Its address is in the app, and it is started with `--global`.
There people exist: the others carry chats as before.

**Whoever opens the app for the first time creates a user:** a name, a nickname that nobody
else has, and a picture if they like. Before that there is nothing else to do, except entering
the account of [another device](0039-devices.md). The user exists when the global relay says
that the nickname was free.

**A user is a nickname on the global relay,** and nothing more. The rules of ADR 0040 hold: the
relay receives a number derived from the nickname and a record that it cannot read. It gets
neither the name nor the picture, which only the contacts receive.

**Nicknames are only there.** In an app with a global relay nobody can take one elsewhere, and
nobody is looked for elsewhere, so the other relays no longer hear who looks for whom.

**A user does not expire.** They remain until they are deleted from the app. The public id, which
the nickname needs, can be changed but not removed.

**All the devices of a person are one user.** Only the first can register.

**Whoever comes from before must register too,** and keeps the chats. If the global relay does
not answer they can see them and register later: a relay that is off must not hide them. A public
id on another relay stops working when they register.

**Without an address there are no users.** The constant in the core is empty until the relay
exists, and `--dart-define=GLOBAL=<address>` gives an app another.

**Until then the address can be chosen in the app,** at the start or among the relays. Without one
the app works as before. With one it asks for a user, and only then: a wrong address can always be
changed. Each device of a person must be told. An app that has an address of its own does not
offer this, because people who choose differently do not find each other.

## Alternatives

- **Optional, as before:** whoever wants to be invisible could be. But nobody could say whether
  someone is not on Tacita or only has no nickname.
- **An account with an email address or a phone number:** it could be recovered, and it says who
  the person is to whoever runs the relay.
- **A number without a nickname:** less to guess, and useless for finding anyone.
- **Asking for proof of work, or for an invite, to register:** harder to take many nicknames.
  To be considered if someone does.

## Consequences

- **The global relay knows how many users there are,** and can connect each to the IP addresses
  they come from. It can find out whether a likely nickname exists. Before, whoever only used
  invites left no lasting trace.
- **It is needed to begin.** If it is off or blocked nobody can start, and it can refuse whom it
  wants. Chats on other relays do not depend on it.
- **Its address cannot change.** Nicknames depend on it, so it must be a domain and not an IP
  address, and losing `relay.key` or the database loses all the users.
- **Whoever loses every device loses the nickname for good,** and so does whoever deletes the app
  without deleting the user first, unless they have a [recovery key](0042-recovery-keys.md).
- The public id is a queue, and those still expire after 90 days without the app. Then the user
  exists and is found, but requests fail until they come back.
- Mobile networks put many people behind one address, so there 500 can register in a day and not
  10. It is also easier to take many nicknames and keep them.
