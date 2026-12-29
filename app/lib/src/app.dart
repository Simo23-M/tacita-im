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
import 'screens/notifications.dart';
import 'screens/report.dart';
import 'screens/requests.dart';
import 'system.dart';
import 'theme.dart';

class TacitaApp extends StatefulWidget {
  const TacitaApp({required this.open, this.system, super.key});

  final Future<Tacita> Function() open;
  final System? system;

  @override
  State<TacitaApp> createState() => _TacitaAppState();
}

class _TacitaAppState extends State<TacitaApp> with WidgetsBindingObserver {
  AppModel? _model;
  StreamSubscription<SystemEvent>? _events;
  Object? _error;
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
    if (calls == null || !calls.shown) return false;
    if (!calls.incoming) await calls.hide();
    return true;
  }

  Future<void> _open() async {
    setState(() => _error = null);
    try {
      final tacita = await widget.open();
      if (!mounted) return;
      final model = AppModel(tacita, widget.system);
      model.addListener(_askBackground);
      setState(() => _model = model);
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

  /// Asks once whether to receive messages while the app is closed: without it nothing
  /// arrives, and nobody would know why.
  void _askBackground() {
    if (_asking || !_model!.shouldAskBackground) return;
    _asking = true;
    // The screens may be changing now.
    WidgetsBinding.instance.addPostFrameCallback((_) async {
      final context = _navigator.currentContext;
      final model = _model!;
      if (context != null && model.shouldAskBackground) {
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
    if (!mounted || id == null) return;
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
      final model? => ModelScope(
        model: model,
        child: CallLayer(
          child: AppLayout(
            navigator: _navigator,
            opened: _opened,
            child: child!,
          ),
        ),
      ),
      null => _Opening(error: _error, system: widget.system, onRetry: _open),
    },
    home: const ChatsScreen(),
  );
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
