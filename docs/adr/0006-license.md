# 0006: AGPL-3.0 with app store permission

Status: accepted; the wording of the permission needs legal review

## Decision

License all code as AGPL-3.0-only. Add a section 7 permission for app store
distribution once its wording is reviewed.

## Reasons

- Anyone who offers a modified Tacita server must publish its source.
- App store terms are widely considered to conflict with the GPL family. The
  copyright holders can grant an exception for their own code.

## Consequences

- Every contributor must agree to the permission. Do not accept outside
  contributions until the text and the contribution process are ready.
- Dependencies must be AGPL-compatible *and* usable in app stores: the
  permission does not cover other people's GPL or AGPL code.
