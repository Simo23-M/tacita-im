import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../l10n/strings.dart';
import 'journal.dart';
import 'layout.dart';
import 'model.dart';
import 'problem.dart';
import 'rust/api.dart';
import 'screens/call.dart';
import 'screens/chats.dart';
import 'screens/lock.dart';
import 'screens/notifications.dart';
import 'screens/report.dart';
import 'screens/requests.dart';
import 'screens/user.dart';
import 'system.dart';
import 'theme.dart';

class TacitaApp extends StatefulWidget {
  const TacitaApp({required this.open, this.erase, this.system, super.key});

  final Future<Tacita> Function() open;

  /// Deletes everything, before opening again.
  final Future<void> Function()? erase;
  final System? system;

  @override
  State<TacitaApp> createState() => _TacitaAppState();
}

class _TacitaAppState extends State<TacitaApp> with WidgetsBindingObserver {
  AppModel? _model;
  StreamSubscription<SystemEvent>? _events;
  Object? _error;
  bool _ready = false;
  bool _asking = false;
  final _navigator = GlobalKey<NavigatorState>();
  final _opened = OpenedChat();

  @override
  void initState() {
    super.initState();
    // Before the navigator, which is created later.
    WidgetsBinding.instance.addObserver(this);
    unawaited(_open());
  }

  /// The back button of a phone. A call covers the screens it would close.
  @override
  Future<bool> didPopRoute() async {
    final calls = _model?.calls;
    if (calls == null || !calls.shown) {
      if (!(_model?.gate.locked ?? false)) return false;
      // Nothing below can be seen, so nothing there must change.
      await SystemNavigator.pop();
      return true;
    }
    if (!calls.incoming) await calls.hide();
    return true;
  }

  Future<void> _open() async {
    setState(() => _error = null);
    try {
      final tacita = await widget.open();
      if (!mounted) return;
      // Perhaps the app was closed before it could finish.
      if (widget.erase != null && await tacita.isUnlinked()) {
        return await _erase(tacita);
      }
      if (!mounted) return;
      final model = AppModel(
        tacita,
        widget.system,
        onUnlinked: () => unawaited(_leave()),
      );
      _model = model;
      await model.gate.open();
      if (!mounted) return;
      model.addListener(_askBackground);
      setState(() => _ready = true);
      _events = widget.system?.events.listen((event) {
        if (event == SystemEvent.opened) unawaited(_openChat(model));
      });
      await model.reload();
      await _openChat(model);
    } catch (error, stack) {
      journal.note(error, stack);
      // Includes failures of the system's key store.
      final known = error is PlatformException ? Problem.locked : error;
      if (mounted) setState(() => _error = known);
    }
  }

  /// This device is no longer one of those of its owner: goes back to the beginning.
  Future<void> _leave() async {
    final model = _model;
    if (model == null || widget.erase == null) return;
    model.removeListener(_askBackground);
    _navigator.currentState?.popUntil((it) => it.isFirst);
    setState(() {
      _model = null;
      _ready = false;
    });
    unawaited(_events?.cancel());
    // Once the screens no longer use it.
    await WidgetsBinding.instance.endOfFrame;
    model.dispose();
    try {
      await _erase(model.tacita);
    } catch (error, stack) {
      journal.note(error, stack);
      if (mounted) setState(() => _error = error);
    }
  }

