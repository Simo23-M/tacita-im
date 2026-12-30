import 'dart:async';

import 'package:flutter/widgets.dart';

import 'badge.dart';
import 'browser/link.dart';
import 'browser/remote.dart';
import 'calls.dart';
import 'gate.dart';
import 'journal.dart';
import 'mute.dart';
import 'rust/api.dart';
import 'system.dart';

enum ConnectionStatus { online, offline, wrongRelay }

/// What the screens show, read again whenever the core reports a change. The
/// database is the only source: nothing here is kept in two places.
///
/// It also runs without a screen, to receive messages in the background.
class AppModel extends ChangeNotifier {
  AppModel(this.tacita, this.system, {this.onUnlinked}) {
    final now = WidgetsBinding.instance.lifecycleState;
    _onScreen = now.isVisible;
    _attended = now.isAttended;
    // Not `onShow` and `onHide`: a window that opens after the app has started in
    // the background goes from detached to resumed, without calling them.
    _lifecycle = AppLifecycleListener(
      onStateChange: (state) {
        final back = state.isAttended && !_attended;
        _attended = state.isAttended;
        calls.setAttended(_attended);
        gate.setAttended(_attended);
        // Chats that are open are now being read.
        if (back) notifyListeners();
        if (state.isVisible != _onScreen) {
          unawaited(_setOnScreen(state.isVisible));
        }
        // Permissions may have changed while the system's settings were open.
        if (state == AppLifecycleState.resumed) unawaited(_readBackground());
      },
    );
    calls = Calls(tacita, system, nameOf: (id) => chat(id)?.title ?? '')
      ..setAttended(_attended)
      ..addListener(notifyListeners);
    gate = Gate(tacita, system)
      ..setAttended(_attended)
      ..addListener(notifyListeners);
    browser = BrowserLink(
      tacita,
      onChanged: () => unawaited(reload()),
      connection: () => _online,
    )..addListener(_followBrowser);
    unawaited(_setOnScreen(_onScreen));
    _updates = tacita.updates().listen(_onUpdate);
    _events = system?.events.listen((event) {
      if (event == SystemEvent.refresh) unawaited(_quietly(tacita.refresh()));
    });
    unawaited(_readBackground());
  }

  final Tacita tacita;

  /// The first device of this person has removed this one: nothing here should remain.
  final VoidCallback? onUnlinked;

  /// Null where notifications and sharing are not available.
  final System? system;
  late final Calls calls;
  late final BrowserLink browser;
  late final Gate gate;
  bool _browsing = false;
  late final StreamSubscription<AppUpdate> _updates;
  late final StreamSubscription<SystemEvent>? _events;
  late final AppLifecycleListener _lifecycle;

  /// Null until read for the first time, or where it is not available.
  BackgroundStatus? background;

  /// The person has just refused, so they need to know how to change their mind.
  bool notificationsRefused = false;

  /// Null until read for the first time.
  List<ChatSummary>? chats;

  /// From strangers who have this device's public id, the most recent first.
  List<ContactRequest> requests = const [];
  ConnectionStatus connection = ConnectionStatus.online;

  /// Whether this person exists for the others.
  UserState user = UserState.unneeded;
  bool _later = false;

  /// Whether to show nothing but how to register. A page in a browser leaves it to the
  /// device.
  bool get mustRegister =>
      user == UserState.missing && !_later && tacita is! RemoteTacita;

  /// Until the app starts again.
  void registerLater() {
    _later = true;
    notifyListeners();
  }

  /// The device cannot save new messages, or read the ones it has.
  bool storageFailing = false;

  late bool _onScreen;
  late bool _attended;
  Future<void>? _reading;
  bool _readAgain = false;
  bool _disposed = false;

  /// How many unread messages of each chat the person already knows about.
  final _known = <String, int>{};

  /// The same for the messages that were edited after they were read.
  final _knownRevised = <String, int>{};

  /// The chats where they know that someone has called them by name.
  final _calledIn = <String>{};
  int? _knownRequests;

  /// Whether someone is looking at the chats, so that what they show has been read.
  bool get attended => _present && !calls.shown;

  /// Whether someone who may see the chats is there.
  bool get _present => _attended && !gate.locked;

  ChatSummary? chat(String id) =>
      chats?.where((chat) => chat.id == id).firstOrNull;

  AppUpdate get _online => switch (connection) {
    ConnectionStatus.online => AppUpdate.online,
    ConnectionStatus.offline => AppUpdate.offline,
    ConnectionStatus.wrongRelay => AppUpdate.wrongRelay,
  };

