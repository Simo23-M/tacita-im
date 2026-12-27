# 0022: Groups

Status: accepted for development

## Context

In a group people come and go, some decide for the others, and two of them may change it
at the same moment. The relay must not learn that a group exists, so it cannot be the one
that decides who may do what, or in which order.

## Decision

### Who can do what

**Whoever creates a group is its administrator, and can appoint others.** Administrators
rename the group, remove people, and appoint or dismiss administrators, themselves
included. There is always at least one: the last must choose another before leaving.

**Only administrators add people, unless they open the group,** and then everyone can.

**The rules are inside the group, not on the relay.** The name, the administrators and
whether the group is open are part of the MLS group context. Each member's name and
address are part of its leaf. All of it is signed and the same for everyone. Every device
judges every change by itself, before applying it, so a modified app gains nothing.

### Joining

**Nobody ends up in a group without accepting.** The invite travels in the chat between
two people who already know each other, and so does the answer. Only then is the person
added. They see no message from before.

**Members see each other's names, but the app says who is a stranger.** Names are chosen
freely ([ADR 0020](0020-names.md)). For people with whom there is a chat, the app shows
the name used there.

### One change at a time

A change to the group is an MLS commit, and only one can follow each epoch.

**The relay offers slots.** A slot is a box that only the first to come can fill. Before
a change, its author writes it in the slot of the current epoch. If it is taken, the
author applies what is there and tries again on top of it. The slot's address and key
come from the epoch's secrets, so only members can compute them, and the relay cannot link
a slot to the group or to the one before. The contents are sealed as in
[ADR 0009](0009-sealed-envelopes.md).

**Whoever wins also sends the change to each member's queue,** as with messages. A member
who receives something from an epoch not reached yet keeps it and reads the slot, so
nobody waits for a device that went offline in between.

If a slot holds something invalid, everyone notices and goes on to the next one.

### Messages

Each message is encrypted once and sent to every member in a separate envelope, under an
address used only for that group. The author's identity comes from MLS and cannot be
forged by another member.

### Limits

| | |
|---|---|
| Members | 32 |
| Changes a message can be late by | 16 |
| Messages kept while waiting for a change | 64 |

Everyone must use the same relay, as in ADR 0007. Every change renews its author's keys,
and those who write renew theirs every 7 days ([ADR 0018](0018-renewing-keys.md)).

## Alternatives

- **A log for each group on the relay:** simpler to follow, but the relay would see every
  group, its size and its activity.
- **Letting everyone apply changes and repairing conflicts later:** there is no
  repair for MLS epochs that split.
- **Separate chats between every pair:** no ordering needed. Members could disagree on who
  is in the group, and nothing would show it.
- **An invite link for the group:** convenient, but whoever finds it enters. It may come
  later, with approval by an administrator.

## Consequences

- The relay sees one device send several envelopes at once. From that and the IP address
  it can guess that a group exists and how large it is, though not its name or rules.
- Sending costs data in proportion to the members, hence the limit of 32.
- **The relay and every app must be updated.** An older relay has no slots, and the app
  says so. An older app ignores the invite.
- A malicious relay can hold back changes, or show different ones to different members.
  It cannot invent one: only a member can write it. An administrator who conspires with
  it could split the group in two.
- A malicious member can fill slots with nonsense and slow changes down, until removed.
- A device away for more than 30 days may miss a change, and must be invited again.
- If the only administrator disappears, or the last two leave at the same moment, nobody
  can change the group. The others can
  still write, and can create a new one.
- A person who accepts and then deletes the group before being let in still appears
  among its members, until an administrator removes them.
