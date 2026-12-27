# 0025: Voices and videos

Status: accepted for development

## Context

Voices and videos travel like photos ([ADR 0024](0024-files.md)). Two things are different.
No memory-safe code can read their formats well enough, and a phone writes in half a minute
of video as much as Tacita can send.

## Decision

| | Android | Linux |
|---|---|---|
| Voice notes | Recorded and played | Recorded and played |
| Videos | Chosen, made smaller, played | Chosen if already MP4 with H.264, played |
| Video notes | Recorded, up to one minute, and played | Only played |

**The decoders of the system play them, but only when the person asks.** What arrives
waits, with a preview that Rust reads. A voice shows its bars, which are plain numbers. So a
stranger's file reaches those decoders only after a tap. On Linux each decoder is named in
the code, and GStreamer cannot choose another one that suits the file.

**Voices are recorded in Opus,** at 24 kbit/s, or in AAC on phones older than Android 10.
Fifteen minutes fit in what is fetched without asking.

**A phone makes every video again,** at most 720 pixels on the short side and 2.5 Mbit/s,
less if it is long. The result is always H.264 with AAC, which every device can play.

**MP4 files are cleaned in Rust.** What is not needed to play them is overwritten with
zeros where it is: place, date, title, names of programs. A file with a track that is
neither video nor sound is refused, because phones hide the position there too.

**Nothing stays outside the database.** Files are played from memory. Android records and
converts only to files, so Tacita gives it one that has lost its name: no other app can open
it, and it vanishes when it is closed or if the app dies.

**There is one exception: video notes.** The camera library wants a file with a name. It
stays in the app's private folder while recording, and is then deleted. One left by a crash
is deleted at the next start.

## Alternatives

- **Decoders in Rust:** there is none for H.264 or AAC that is complete and fast enough.
- **A separate process without permissions for the decoders:** much safer, and the best next
  step. Android already does it for its own decoders. On Linux it is work still to do.
- **Ready-made player plugins:** most want a file or an address, and the file would be
  there without encryption.
- **Making videos smaller on Linux too:** the encoder is often missing, for reasons of
  patents.
- **Recording while a finger holds the button:** quicker, but hard for some people and
  uncomfortable with a mouse.

## Consequences

- On Linux a mistake in GStreamer or FFmpeg could let in someone whose file is played.
- Without `gstreamer1.0-libav` a Linux computer plays only voices in Opus.
- Whoever plays a video trusts the sender for its preview: it can show something else.
- The images and the sound of a video are not changed on Linux. An encoder may have
  written its name among them.
- What was in a file that has been deleted can remain on the disk until it is written again.
