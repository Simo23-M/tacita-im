import '../l10n/strings.dart';
import 'rust/api.dart';
import 'system.dart';

/// Explains what went wrong. Takes any error, because a bug must also end up as a
/// sentence on the screen and not as a frozen button.
String explain(Object error, Strings strings) => switch (error) {
  Problem.invalidRelay => strings.problemInvalidRelay,
  Problem.invalidInvite => strings.problemInvalidInvite,
  Problem.otherRelay => strings.problemOtherRelay,
  Problem.relayUnreachable => strings.problemUnreachable,
  Problem.relayBusy => strings.problemBusy,
  Problem.wrongRelay => strings.problemWrongRelay,
  Problem.messageTooLong => strings.problemTooLong,
  Problem.fileTooLarge => strings.problemFileTooLarge,
  Problem.badPicture => strings.problemBadPicture,
  Problem.noFile => strings.problemNoFile,
  Problem.oldRelay => strings.problemOldRelay,
  Problem.notAdmin => strings.problemNotAdmin,
  Problem.alreadyInGroup => strings.problemAlreadyInGroup,
  Problem.groupFull => strings.problemGroupFull,
  Problem.lastAdmin => strings.problemLastAdmin,
  Problem.invalidDomain => strings.problemInvalidDomain,
  Problem.noRecord => strings.problemNoRecord,
  Problem.notSigned => strings.problemNotSigned,
  Problem.dnsUnreachable => strings.problemDns,
  Problem.mustWait => strings.mustWait,
  Problem.noCompanies => strings.problemNoCompanies,
  Problem.chatClosed => strings.closedNotice,
  Problem.locked when isDesktop => strings.problemLockedDesktop,
  Problem.locked => strings.problemLocked,
  Problem.newerDatabase => strings.problemNewer,
  Problem.storage => strings.problemStorage,
  _ => strings.problemUnexpected,
};
