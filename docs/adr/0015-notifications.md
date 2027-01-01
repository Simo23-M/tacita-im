# 0015: Notifications without a push service

Status: accepted for development

## Context

Phones stop apps that are not on the screen. The usual way around it is a push
service: on Android, Google's. Even if a push carries no content, Google learns which
device receives something and when, and the app needs Google's closed library.

## Decision

**On Android the app itself stays connected to its relay.** Nobody else learns that a
message has arrived. It works on phones without Google too.

**Off until someone turns it on, and the app asks once.** It does so when there is a chat or
a request, not at the first start, and explains the price: a fixed notice, which Android
requires, and some battery. Only after a yes does Android ask for the permissions. The first
versions had a switch and did not mention it. People believed that messages were lost, because
nothing arrived until they opened the app. If it is off, or something that Android decides
stands in the way, the list of chats shows it.

**The fixed notice can be hidden, but only by its owner.** The app asks for the least visible
kind, and Android raises it. The notifications screen opens the setting that turns it off:
the connection stays, and messages have their own notifications.

**A notification says who, never what.** Android can keep a history of notifications
and show them to other apps. On a lock screen that hides private details, not even the
name appears.

**Fewer, longer requests.** On the screen a request waits up to 20 seconds, in the
background 4 minutes, so that the phone can sleep in between. About every quarter of an
hour Android wakes the app for a moment to look for messages, in case a connection died
without a sign. When the app returns to the screen, all connections are replaced.

**One engine for window and background.** The service and the window share the same
running app. There is only one place that opens the database and one that decides what
to show.

## Alternatives

- **Google's push service:** reliable and kind to the battery, but see above.
- **UnifiedPush:** an open standard where people choose their push service. A good
  future option, but it needs a second app and a public address for the relay.
- **Checking every quarter of an hour:** almost free, but a conversation is impossible.

## Consequences

- The relay sees when the phone is reachable all day, not only while the app is used.
- There is one connection per chat, so battery use grows with the chats. It has not been
  measured yet.
- Some manufacturers stop background apps anyway. People may have to allow Tacita in
  the settings of the phone.
- Google Play reviews this kind of background work and may refuse it.
- iOS does not allow this. There, Apple's push service is unavoidable and needs its own
  decision.