  void _onUpdate(AppUpdate update) {
    if (update == AppUpdate.unlinked) return onUnlinked?.call();
    // After reading the chats a browser is told anyway, and calls stay here.
    if (update case != AppUpdate.chats && != AppUpdate.call) {
      browser.tell(update);
    }
    switch (update) {
      case AppUpdate.chats:
        storageFailing = false;
        unawaited(reload());
        return;
      case AppUpdate.call:
        unawaited(_followCall());
        return;
      case AppUpdate.online:
        connection = ConnectionStatus.online;
      case AppUpdate.offline:
        connection = ConnectionStatus.offline;
        journal.note(Problem.relayUnreachable);
      case AppUpdate.wrongRelay:
        connection = ConnectionStatus.wrongRelay;
        journal.note(Problem.wrongRelay);
      case AppUpdate.notSaved:
        storageFailing = true;
        journal.note(Problem.storage);
      case AppUpdate.unlinked:
        return;
    }
    notifyListeners();
  }

  /// Reads the chats. Changes that arrive meanwhile cause one more reading.
  Future<void> reload() {
    _readAgain = true;
    // Also whoever asks while it is reading wants to find everything there.
    return _reading ??= _read();
  }

  Future<void> _read() async {
    try {
      while (_readAgain && !_disposed) {
        _readAgain = false;
        final first = chats == null;
        final read = await tacita.chats();
        if (_disposed) return;
        final requests = await tacita.requests();
        if (_disposed) return;
        final user = await tacita.user();
        if (_disposed) return;
        chats = read;
        this.requests = requests;
        this.user = user;
        notifyListeners();
        browser.tell(AppUpdate.chats);
        await _updateNotifications(read, first: first);
        await _notifyRequests(first: first);
      }
    } on Problem {
      storageFailing = true;
      if (!_disposed) notifyListeners();
    } finally {
      // At once, or a change that comes right now would be missed.
      _reading = null;
    }
  }

  /// The history changes too.
  Future<void> _followCall() async {
    await calls.update();
    if (!_disposed) await reload();
  }

  Future<void> markRead(String chat) async {
    try {
      await tacita.markRead(chat: chat);
    } on Problem {
      // Not reading again: the chat would try once more, and so on without end.
      return;
    }
    await reload();
  }

  /// Deletes a chat for good. The notification, if any, goes away on its own.
  Future<void> delete(String chat) async {
    await tacita.deleteChat(chat: chat);
    await reload();
  }

  /// Whether to ask if they want to receive messages while the app is closed. Once, and not
  /// before someone could write.
  bool get shouldAskBackground {
    final status = background;
    if (status == null || status.asked || status.on || !attended) return false;
    if (mustRegister) return false;
    return user == UserState.registered ||
        (chats?.isNotEmpty ?? false) ||
        requests.isNotEmpty;
  }

  Future<void> answerBackground({required bool wanted}) async {
    background = await system!.asked();
    if (!_disposed) notifyListeners();
    if (wanted) await setBackground(true);
  }

  Future<void> setBackground(bool on) async {
    final system = this.system!;
    background = on ? await system.turnOn() : await system.turnOff();
    notificationsRefused = on && !background!.allowed;
    if (!_disposed) notifyListeners();
    if (on && background!.on && !background!.battery) {
      await system.allowBattery();
    }
  }

  Future<void> _readBackground() async {
    final status = await system?.status();
    if (_disposed || status == null) return;
    background = status;
    if (status.allowed) notificationsRefused = false;
    notifyListeners();
  }

