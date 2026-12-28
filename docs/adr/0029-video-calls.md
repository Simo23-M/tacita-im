# 0029: Video calls

Status: accepted for development

## Context

People who talk ([ADR 0028](0028-calls.md)) also want to see each other. Pictures need a
hundred times the data of a voice, on networks that change from one moment to the next, and
the voice must not suffer. A camera is also more delicate than a microphone.

## Decision

**A video call is a call with a camera on.** Either side can turn its own on or off at any
moment. The room, the key and the packets are those of a voice call. The relay cannot tell
one from the other, except by how much passes.

**No camera opens by itself.** Whoever starts a video call sees themselves while it rings.
Whoever is called sees nobody, and chooses whether to answer with video or only with the
voice.

**The camera is closed when the call is not on the screen,** and so is the other person's
picture: when the app is in the background, or while one reads the chats. The voice goes on.

**Pictures are VP8, at most 640 pixels wide or high.** Every Android phone must be able to
read and write it, GStreamer has it, and it needs no licence. Each picture says only what
has changed since the last one, except those that stand alone, which are much larger. One
of those is sent at the start, and when the other side asks because it has lost something.

**A picture travels in pieces of up to 1,024 bytes,** filled up to a multiple of 256. If one
is missing the whole picture is thrown away.

**The voice goes first.** What waits to leave is encrypted only when it goes, so a piece of
sound can overtake the pieces of a picture. Only the last word of the call is never dropped.

**Each side says which pictures it has seen, and the other adapts.** If they are seen more
than 120 ms later than usual, they are waiting somewhere on the way, and the voice with
them. Then the sender asks its encoder for less, down to 100 kbit each second. If all goes
well it asks for more, up to 1,200. If they are 350 ms late it skips pictures, and it does so
before encoding them, because one that has been encoded cannot be skipped.

**The relay says how much each side can send,** when one enters a room: 160 KiB each second,
unless whoever runs it chooses otherwise with `--call-rate`. An older relay says nothing,
and lets through 32 KiB. The app then sends poorer pictures.

**Apps that do not know pictures ignore them.** Each side says once a second that it can
receive them. If the other never does, the app explains why the camera is not used.

**The devices belong to the system,** as with the sound. Kotlin and C++ open the camera,
encode, decode and draw. Rust decides when a picture is needed and how good, carries it, and
checks what arrives before a decoder sees it: whether it follows the last one, and whether
its size is reasonable.

## Alternatives

- **H.264:** more phones have a circuit for it, but it has patents, and Linux
  distributions often leave it out.
- **AV1 or VP9:** better pictures for the same data, and too slow on many phones.
- **A constant amount of data, as for the voice:** it would hide how much moves in front of
  the camera, and waste most of it. Below, what it reveals.
- **Two connections, one for the voice and one for the pictures:** on the same network they
  would hold each other up anyway.
- **Filming in the background, or in a small window above other apps:** possible later. A
  camera that is on while one does something else is easy to forget.

## Consequences

- **Whoever watches the network, or runs the relay, can tell a video call from a voice call,**
  and how much moves in front of the cameras: the size of the pictures depends on it. They
  cannot see anything.
- **Decoders are written in C, and read what the other person sends.** It is the same
  exception as for the voice ([threat model](../threat-model.md), requirement 6). It happens
  only during an answered call, while that person's camera is on. On Android the decoder has a
  process of its own. On Linux it runs inside the app.
- **A video call uses up to 540 MB an hour in each direction,** and the relay carries both.
- Over TCP a lost packet holds up the voice too, and there is more to lose. On bad networks
  it is better to turn the cameras off.
- On Linux the camera must be one that gives pictures without compression, as almost all do.
- The chat does not remember whether there were pictures.
