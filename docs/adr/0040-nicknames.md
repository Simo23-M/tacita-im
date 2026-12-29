# 0040: Nicknames

Status: accepted for development. Changed by [0041](0041-users.md) for apps with a global relay

## Context

A [public id](0027-public-ids.md) is long: it can be copied or photographed, not said aloud. A
short name can be, but someone must keep the list. Whoever keeps it learns who is in it, can
lie about it, and can be asked for all the names one after the other
([ADR 0005](0005-identity-and-discovery.md)).

## Decision

**Each relay keeps its own list, and a nickname is unique there.** There is no list above
them. The same nickname can belong to two people on two relays, and the app always shows the
relay beside it.

**Nobody has one unless they take it.** It leads to the public id, on the same relay, which is
created with it. Whoever finds it can send one request, as always with a public id.

**A nickname has 3 to 32 characters:** letters without accents, digits and `_`, beginning with
a letter. Capital letters do not count. With other alphabets two different nicknames could
look the same.

**The app looks on all the relays that the device knows,** when the person asks and not while
they write. Only the whole nickname finds someone. The relays that do not answer are named.

**The relay does not receive the nickname.** It gets a number derived from it and from the
relay's address, and a record that only those who know the nickname can open. The record holds
the public id, signed by the device in it for that nickname on that relay, and the signature
of the first device if it is another ([ADR 0039](0039-devices.md)). The relay cannot make one
nickname lead to the public id of another.

**Whoever comes first has it, and holds it with a random key.** The device says every day that
it still wants it. After 90 days of silence it is free again, as the queue it leads to.

**It belongs to the person.** All their devices know it and its key. One receives the requests,
and another can take its place at any time. When a device is removed the key changes, and if it
was the one receiving, the first device takes its place.

**Limits for each address:** 10 new nicknames a day, and 100 searches an hour.

## Alternatives

- **One list for everybody:** nicknames unique in the world, and one server that knows them all
  and that every relay would have to trust.
- **`name@relay`:** unique, but one must know the relay too. Looking on all those known does
  the same with less to write.
- **Results while writing, or for a part of the nickname:** more comfortable. With it anyone
  could list everybody in minutes, and the relays would see every letter.
- **Private information retrieval:** the relay would not learn what is looked for. Too heavy
  for now, and it would still know that one is looking.

## Consequences

- **A nickname can be guessed.** Whoever runs the relay, or copies its database, can try all
  the likely ones and find which exist. The derived number stops those who look, not those who
  try. The same is true of those who search, only slower.
- **A relay can lie.** It can say that nobody has a nickname, or give it to someone else. A
  nickname proves nothing about who someone is, and the app says so where it shows the
  result. The safety codes do.
- Whoever has a common name first keeps it. There are no reserved nicknames, and no way to
  complain other than to whoever runs the relay.
- Whoever stays away for 90 days can find that someone else has theirs. The app tells them.
  Those who already have a chat with them notice nothing, because chats do not use it.
- A relay must be updated before it can keep nicknames. The app names those that cannot.
