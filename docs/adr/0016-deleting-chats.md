# 0016: Deleting chats

Status: accepted for development

## Decision

**On the device, everything goes at once:** messages, MLS keys, the mailbox and its
keys, texts not sent yet. An unused invite loses its private key, so whoever still has
it can no longer use it. This works offline.

**The other person is told.** The last envelope says that the chat is closed. Their app
stops sending and shows the chat as read only. Without it their messages would wait
forever, and they would find out anyway.

**The queue is deleted from the relay,** with what is still in it, through a new request:
`DELETE /q/{queue}`. The device remembers the queue and its read key until the relay has
done so, even if the app is closed in the meantime.

## Alternatives

- **Deleting the other person's copy too:** cannot be guaranteed, so it would be a false
  promise. Disappearing messages, agreed by both, may come later.
- **Saying nothing:** more discreet only in appearance, see above.
- **A mark on the relay for deleted queues:** senders would know at once, but the relay
  would keep a record of chats that no longer exist.

## Consequences

- The other person keeps their copy and knows that the chat was deleted. The app says so
  before deleting.
- Someone who uses an invite deleted in the meantime waits without an explanation, as if
  the queue did not exist yet.
- If the notice finds no queue, it is dropped. The same happens if both delete at once.
- Older apps ignore the notice. Older relays refuse the new request, and delete the queue
  after 90 days ([ADR 0012](0012-relay-storage.md)).
- Deleted rows are overwritten, but flash storage may keep old encrypted copies
  ([ADR 0010](0010-local-storage.md)).
