import '../l10n/strings.dart';
import 'file_view.dart';
import 'lasting.dart';
import 'playback.dart';
import 'rust/api.dart';

/// Who did something, or null if it was this device's owner. Between two people a message
/// does not say it: it is [other], as this person knows them.
String? authorOf(ChatMessage message, String other) =>
    message.outgoing ? null : message.author ?? other;

/// What to write for a message in the list of chats. [other] is as in [authorOf].
String describePreview(ChatMessage message, String other, Strings strings) {
  if (message.event case final event?) {
    return describeEvent(event, authorOf(message, other), strings);
  }
  if (message.invite case final invite?) {
    return describeInvite(invite, strings, sent: message.outgoing);
  }
  if (message.call case final call?) {
    return describeCall(call, strings, outgoing: message.outgoing);
  }
  if (message.groupCall case final call?) {
    return describeGroupCall(call, strings, outgoing: message.outgoing);
  }
  final text = switch (message) {
    ChatMessage(later: true) => strings.laterMessage,
    ChatMessage(deleted: true) => strings.deletedMessage,
    ChatMessage(spent: true) ||
    ChatMessage(file: ChatFile(once: _?)) => strings.oncePhoto,
    ChatMessage(poll: _?) => strings.pollPreview(message.text),
    ChatMessage(file: ChatFile(name: final name && != ''), text: '') => name,
    ChatMessage(:final file?, text: '') => describeFile(file.kind, strings),
    _ => message.text,
  };
  if (message.outgoing) return strings.previewYou(text);
  final author = message.author;
  return author == null ? text : strings.previewFrom(author, text);
}

String describeCall(PastCall call, Strings strings, {required bool outgoing}) =>
    switch (call.outcome) {
      // It is still going on, or the app was stopped before it ended.
      CallOutcome.answered when call.talked == 0 => strings.pastCallAnswered,
      CallOutcome.answered => strings.pastCall(
        describeDuration(Duration(seconds: call.talked)),
      ),
      CallOutcome.unanswered when outgoing => strings.pastCallNoAnswer,
      CallOutcome.unanswered => strings.pastCallMissed,
      CallOutcome.declined => strings.pastCallDeclined,
      CallOutcome.busy => strings.pastCallBusy,
    };

String describeGroupCall(
  PastGroupCall call,
  Strings strings, {
  required bool outgoing,
}) => switch (call) {
  PastGroupCall(over: false) => strings.groupCallOpen,
  PastGroupCall(talked: 0) when !outgoing => strings.pastCallMissed,
  PastGroupCall(talked: 0) => strings.pastCallNoAnswer,
  _ => strings.pastGroupCall(describeDuration(Duration(seconds: call.talked))),
};

String describeInvite(
  GroupInvite invite,
  Strings strings, {
  required bool sent,
}) => sent
    ? strings.groupInviteSent(invite.name)
    : strings.groupInvite(invite.name);

/// [author] is null if it was this device's owner.
String describeEvent(GroupEvent event, String? author, Strings strings) {
  final who = event.aboutYou
      ? 'toYou'
      : author == null
      ? 'you'
      : 'other';
  final (actor, person) = (author ?? '', event.person ?? '');
  return switch (event.kind) {
    GroupEventKind.created => strings.eventCreated,
    GroupEventKind.added => strings.eventAdded(who, actor, person),
    GroupEventKind.removed => strings.eventRemoved(who, actor, person),
    GroupEventKind.left => strings.eventLeft(actor),
    GroupEventKind.renamed => strings.eventRenamed(who, actor, event.name),
    GroupEventKind.appointed => strings.eventAppointed(who, actor, person),
    GroupEventKind.dismissed => strings.eventDismissed(who, person),
    GroupEventKind.opened => strings.eventOpened,
    GroupEventKind.restricted => strings.eventRestricted,
    GroupEventKind.deviceAdded => strings.eventDeviceAdded(who, person),
    GroupEventKind.deviceRemoved => strings.eventDeviceRemoved(who, person),
    GroupEventKind.timed when event.lasting == 0 => strings.eventUntimed(
      who,
      actor,
    ),
    GroupEventKind.timed => strings.eventTimed(
      who,
      actor,
      describeLasting(event.lasting, strings),
    ),
  };
}
