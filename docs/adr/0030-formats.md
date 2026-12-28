# 0030: Formats of photos and videos

Status: accepted for development

## Context

Tacita could only send photos in the formats of the web, or in those that the system knew.
From a computer it only sent videos that were already MP4 with H.264. People have many other
files. But each format is one more decoder, and decoders are where attackers look for
mistakes ([ADR 0024](0024-files.md)).

## Decision

**Many formats can be chosen, few can arrive.** Whatever someone chooses becomes, on their
own device, what Tacita already sends: JPEG, WebP, GIF or MP4. Whoever receives it reads the
same four formats of pictures as before. They need no new version, and strangers get no
new way in.

### Photos and stickers

All are read in Rust, the same on every system, by looking at the content and not at the
name:

| | |
|---|---|
| As before | JPEG, PNG, GIF, WebP |
| Phones and the web | HEIC, AVIF, JPEG XL, SVG, PNG that moves |
| Cameras | RAW of the main makers, such as DNG, CR2, CR3, NEF, ARW, RAF, ORF, RW2 |
| Printing and drawing | TIFF, PSD and PSB, JPEG 2000 |
| Films and games | EXR, HDR, DDS, TGA, QOI |
| Older ones | BMP, ICO, ICNS, PCX, PNM, SGI, XBM, XPM, WBMP, farbfeld |

**If Rust cannot read one, the system tries,** as before.

**From a RAW Tacita takes the finished JPEG** that the camera leaves inside. What the sensor
saw needs a program of its own, and somebody's taste.

**A drawing takes nothing with it.** An SVG can name other files, and Tacita ignores them:
otherwise a drawing made by someone else could carry a private photo away. It is drawn with
the fonts of the device.

**Colours are changed for the usual screens.** Phones see more of them and note which ones
the numbers stand for. That note does not leave with the photo, so without this it would
look dull.

**A PNG that moves becomes a GIF,** which has at most 256 colours in each moment.

**The new decoders contain no unsafe code of their own,** except that of AV1, which keeps it
apart in a small library. Sizes are checked before reading, and the memory is limited.

### Videos

**A computer now makes videos again too,** as Android does: at most 720 pixels on the short
side and 2.5 Mbit/s, less if it is long. GStreamer reads whatever the installed plugins
know, such as MKV, WebM, AVI, MOV, WMV, FLV, MPEG, MXF and OGV.

**What is already right is not made again.** H.264 and AAC are copied if every device can
play them and the file fits. So most MP4 files lose nothing. This is not possible for videos
in MKV, which does not say when each picture must be decoded, and for turned ones.

**It happens in memory.** Nothing is left on the disk without encryption.

**For what a person chooses, GStreamer can use any decoder.** For what arrives, `player.cc`
still names them one by one.

**On Android the file is examined by the library that converts it,** and not by the system,
which knows fewer kinds. What can be decoded still depends on the phone.

## Alternatives

- **Sending files as they are:** nothing to convert, but every app would need every decoder,
  and would use it on what strangers send.
- **FFmpeg inside the app:** the same formats everywhere. It is large, written in C, and
  its encoder of H.264 has patents to think about.
- **The decoders of the desktop for HEIC and AVIF:** often not installed, and different on
  each computer.
- **Reading RAW files completely:** every camera is different, and the result would be worse
  than what the camera made.

## Consequences

- To convert videos a Linux computer needs `gstreamer1.0-libav` and either
  `gstreamer1.0-plugins-ugly` or `gstreamer1.0-plugins-bad`. The package recommends them.
  Without them only MP4 files that are already right can be sent, and the app says what to
  install.
- The app is larger, and there are many more libraries to keep up to date.
- `heic` and `rav1d-safe` are under the AGPL-3.0, like Tacita ([ADR 0006](0006-license.md)).
  With another licence Tacita could not use them.
- A file made on purpose can still find a mistake in a decoder when someone sends on what
  they were given elsewhere.
- Android has no decoder for WMV, MPEG-1, ProRes and the oldest FLV files, so they can only
  be sent from a computer. BPG, FLIF and layered files other than Photoshop's are not read.
- Some very old cameras leave no finished picture in their RAW files, or only a small one.
