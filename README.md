# tacita-im

Tacita: open source, privacy-first messenger. Named after the Roman goddess of silence.

> **Status: early development.** There is a first [app for Android and
> Linux](app/README.md) to experiment with, and nothing here has been audited. Do not
> rely on Tacita to protect real conversations.

## Principles

- **Your messages are readable only on your devices and your contacts' devices.**
- **Tacita never shares your device's IP address** with contacts, groups or other
  relays. Only the relay you connect to sees it.
- **What the server can still learn is written down**, not hidden.

These are design commitments; the [threat model](docs/threat-model.md) states
their limits.

## Design

- [Threat model](docs/threat-model.md): what Tacita protects, and what it does not
- [Architecture](docs/architecture.md): components and how a message travels
- [Roadmap](docs/roadmap.md): phases and exit criteria
- [Decision records](docs/adr/README.md): what was chosen, and why

## License

[AGPL-3.0-only](LICENSE): you can use, study, change and share Tacita, but anyone
who distributes it or runs a modified version as a service must offer their source
under the same terms. [Why this license](docs/adr/0006-license.md).

An [app store permission](LICENSE-EXCEPTIONS.md) is
drafted but not yet in force.
