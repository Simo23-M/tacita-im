# 0006: AGPL-3.0 with app store permission

Status: accepted; the wording of the permission needs legal review

## Context

People must be able to verify and run Tacita. A modified version, including one
offered only as a service, should stay open. The app must also be distributable
through app stores.

## Decision

License all code as AGPL-3.0-only. Add a section 7 permission for app store
distribution once its wording is reviewed.

## Alternatives

| License | Modified apps stay open | Modified servers stay open | App stores | Main drawback |
|---|---|---|---|---|
| **AGPL-3.0** | Yes | Yes | Needs a permission | Some companies avoid it |
| GPL-3.0 | Yes | No | Needs a permission | A closed, modified server would be allowed |
| MPL-2.0 | Only the changed files | No | Yes | Closed products can be built around it |
| Apache-2.0 / MIT | No | No | Yes | Anyone can publish a closed fork |

Splitting licenses (a permissive core, an AGPL server) would encourage reuse of the
core, but the core is what people most need to be able to inspect. Making it more
permissive later is easier than the reverse.

*Only* rather than *or later*, so that future versions of the license apply only if
the copyright holders choose them.

## Consequences

- The license protects openness, not privacy: it does not stop someone from running
  a dishonest server.
- While all the code has one copyright holder, that person can publish it in app
  stores without the permission. It becomes necessary with the first outside
  contribution, and for anyone else who publishes the app.
- Every contributor must agree to the permission. Do not accept outside
  contributions until the text and the contribution process are ready.
- Dependencies must be AGPL-compatible *and* usable in app stores: the
  permission does not cover other people's GPL or AGPL code.
- The license does not cover the name or logo, which need separate rules.