  /// One notification for each chat with news, unless the person is looking at the
  /// app. It goes away once the chat has been read or deleted.
  Future<void> _updateNotifications(
    List<ChatSummary> chats, {
    required bool first,
  }) async {
    final system = this.system;
    if (system == null) return;
    final left = {for (final chat in chats) chat.id};
    final deleted = _known.keys.where((id) => !left.contains(id)).toList();
    for (final id in deleted) {
      _known.remove(id);
      _knownRevised.remove(id);
      await system.cancel(id);
    }
    for (final chat in chats) {
      // Until it ends nobody knows whether it will be missed.
      if (calls.incoming && calls.info?.chat == chat.id) continue;
      final known = _known[chat.id];
      _known[chat.id] = chat.unread;
      final called = chat.mentioned && !_calledIn.contains(chat.id);
      chat.mentioned ? _calledIn.add(chat.id) : _calledIn.remove(chat.id);
      final revised = chat.revised?.count ?? 0;
      final knownRevised = _knownRevised[chat.id] ?? 0;
      _knownRevised[chat.id] = revised;
      if (chat.unread == 0 && revised > 0) {
        if (_present || revised <= knownRevised || chat.muted != null) continue;
        if (!await _mayNotify(system)) continue;
        await system.notify(
          chat: chat.id,
          name: chat.title,
          count: revised,
          news: News.edits,
          alert: !first,
        );
      } else if (chat.unread == 0) {
        // At the start there may be one left from the last time.
        if (known != 0 || knownRevised != 0) await system.cancel(chat.id);
      } else if (!_present && chat.unread > (known ?? 0)) {
        final missedCall = chat.last?.isMissedCall ?? false;
        // Calls ring in any case, and those missed are told.
        // Nor does someone who calls by name wait.
        if (chat.muted != null && !missedCall && !called) continue;
        if (!await _mayNotify(system)) continue;
        await system.notify(
          chat: chat.id,
          name: chat.title,
          count: chat.unread,
          news: missedCall ? News.missedCall : News.messages,
          // The first time these are old messages: show them again, silently.
          alert: !first,
        );
      }
    }
  }

  Future<bool> _mayNotify(System system) async {
    final status = background ?? await system.status();
    // On a computer the switch is about running without a window.
    return status.on || isDesktop;
  }

  /// One notification for all of them, whatever they say: it comes from strangers.
  Future<void> _notifyRequests({required bool first}) async {
    final system = this.system;
    if (system == null) return;
    final unseen = requests.where((request) => !request.seen).length;
    final known = _knownRequests;
    _knownRequests = unseen;
    if (unseen == 0) {
      if (known != 0) await system.cancel(requestsNotification);
    } else if (!_present && unseen > (known ?? 0)) {
      if (!await _mayNotify(system)) return;
      await system.notifyRequests(unseen, alert: !first);
    }
  }

  Future<void> markRequestsSeen() async {
    if (requests.every((request) => request.seen)) return;
    await _quietly(tacita.markRequestsSeen());
    await reload();
  }

  /// Whoever reads in a browser must not wait for this device to wake up.
  void _followBrowser() {
    notifyListeners();
    if (browser.linked == _browsing) return;
    _browsing = browser.linked;
    unawaited(_rest());
  }

  Future<void> _rest() =>
      _quietly(tacita.setIdle(idle: !_onScreen && !_browsing));

  Future<void> _setOnScreen(bool onScreen) async {
    _onScreen = onScreen;
    calls.setVisible(onScreen);
    await _rest();
    if (!onScreen || _disposed) return;
    await _quietly(tacita.refresh());
  }

  /// For what is tried again anyway.
  Future<void> _quietly(Future<void> action) async {
    try {
      await action;
    } on Problem {
      // The usual attempts go on in the background.
    }
  }

  @override
  void dispose() {
    _disposed = true;
    unawaited(_updates.cancel());
    unawaited(_events?.cancel());
    _lifecycle.dispose();
    calls.dispose();
    browser.dispose();
    gate.dispose();
    super.dispose();
  }
}

extension on AppLifecycleState? {
  /// Without a window the state is missing or detached.
  bool get isVisible =>
      this == AppLifecycleState.resumed || this == AppLifecycleState.inactive;

  /// On a computer a window can be visible, or covered, while its owner is busy with
  /// another one.
  bool get isAttended =>
      isDesktop ? this == AppLifecycleState.resumed : isVisible;
}

/// Gives the model to the screens below and rebuilds them when it changes.
class ModelScope extends InheritedNotifier<AppModel> {
  const ModelScope({required AppModel model, required super.child, super.key})
    : super(notifier: model);

  static AppModel of(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<ModelScope>()!.notifier!;

  /// Without rebuilding when it changes. For use outside of `build`.
  static AppModel read(BuildContext context) =>
      context.getInheritedWidgetOfExactType<ModelScope>()!.notifier!;
}

extension ChatTitle on ChatSummary {
  /// What to call the other side: as this person chose, or else as they introduce
  /// themselves. Empty if neither is known. A company is its domain, which is checked, and
  /// not the name it gives, which could be that of another.
  String get title => name.isNotEmpty
      ? name
      : company == null
      ? theirName
      : shortDomain(company!.domain);
}
