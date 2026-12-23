# 0002: Rust for core and server

Status: accepted

## Context

The core runs on Android, iOS, desktop and web, and parses data from strangers.
The main developer has strong C++ experience and is new to Rust.

## Decision

Write the core and the server in Rust.

## Alternatives

- **C++ with MLS++:** already familiar and equally portable, but memory safety
  would depend on discipline alone.
- **Go for the server:** a good fit, since the server never opens messages.
  Rejected to keep one language and share protocol types and tests.
- **Kotlin Multiplatform or Dart for the core:** would still need a bridge to a
  native MLS library.

## Consequences

- Early progress is slower while Rust is learned.
- The core stays synchronous where possible; async stays at the network edge.
- The central parts of the core are written by the maintainer, who must be able
  to explain every line of security-critical code.

## Revisit if

After two in-memory clients exchange messages, the language is still a bigger
obstacle than the problem. Then reduce Rust to a thin layer, or evaluate MLS++.
