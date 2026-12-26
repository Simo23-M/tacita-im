import 'dart:async';

import 'package:flutter/widgets.dart';

import 'rust/api.dart';

enum ConnectionStatus { online, offline, wrongRelay }

/// What the screens show, read again whenever the core reports a change. The
/// database is the only source: nothing here is kept in two places.
class AppModel extends ChangeNotifier {
  AppModel(this.tacita) {
    _updates = tacita.updates().listen(_onUpdate);
    _lifecycle = AppLifecycleListener(onResume: () => unawaited(_refresh()));
  }

  final Tacita tacita;
  late final StreamSubscription<AppUpdate> _updates;
  late final AppLifecycleListener _lifecycle;

  /// Null until read for the first time.
  List<ChatSummary>? chats;
  ConnectionStatus connection = ConnectionStatus.online;

  /// The device cannot save new messages, or read the ones it has.
  bool storageFailing = false;

  bool _reading = false;
  bool _readAgain = false;
  bool _disposed = false;

  ChatSummary? chat(String id) =>
      chats?.where((chat) => chat.id == id).firstOrNull;

  void _onUpdate(AppUpdate update) {
    switch (update) {
      case AppUpdate.chats:
        storageFailing = false;
        unawaited(reload());
        return;
      case AppUpdate.online:
        connection = ConnectionStatus.online;
      case AppUpdate.offline:
        connection = ConnectionStatus.offline;
      case AppUpdate.wrongRelay:
        connection = ConnectionStatus.wrongRelay;
      case AppUpdate.notSaved:
        storageFailing = true;
    }
    notifyListeners();
  }

  /// Reads the chats. Changes that arrive meanwhile cause one more reading.
  Future<void> reload() async {
    _readAgain = true;
    if (_reading) return;
    _reading = true;
    try {
      while (_readAgain && !_disposed) {
        _readAgain = false;
        chats = await tacita.chats();
        if (!_disposed) notifyListeners();
      }
    } on Problem {
      storageFailing = true;
      if (!_disposed) notifyListeners();
    } finally {
      _reading = false;
    }
  }

  Future<void> _refresh() async {
    try {
      await tacita.refresh();
    } on Problem {
      // The usual attempts go on in the background.
    }
  }

  @override
  void dispose() {
    _disposed = true;
    unawaited(_updates.cancel());
    _lifecycle.dispose();
    super.dispose();
  }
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