  Future<void> _erase(Tacita tacita) async {
    // Closes the database.
    tacita.dispose();
    await widget.erase!();
    if (!mounted) return;
    await _open();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      final context = _navigator.currentContext;
      if (context == null) return;
      unawaited(
        showDialog<void>(
          context: context,
          builder: (context) => AlertDialog(
            content: Text(Strings.of(context).deviceRemoved),
            actions: [
              TextButton(
                onPressed: () => Navigator.of(context).pop(),
                child: Text(Strings.of(context).done),
              ),
            ],
          ),
        ),
      );
    });
    WidgetsBinding.instance.ensureVisualUpdate();
  }

  /// Asks once whether to receive messages while the app is closed: without it nothing
  /// arrives, and nobody would know why.
  void _askBackground() {
    final model = _model;
    if (_asking || model == null || !model.shouldAskBackground) return;
    _asking = true;
    // The screens may be changing now.
    WidgetsBinding.instance.addPostFrameCallback((_) async {
      final context = _navigator.currentContext;
      if (context != null && model == _model && model.shouldAskBackground) {
        final wanted = await showDialog<bool>(
          context: context,
          builder: (_) => const BackgroundDialog(),
        );
        if (mounted) await model.answerBackground(wanted: wanted ?? false);
      }
      _asking = false;
    });
    WidgetsBinding.instance.ensureVisualUpdate();
  }

  /// Shows the chat whose notification was tapped, if any.
  Future<void> _openChat(AppModel model) async {
    final id = await widget.system?.takeOpened();
    if (!mounted || id == null || model.mustRegister) return;
    final requests = id == requestsNotification;
    if (!requests && model.chat(id) == null) return;
    // At the start the screens may not have been drawn yet.
    if (_navigator.currentState == null) {
      await WidgetsBinding.instance.endOfFrame;
    }
    final navigator = _navigator.currentState;
    requests
        ? navigator?.open(const RequestsScreen())
        : navigator?.openChat(id);
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    unawaited(_events?.cancel());
    _model?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => MaterialApp(
    onGenerateTitle: (context) => Strings.of(context).appName,
    navigatorKey: _navigator,
    navigatorObservers: [_opened],
    theme: lightTheme,
    darkTheme: darkTheme,
    debugShowCheckedModeBanner: false,
    localizationsDelegates: Strings.localizationsDelegates,
    supportedLocales: Strings.supportedLocales,
    // Above the navigator, so that every screen finds the model.
    builder: (context, child) => switch (_model) {
      final model? when _ready => ModelScope(
        model: model,
        child: CallLayer(
          child: LockLayer(
            child: AppLayout(
              navigator: _navigator,
              opened: _opened,
              child: child!,
            ),
          ),
        ),
      ),
      _ => _Opening(error: _error, system: widget.system, onRetry: _open),
    },
    home: const _Home(),
  );
}

/// The chats, once there is a user they belong to.
class _Home extends StatelessWidget {
  const _Home();

  @override
  Widget build(BuildContext context) => ModelScope.of(context).mustRegister
      ? const CreateUserScreen()
      : const ChatsScreen();
}

class _Opening extends StatefulWidget {
  const _Opening({
    required this.error,
    required this.system,
    required this.onRetry,
  });

  final Object? error;
  final System? system;
  final VoidCallback onRetry;

  @override
  State<_Opening> createState() => _OpeningState();
}

class _OpeningState extends State<_Opening> {
  bool _reporting = false;

  @override
  Widget build(BuildContext context) {
    final error = widget.error;
    final strings = Strings.of(context);
    if (_reporting) {
      // The app's own navigator comes only after the chats are open.
      return Navigator(
        onGenerateRoute: (_) => MaterialPageRoute<void>(
          builder: (_) => ReportScreen(
            system: widget.system,
            onClose: () => setState(() => _reporting = false),
          ),
        ),
      );
    }
    return Scaffold(
      body: SafeArea(
        child: error == null
            ? const SizedBox.shrink()
            : LayoutBuilder(
                builder: (context, constraints) => Padding(
                  padding: pageMargins(constraints),
                  child: Column(
                    mainAxisAlignment: MainAxisAlignment.center,
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        explain(error, strings),
                        style: Theme.of(context).textTheme.bodyLarge,
                      ),
                      const SizedBox(height: 24),
                      OutlinedButton(
                        onPressed: widget.onRetry,
                        child: Text(strings.retry),
                      ),
                      const SizedBox(height: 8),
                      TextButton(
                        onPressed: () => setState(() => _reporting = true),
                        child: Text(strings.report),
                      ),
                    ],
                  ),
                ),
              ),
      ),
    );
  }
}
