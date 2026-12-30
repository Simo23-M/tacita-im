import 'package:flutter/foundation.dart';

import '../l10n/strings.dart';
import 'player.dart';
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
  Problem.emptyFile => strings.problemEmptyFile,
  Problem.noFile => strings.problemNoFile,
  Problem.oldRelay => strings.problemOldRelay,
  Problem.notAdmin => strings.problemNotAdmin,
  Problem.alreadyInGroup => strings.problemAlreadyInGroup,
  Problem.groupFull => strings.problemGroupFull,
  Problem.lastAdmin => strings.problemLastAdmin,
  Problem.unknownRelay => strings.problemUnknownRelay,
  Problem.invalidDomain => strings.problemInvalidDomain,
  Problem.noRecord => strings.problemNoRecord,
  Problem.notSigned => strings.problemNotSigned,
  Problem.dnsUnreachable => strings.problemDns,
  Problem.mustWait => strings.mustWait,
  Problem.alreadyTalking => strings.problemAlreadyTalking,
  Problem.noCompanies => strings.problemNoCompanies,
  Problem.noCalls => strings.problemNoCalls,
  Problem.inCall => strings.problemInCall,
  Problem.nicknameTaken => strings.problemNicknameTaken,
  Problem.invalidNickname => strings.problemInvalidNickname,
  Problem.invalidRecovery => strings.problemInvalidRecovery,
  Problem.unknownRecovery => strings.problemUnknownRecovery,
  Problem.noUser => strings.problemNoUser,
  Problem.notFirstDevice => strings.problemNotFirstDevice,
  Problem.tooManyDevices => strings.problemTooManyDevices,
  Problem.deviceInUse => strings.problemDeviceInUse,
  Problem.cannotAnswer => strings.problemCannotAnswer,
  Problem.chatClosed => strings.closedNotice,
  Problem.locked when isDesktop => strings.problemLockedDesktop,
  Problem.locked => strings.problemLocked,
  Problem.newerDatabase => strings.problemNewer,
  Problem.storage => strings.problemStorage,
  MediaProblem.cannotPlay when kIsWeb => strings.problemCannotPlayBrowser,
  MediaProblem.cannotPlay when isDesktop => strings.problemCannotPlayDesktop,
  MediaProblem.cannotPlay => strings.problemCannotPlay,
  MediaProblem.badVideo when isDesktop => strings.problemBadVideoDesktop,
  MediaProblem.badVideo => strings.problemBadVideo,
  MediaProblem.noMicrophone => strings.problemNoMicrophone,
  MediaProblem.noCamera => strings.problemNoCamera,
  _ => strings.problemUnexpected,
};
