# 0034: Video in group calls

Status: accepted for development

## Context

Those who talk in a group ([ADR 0031](0031-group-calls.md)) want to see each other, as two
people already can ([ADR 0029](0029-video-calls.md)). Each has a different network, and
pictures need far more of it than voices. The relay must not learn what it carries, so it
cannot choose, or make a picture smaller.

## Decision

**Each camera has a room of its own on the relay.** Whoever turns it on creates a room with a
random number, and says which in the call, encrypted like everything else there. Whoever
wants to see goes in. The room ends with the camera. What the camera shows goes to all the
others in the room, and what they answer goes only to it.

**Nothing travels that nobody watches.** A device enters only the rooms of the cameras that
are on its screen. If nobody is in a room, the camera sends nothing.

**The voice stays where it was,** on a line of its own. Pictures that wait at the relay never
hold it up. Apps that do not know cameras go on talking and ignore them.

**The keys come from those of the call.** Each room has its own, derived from the present key
of the group, and changes with it. Each picture is signed with the key that its owner has
already shown to be theirs. Whoever is removed from the group sees nothing more, and nobody
can show something as another member.

**At most six cameras.** Together they use as much of the network as one alone: the more
there are, the smaller and simpler each picture is.

| Cameras on | Longest side | At most, for each |
|---|---|---|
| 1 or 2 | 640 pixels | 1,000 or 600 kbit each second |
| 3 or 4 | 480 pixels | 400 or 300 |
| 5 or 6 | 320 pixels | 240 or 200 |

**Whoever films looks after its own network, and whoever watches after theirs.** The sender
follows only the first answer to each picture. If even that is late the problem is on its
side, and it sends less, as in ADR 0029. If all that a device watches has been arriving late
for three seconds, the problem is probably its own network: it leaves the last camera, says
so in its place, and tries again after 20 seconds, then less and less often. One slow phone
does not make the pictures worse for everybody.

**A call can start with the camera on.** The others are not told while it rings. No camera
opens by itself.

## Alternatives

- **Each picture in several sizes, and a relay that chooses:** what large services do. The
  relay would have to know which packets belong together, and phones would encode more than
  once. Another size can become another room later, without changing the relay.
- **One room for all the cameras:** fewer connections. But everyone would receive everything,
  and whoever has a slow network could not give up a part.
- **Everything in the room of the call:** the pictures would hold up the voices, and older apps
  would receive them for nothing.
- **Sending as much as the slowest can receive:** simpler, and one person in a lift would spoil
  the call for all.

## Consequences

- **The relay learns who has a camera on, and which addresses watch which camera.** It cannot
  see anything, and it does not know which member is which.
- **Every device in a call of six has up to seven connections.** The relay allows 64 for each
  address instead of 16.
- **It costs the relay about 1 Mbit each second for each person who watches everything.** With
  6 people it is about 6 Mbit in all. Whoever runs a small one can lower `--call-rate`.
- A decoder runs for each camera on the screen. On Linux they run inside the app.
- If two networks are slow at the same time, or the only camera on the screen is the slow one,
  a device may give up a picture for a fault that is not its own. It comes back by itself.
- If two people turn on the last camera together, both see it start and one of them stops.
- The relay must be updated. With an older one the app says so, and the voice goes on.
