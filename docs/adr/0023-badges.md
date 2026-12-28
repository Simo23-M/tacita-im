# 0023: Badges, companies and blocking

Status: accepted for development

## Context

People choose their own names ([ADR 0020](0020-names.md)), so a name proves nothing.
Anyone can call themselves "Your Bank". The app should say what it really knows about who
is on the other side, without asking for documents or telling a third party who talks
with whom.

Companies need a way to answer customers. That must not turn into advertising by message.

## Decision

A badge says one thing, which the device has checked by itself. No server grants it, and
the app never puts one on the name that someone gives.

### Verified person

**Given by whoever has compared the safety codes,** by reading them or by scanning the QR
code on the other screen. The code holds both identities, so it also shows if the other
device has the wrong one for this side. It is private: nobody is told.

It belongs to the identity. It counts in groups too, and is forgotten with the last chat
with that person.

It says that nobody is between the two. It does not say what the person is called.

### Company

**A company is a web domain, proved with DNSSEC.** The owner publishes the identity of the
device in the DNS:

```text
_tacita.shop.example  TXT  tacita=<identity, 64 hexadecimal digits>
```

A domain can have several, one for each device. The company's device collects the record
and the signatures that lead from it to the root of the DNS, and sends them **inside the
encrypted chat**. The other device verifies them offline, with the root keys that are part
of the app. Neither the relay nor a DNS server learns who talks with which company.

**The chat is called by the domain, not by the name that the company gives.** If the other
person has chosen a name, the domain stays below it. A domain that does not fit loses its
beginning, because the end says who owns it.

**A proof is believed until its signatures expire, and at most until the check, plus 30
days.** The margin is for messages that wait on a relay. The company's device proves the
domain again every week, and sends the new proof before its next message. After that the
badge fades and the app says that the domain may have changed hands.

### What a company cannot do

- **Write first.** For each message received it can send 5. Totals are compared, so
  messages that cross on the way are never lost.
- **Be in a group,** or invite to one. A device in a group cannot become a company.
- **Go back.** A device can stop being a company, but the chats that saw the badge keep
  the limits.

The company's app respects the limits. The other one enforces them, so a modified app
gains nothing.

### Blocking

**Anyone can close a chat for good and keep its messages.** The relay deletes the queue,
so there is no way left to write there. The other side sees that the chat is closed, as
when it is deleted ([ADR 0016](0016-deleting-chats.md)). Only a new invite starts again.
In a chat with a company the button is always in sight.

## Alternatives

- **A phone number checked by SMS:** familiar, but it costs money for each message, tells
  a provider who uses Tacita, and proves only that someone has a SIM. If it comes, it will
  be optional.
- **Identity documents:** strong, but Tacita would keep the data that it exists to avoid.
- **A list of companies approved by Tacita:** simple to read. It would make Tacita the
  judge of who is honest, and every app would have to ask for the list.
- **A file on the company's website:** easier to publish than DNSSEC. Every customer's
  device would connect to the company to check it, and reveal its IP address
  ([ADR 0007](0007-ip-addresses.md)).

## Consequences

- **The domain must use DNSSEC.** Many do not, but most registrars can turn it on.
- **A domain is not a guarantee of honesty.** `your-bank-help.example` can be proved by
  anyone who buys it. The app says that the domain is checked, and nothing more.
- **A dishonest company can pretend to be a person.** It then has no badge and no
  limits. Nothing technical can prevent it. An invite is still needed to reach anyone,
  and blocking always works.
- The company's device asks public resolvers (Quad9, then Cloudflare) for its own domain.
  They see its IP address and the domain, which is public. Nobody else asks the DNS.
- Whoever controls the domain, its DNS or a zone above it can prove it.
- A record that is removed keeps working until the proofs already sent expire.
- Older apps ignore the proof and the limits. The relay does not change.
- An invite works once, so a company would need one for each customer. A
  [public id](0027-public-ids.md) works for all of them.
- The code that verifies DNSSEC, `dnssec-prover`, has not been audited for Tacita.
