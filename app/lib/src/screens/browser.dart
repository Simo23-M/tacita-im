import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../browser/link.dart';
import '../layout.dart';
import '../model.dart';
import '../problem.dart';
import '../rust/api.dart';
import '../system.dart';
import '../theme.dart';
import 'new_chat.dart';
import 'scan.dart';

/// Shows the chats of this device in a browser, or stops doing it. See ADR 0033.
class BrowserScreen extends StatefulWidget {
  const BrowserScreen({super.key});

  @override
  State<BrowserScreen> createState() => _BrowserScreenState();
}

class _BrowserScreenState extends State<BrowserScreen> with Submitting {
  final _code = TextEditingController();

  @override
  void dispose() {
    _code.dispose();
    super.dispose();
  }

  Future<void> _scan() async {
    final strings = Strings.of(context);
    final code = await Navigator.of(context).push(
      MaterialPageRoute<String>(
        builder: (_) => ScanScreen(
          hint: strings.browserScanHint,
          wrong: strings.browserScanWrong,
          read: _read,
        ),
      ),
    );
    if (code != null && mounted) await _link(code);
  }

  /// Any problem but this one is explained later.
  Future<String?> _read(Tacita tacita, String text) async {
    try {
      await tacita.readBrowserCode(text: text);
    } on Problem catch (problem) {
      if (problem == Problem.invalidInvite) return null;
    }
    return text;
  }

  Future<void> _link(String code) => submit((model) async {
    final String host;
    try {
      host = await model.tacita.readBrowserCode(text: code);
    } on Problem catch (problem) {
      if (problem != Problem.invalidInvite || !mounted) rethrow;
      this.problem = Strings.of(context).browserScanWrong;
      return;
    }
    if (!mounted || !await _confirm(host)) return;
    model.browser.link(code);
    _code.clear();
  });

  /// Someone could show their own page and ask to scan it.
  Future<bool> _confirm(String host) async {
    final strings = Strings.of(context);
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        title: Text(strings.browserConfirm),
        content: Text(strings.browserConfirmBody(host)),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(context).pop(false),
            child: Text(strings.cancel),
          ),
          TextButton(
            onPressed: () => Navigator.of(context).pop(true),
            child: Text(strings.browserLink),
          ),
        ],
      ),
    );
    return mounted && confirmed == true;
  }

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final model = ModelScope.of(context);
    final browser = model.browser;
    final muted = TextStyle(color: Palette.of(context).muted);
    final ended = switch (browser.ending) {
      BrowserNews.gone => strings.browserGone,
      BrowserNews.expired => strings.browserExpired,
      BrowserNews.failed when browser.problem == Problem.oldRelay =>
        strings.browserOldRelay,
      BrowserNews.failed => explain(
        browser.problem ?? Problem.relayUnreachable,
        strings,
      ),
      _ => null,
    };
    return Scaffold(
      appBar: AppBar(title: Text(strings.browser)),
      body: SafeArea(
        child: PageList(
          children: [
            if (browser.active) ...[
              Semantics(
                liveRegion: true,
                child: Text(switch (browser.status) {
                  BrowserStatus.linked => strings.browserLinked,
                  BrowserStatus.away => strings.browserAway,
                  _ => strings.browserMeeting,
                }, style: Theme.of(context).textTheme.titleMedium),
              ),
              const SizedBox(height: 12),
              Text(strings.browserLinkedBody, style: muted),
              if (!isDesktop && !(model.background?.on ?? true)) ...[
                const SizedBox(height: 12),
                Text(strings.browserSleeps),
              ],
              const SizedBox(height: 32),
              FilledButton(
                onPressed: browser.close,
                child: Text(strings.browserStop),
              ),
            ] else ...[
              if (ended != null) ...[
                Semantics(liveRegion: true, child: Text(ended)),
                const SizedBox(height: 24),
              ],
              Text(strings.browserBody, style: muted),
              const SizedBox(height: 12),
              Text(strings.browserRisk, style: muted),
              const SizedBox(height: 32),
              if (canScan) ...[
                FilledButton(
                  onPressed: busy ? null : () => unawaited(_scan()),
                  child: Text(strings.scan),
                ),
                const SizedBox(height: 32),
              ],
              TextField(
                controller: _code,
                decoration: InputDecoration(labelText: strings.browserCode),
                autocorrect: false,
                enableSuggestions: false,
              ),
              const SizedBox(height: 16),
              OutlinedButton(
                onPressed: busy ? null : () => unawaited(_link(_code.text)),
                child: Text(strings.browserLink),
              ),
            ],
            problemText,
          ],
        ),
      ),
    );
  }
}
