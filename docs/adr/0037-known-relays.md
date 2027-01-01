# 0037: Choosing the relays

Status: accepted for development. The relay that comes with the app is now the global one, which
cannot be removed: see [0041](0041-users.md)

## Context

A relay was chosen by writing its address, and the last one was proposed again. People with
two relays had to copy the address each time. A relay offered by Tacita to everybody would
have had no place.

## Decision

**The device keeps a list of relays.** The first is proposed for each new chat, group and
public id, and another can be chosen every time. Those already in use enter by themselves.

**A relay is tried before it enters the list.** The device connects and checks its key. An
address with a mistake is discovered there, not in the first chat.

**The list never touches the chats that exist.** Each one stays on the relay where it was
born. Removing a relay from the list only stops proposing it, and the app says how many
chats still use it.

**Relays can come with the app.** They are a constant in the core, now empty. When Tacita has
one, each device will find it in the list, after those that its owner chose. Whoever removes
it does not find it again.

## Consequences

- Nobody is moved to Tacita's relay by an update.
- The list stays on the device. No relay learns about the others.
- Chats cannot move to another relay yet.
