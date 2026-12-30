# 0024: Photos and other files

Status: accepted for development

## Context

An envelope holds 64 KiB, and a photo needs more. Pictures also bring two dangers of
their own: what a phone writes inside them, such as where they were taken, and the
decoders that read them, where a mistake lets a stranger run code.

## Decision

### On the relay

**Files are left on the relay in encrypted parts,** 512 KiB each, away from the queues.
Each file has a random key, from which each part gets an address and a key of its own
(HKDF, then ChaCha20-Poly1305). That key travels in the message, so only those in the
chat can find the parts, or tell that two of them belong together.

**The last part is padded** to 16, 32, 64, 128, 256 or 512 KiB. The relay sees how many
parts arrive from one address and roughly how large they are, never which file they are.

**The file leaves before the message that tells of it.** Whoever reads the message finds
the file, and a phone that goes offline halfway goes on from the same part.

**Between two people the recipient erases the parts** once it has them all, with a key
that is in the message. In a group that key is not given: one member could erase a file
before the others see it. There, and when nobody collects them, parts expire after 30
days, like messages.

| | |
|---|---|
| Largest file | 64 MiB |
| Fetched without asking | Up to 8 MiB |
| Space on the relay | 16 GiB, or `--file-space` |
| Stored by one address ([ADR 0017](0017-relay-limits.md)) | 1 GiB a day |

Files have their own database on the relay, `files.db`. However full it is, messages keep
their space.

### On the device

**Files are kept inside the encrypted database** and never as files of their own. The app
receives them from the system's file picker in memory, without the usual temporary copy,
which would stay on the disk without encryption. Saving one elsewhere is a choice, and
the app says that it is then no longer protected.

**Pictures are written again before leaving.** Photos become JPEG, at most 2048 pixels
long, or as large as they are if the person asks: up to 16 million pixels, the most that
any version of the app accepts from others. Either way only the pixels are copied, so place,
date and device stay behind. Animations keep
their frames and lose everything else.

**What arrives is read in Rust,** by decoders that contain no unsafe code or, for JPEG,
with that code turned off. There is a limit on the pixels, and Flutter only receives
finished ones. The system's decoders are used for a photo that this device's owner has
chosen, in a format that Rust does not know. Since [ADR 0030](0030-formats.md) it knows
many more, for chosen photos only. Voices and videos are another matter
([ADR 0025](0025-voices-and-videos.md)).

**The sender says what a file is, from a short list** in `media.rs`. Anything else is
refused before any decoder sees it.

### Documents

*Added on 2026-12-30.*

**Any file can be sent, and none is opened.** Tacita does not read a document, on either side:
it can only be saved, after a warning, and never under a type that a system would open by itself.

**It leaves as it is.** Cleaning every format is impossible, and cleaning a few would let people
believe that all are. The app says that whatever is written inside, such as author and dates,
goes with it.

**Its name travels in the message,** where only those in the chat can read it. Each device makes
it safe again on arrival: no folders, no invisible characters or changes of direction, at most 200
bytes. The end, which says what the file is, is always shown apart.

### Stickers and GIFs

**A sticker is a picture that others can keep.** Each person's collection stays on their
device. There are no packs to download.

**There is no search for GIFs.** It would tell a company what people want to say. GIFs come
from the device, or from a keyboard that offers them.

## Alternatives

- **Many envelopes instead of parts:** nothing new on the relay. Files would fill the
  queues, and in a group each member would need a copy.
- **The message first, and then the file:** it would appear sooner, but the recipient
  would ask the relay again and again for something that may never come.
- **One key for the file and a counter for the parts:** the usual way. Separate keys give
  the addresses too, and leave no nonce to get wrong.
- **Decoders of the system:** faster, and they know more formats. They are also a common
  way into phones.

## Consequences

- The relay learns that an address stores or reads parts, how many and when. With one
  relay, it can guess that whoever reads them received them from whoever wrote them.
- A message written while a file is leaving can arrive before it.
- **The relay and every app must be updated.** An older relay has no place for files, and
  the app says so. An older app ignores the message.
- Someone who takes the relay's disk finds parts that they cannot open or connect.
- A file sent to a group stays for 30 days, even if everyone has it.
- The preview, up to 16 KiB, is in the message: it is seen even if the file is gone.
