import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../app.dart';
import '../layout.dart';
import '../qr_view.dart';
import '../rust/api.dart';
import '../system.dart';
import '../theme.dart';
import 'page_link.dart';

/// The app in a browser: first the code for the device to read, and then the same app as
/// everywhere else, on the chats of that device.
class PageApp extends StatefulWidget {
  const PageApp({required this.start, this.system, super.key});

  /// Each link has its own code.
  final PageLink Function() start;
  final System? system;

  @override
  State<PageApp> createState() => _PageAppState();
}

class _PageAppState extends State<PageApp> {
  late PageLink _link = widget.start();

  @override
  void dispose() {
    _link.dispose();
    super.dispose();
  }

  void _restart() {
    final old = _link;
    setState(() => _link = widget.start());
    old.dispose();
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: _link,
    builder: (context, _) => _link.status == PageStatus.open
        // Nothing of the last chats must remain in the next.
        ? TacitaApp(
            key: ObjectKey(_link),
            open: () async => _link.tacita,
            system: widget.system,
          )
        : MaterialApp(
            onGenerateTitle: (context) => Strings.of(context).appName,
            theme: lightTheme,
            darkTheme: darkTheme,
            debugShowCheckedModeBanner: false,
            localizationsDelegates: Strings.localizationsDelegates,
            supportedLocales: Strings.supportedLocales,
            home: _Outside(_link, onRestart: _restart),
          ),
  );
}

/// Before the chats, and after.
class _Outside extends StatefulWidget {
  const _Outside(this.link, {required this.onRestart});

  final PageLink link;
  final VoidCallback onRestart;

  @override
  State<_Outside> createState() => _OutsideState();
}

class _OutsideState extends State<_Outside> {
  bool _copied = false;

  Future<void> _copy(String code) async {
    await Clipboard.setData(ClipboardData(text: code));
    if (mounted) setState(() => _copied = true);
  }

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final muted = TextStyle(color: Palette.of(context).muted);
    final title = Theme.of(context).textTheme.headlineSmall;
    final again = FilledButton(
      onPressed: widget.onRestart,
      child: Text(strings.pageAgain),
    );
    return Scaffold(
      body: SafeArea(
        child: PageList(
          children: switch (widget.link.status) {
            PageStatus.starting || PageStatus.open => const [],
            PageStatus.unreachable => [
              const SizedBox(height: 48),
              Text(strings.pageUnreachable, style: title),
            ],
            PageStatus.waiting => _code(widget.link.channel!, strings, muted),
            PageStatus.ended => [
              const SizedBox(height: 48),
              Text(strings.pageEnded, style: title),
              const SizedBox(height: 8),
              Text(strings.pageEndedBody, style: muted),
              const SizedBox(height: 32),
              again,
            ],
            PageStatus.otherVersion => [
              const SizedBox(height: 48),
              Text(strings.pageOtherVersion),
              const SizedBox(height: 32),
              again,
            ],
          },
        ),
      ),
    );
  }

  List<Widget> _code(Channel channel, Strings strings, TextStyle muted) {
    final (size, squares) = channel.squares;
    return [
      const SizedBox(height: 24),
      Text(strings.pageTitle, style: Theme.of(context).textTheme.headlineSmall),
      const SizedBox(height: 16),
      Text(strings.pageSteps, style: const TextStyle(height: 1.6)),
      const SizedBox(height: 24),
      Center(
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 320),
          child: ClipRRect(
            borderRadius: BorderRadius.circular(12),
            child: QrView(
              QrCode(size: size, border: 4, squares: squares),
              label: strings.pageCode,
            ),
          ),
        ),
      ),
      const SizedBox(height: 16),
      Center(
        child: TextButton(
          onPressed: () => unawaited(_copy(channel.code)),
          child: Text(_copied ? strings.pageCopied : strings.pageCopy),
        ),
      ),
      const SizedBox(height: 16),
      Text(strings.pageNote, style: muted),
    ];
  }
}
