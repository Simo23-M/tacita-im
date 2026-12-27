# 0019: The Linux app

Status: accepted for development

## Context

The app has been compiling for Linux since the beginning, to develop it. On a computer it
needs a window that is not a stretched phone, a keyboard that behaves as expected, and
notifications.

## Decision

**One app.** The same screens and the same core. With a window at least 720 points wide the
list of chats stays on the left and the other screens open beside it. Below that it is the
phone's app.

**The key of the database is in the system's keyring** (the Secret Service: GNOME Keyring,
KWallet). Without one Tacita does not start, and says why: a key in a file next to the
database would protect nothing.

**Closing the window quits, unless the person asks to go on receiving.** It is the same
switch as on the phone. When it is on, closing the window hides it, and Tacita starts
with the session. The only record of it is the file in `~/.config/autostart`, so
desktops can show it and turn it off too.

**Notifications say who wrote, never what,** as on the phone, because the system may keep
them. While Tacita is open they do not depend on the switch.

**Only one copy runs.** Starting it again shows the window of the first.

**A message counts as read only if the window has the focus.** Visible is not enough: it may be on
another screen, or behind something.

**The code for Linux is small and in C++** (`app/linux/runner`), over GTK and GLib, which
Flutter already needs. No other packages.

## Alternatives

- **An icon in the system's tray:** GNOME does not show it without an extension.
- **Asking for a passphrase, as the command-line client does:** a good addition for those
  without a keyring, or who do not trust it. It would be asked at every start of the
  session.
- **Flatpak:** the best way to reach every distribution, and it isolates the app. It needs
  permissions for the keyring and for running in the background, so it comes later.

## Consequences

- **Any program that the same person runs can ask the keyring for the key.** Linux does
  not separate programs as Android does. The database is protected from a stolen
  computer and from other users, not from malware.
- A window with the messages can be captured by other programs, above all under X11.
- With the window closed nothing on the screen says that Tacita is running, except the
  notifications.
- The package works on systems with a C library as recent as that of the computer that
  builds it.
