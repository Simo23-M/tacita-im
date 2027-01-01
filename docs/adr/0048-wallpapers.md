# 0048: Wallpapers

- Status: accepted
- Date: 2026-12-31

## Context

People want to tell their chats apart at a glance, and to make them their own. A photo chosen for
that is often a private one.

## Decision

**Each chat has at most one wallpaper:** a design that comes with the app, or a photo.

**It stays on this device.** Neither the other side nor the other devices of this person are told:
screens differ, and a photo would have to travel for nothing. It is not in a
[copy of the chats](0045-finding-and-keeping.md) either.

**A photo is kept in the [encrypted database](0010-local-storage.md),** never in a file of its own, and
goes away with the chat. Rust reads it and writes it again, as it does with
[those that are sent](0024-files.md): at most 1920 pixels long and 1 MiB, without what was hidden in it.

**Designs are drawn by the app,** so they weigh nothing and have a light and a dark version. The
database holds only their name.

**Everything can be read over any of them.** Whatever is not in a bubble, such as days and calls, has
its own background, and in the dark photos are dimmed.

## Consequences

- A linked [browser](0033-browser.md) shows the wallpapers of its device, and can change them.
- An app that does not know a design shows none.
