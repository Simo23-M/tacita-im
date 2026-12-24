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
- The maintainer must be able to explain every line of security-critical code,
  whoever wrote it.

## Revisit if

The language stays a bigger obstacle than the problem for the maintainer. Then
reduce Rust to a thin layer, or evaluate MLS++.
