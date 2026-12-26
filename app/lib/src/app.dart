import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../l10n/strings.dart';
import 'model.dart';
import 'problem.dart';
import 'rust/api.dart';
import 'screens/chats.dart';
import 'theme.dart';

class TacitaApp extends StatefulWidget {
  const TacitaApp({required this.open, super.key});

  final Future<Tacita> Function() open;

  @override
  State<TacitaApp> createState() => _TacitaAppState();
}

class _TacitaAppState extends State<TacitaApp> {
  AppModel? _model;
  Object? _error;

  @override
  void initState() {
    super.initState();
    unawaited(_open());
  }

  Future<void> _open() async {
    setState(() => _error = null);
    try {
      final tacita = await widget.open();
      if (mounted) setState(() => _model = AppModel(tacita));
    } catch (error) {
      // Includes failures of the system's key store.
      final known = error is PlatformException ? Problem.locked : error;
      if (mounted) setState(() => _error = known);
    }
  }

  @override
  void dispose() {
    _model?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => MaterialApp(
    onGenerateTitle: (context) => Strings.of(context).appName,
    theme: lightTheme,
    darkTheme: darkTheme,
    debugShowCheckedModeBanner: false,
    localizationsDelegates: Strings.localizationsDelegates,
    supportedLocales: Strings.supportedLocales,
    // Above the navigator, so that every screen finds the model.
    builder: (context, child) => switch (_model) {
      final model? => ModelScope(model: model, child: child!),
      null => _Opening(error: _error, onRetry: _open),
    },
    home: const ChatsScreen(),
  );
}

class _Opening extends StatelessWidget {
  const _Opening({required this.error, required this.onRetry});

  final Object? error;
  final VoidCallback onRetry;

  @override
  Widget build(BuildContext context) {
    final error = this.error;
    final strings = Strings.of(context);
    return Scaffold(
      body: SafeArea(
        child: error == null
            ? const SizedBox.shrink()
            : Padding(
                padding: const EdgeInsets.all(24),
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
                      onPressed: onRetry,
                      child: Text(strings.retry),
                    ),
                  ],
                ),
              ),
      ),
    );
  }
}
