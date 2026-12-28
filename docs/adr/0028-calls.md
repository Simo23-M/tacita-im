# 0028: Voice calls

Status: accepted for development

## Context

Two people who already have a chat want to speak. The usual way to call over the internet
connects the two devices directly, which tells each the IP address of the other. Tacita
does not allow that ([ADR 0007](0007-ip-addresses.md)). Nor is there a push service to wake
a phone.

## Decision

**A call is a room on the relay where two connections meet.** The relay passes packets
from one to the other. It keeps nothing and writes nothing down. Whoever is there sees
only the relay's address.

**The chat sets it up.** The caller chooses a random room and a random key, and sends them
in an MLS message. So a call is as authentic as the chat, and the relay learns neither who
calls nor the key. The key is never saved.

**The phone rings only if the caller is still in the room.** A notice that arrives late
becomes a missed call.

| Moment | How long |
|---|---|
| The caller waits for an answer | 60 s |
| The callee looks for the caller before giving up | 10 s |
| A caller who disappears while it rings | 15 s |
| Either one disappears while they talk | 30 s, during which both try to come back |

**Every packet says what its sender is doing:** waiting, talking, or how it has ended. It
is repeated every second, so losing packets, or the whole connection for a moment, does not
leave the two sides in disagreement.

**Packets are encrypted with ChaCha20-Poly1305,** with a different key for each direction.
A counter is the nonce and must always grow, so the relay cannot repeat, reorder or alter
them. It can only drop them.

**The sound is Opus, always 80 bytes for each 20 ms.** Many programs save data in silence,
or on easy sounds. Then the size of packets reveals who is talking and even some words. A
muted microphone sends silence, of the same size.

**The two calls of people who call each other at once become one.** Both choose the room
with the lower number.

**Who can call:** two people with an open chat. Groups have calls of their own
([ADR 0031](0031-group-calls.md)). Companies have none, as their writing is limited too
([ADR 0023](0023-badges.md)).

**The devices belong to the system, the sound to Rust.** Kotlin and C++ open the microphone
and the speaker, and exchange samples with [`tacita-voice`](../../voice/src/lib.rs) without
passing through Dart. It encodes them, makes up for an uneven network, and on Linux removes
the echo. On Android the phone does, because it knows its own microphones. The microphone
opens only after an answer.

**On a locked phone the call is all that can be seen.** Going to the chats asks to unlock it.

**The relay has limits** ([ADR 0017](0017-relay-limits.md)): 16 connections to rooms for each
client, 1,000 rooms, 160 KiB each second for pictures too ([ADR 0029](0029-video-calls.md)),
and packets of at most 1,200 bytes. A connection
that says nothing for 30 seconds is closed.

**A device looks for at most 16 callers at once.** Each search needs its own threads, and a
contact could leave thousands of false calls. The others become missed calls.

## Alternatives

- **WebRTC:** complete, but a very large library in C++. It looks for direct connections,
  and must be told not to.
- **UDP, through TURN or QUIC:** a lost packet would not hold up the next ones. It needs a
  second port, a second protocol and other keys, and some networks block it. The room can
  change transport later without changing the chat, the packets or the sound.
- **Ordinary telephone numbers:** a company would have to connect the call, hear it, and by
  law keep a record of it.

## Consequences

- **The relay sees that two IP addresses are in the same room,** when, and for how long. It
  links the two people more clearly than messages do. It cannot hear them, or tell who is
  speaking.
- **Whoever watches the network can recognise a call** by its steady traffic: about 5 KiB each
  second in each direction.
- **Over TCP a lost packet delays those after it.** On a bad network the voice breaks up
  where UDP would only crackle. On one computer, the delay from mouth to ear is about a tenth
  of a second, to which the network adds its own.
- **A phone that sleeps deeply may ring late or not at all,** if the system has suspended its
  connection ([ADR 0015](0015-notifications.md)). The call is then in the chat as missed.
- **Opus is written in C.** It reads what the other person sends, which is an exception to
  requirement 6 of the [threat model](../threat-model.md). It runs only after an answer, on
  packets from that person, and with the checks that its authors offer.
- The name of who is calling is visible on a locked phone, as with any call.
- Relays must be updated. Until then the app says that the relay is too old. Older apps
  ignore the call, and whoever calls gets no answer.
- Building the app for Android now needs CMake.
