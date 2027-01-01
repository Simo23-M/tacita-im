import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../confirm.dart';
import '../layout.dart';
import '../model.dart';
import '../rust/api.dart';
import '../theme.dart';
import 'new_chat.dart';

/// Creates what gives a person their user back when every device is lost. See ADR 0042.
class RecoveryKeyScreen extends StatefulWidget {
  const RecoveryKeyScreen({this.offer = false, super.key});

  /// Whether nobody has asked for it, so there must be a way to say no.
  final bool offer;

  @override
  State<RecoveryKeyScreen> createState() => _RecoveryKeyScreenState();
}

class _RecoveryKeyScreenState extends State<RecoveryKeyScreen> with Submitting {
  RecoveryState? _state;

  /// On the screen and nowhere else.
  String? _key;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    unawaited(_load(ModelScope.of(context).tacita));
  }

  Future<void> _load(Tacita tacita) async {
    try {
      final state = await tacita.recovery();
      if (mounted) setState(() => _state = state);
    } on Problem {
      // The banner of the chats says that they cannot be read.
    }
  }

  Future<void> _create(Strings strings) async {
    if (_state == RecoveryState.ready) {
      final sure = await confirm(
        context,
        title: strings.recoveryAgain,
        body: strings.recoveryAgainBody,
        action: strings.recoveryAgain,
      );
      if (!sure || !mounted) return;
    }
    await submit((model) async {
      _key = await model.tacita.createRecoveryKey();
      // The profile behind this screen shows whether there is one.
      await model.reload();
    });
  }

  Future<void> _copy(String key, Strings strings) async {
    final messenger = ScaffoldMessenger.of(context);
    await Clipboard.setData(ClipboardData(text: key));
    messenger.showSnackBar(SnackBar(content: Text(strings.recoveryCopied)));
  }

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    return Scaffold(
      appBar: AppBar(title: Text(strings.recovery)),
      body: SafeArea(
        child: PageList(
          children: switch (_key) {
            final key? => _shown(key, strings),
            null => _explained(strings),
          },
        ),
      ),
    );
  }

  List<Widget> _explained(Strings strings) {
    final muted = TextStyle(color: Palette.of(context).muted);
    final again = _state == RecoveryState.ready;
    return [
      Text(strings.recoveryBody),
      const SizedBox(height: 12),
      Text(strings.recoveryLimits, style: muted),
      const SizedBox(height: 12),
      Text(strings.recoveryRisk, style: muted),
      if (again) ...[const SizedBox(height: 24), Text(strings.recoveryReady)],
      const SizedBox(height: 32),
      FilledButton(
        onPressed: busy || _state == null
            ? null
            : () => unawaited(_create(strings)),
        child: Text(
          busy
              ? strings.connecting
              : again
              ? strings.recoveryAgain
              : strings.recoveryCreate,
        ),
      ),
      if (widget.offer) ...[
        const SizedBox(height: 12),
        OutlinedButton(
          onPressed: busy ? null : () => Navigator.of(context).pop(),
          child: Text(strings.recoveryLater),
        ),
      ],
      problemText,
    ];
  }

  List<Widget> _shown(String key, Strings strings) => [
    Text(strings.recoveryWrite),
    const SizedBox(height: 24),
    Semantics(
      liveRegion: true,
      child: SelectableText(
        key,
        style: const TextStyle(
          fontFamily: 'monospace',
          fontSize: 22,
          height: 1.6,
        ),
      ),
    ),
    const SizedBox(height: 24),
    OutlinedButton(
      onPressed: () => unawaited(_copy(key, strings)),
      child: Text(strings.copy),
    ),
    const SizedBox(height: 12),
    FilledButton(
      onPressed: () => Navigator.of(context).pop(),
      child: Text(strings.recoveryWritten),
    ),
  ];
}

/// For whoever has lost their devices and has their recovery key.
class RecoverScreen extends StatefulWidget {
  const RecoverScreen({super.key});

  @override
  State<RecoverScreen> createState() => _RecoverScreenState();
}

class _RecoverScreenState extends State<RecoverScreen> with Submitting {
  final _key = TextEditingController();

  /// Who they are again.
  String? _nickname;

  @override
  void dispose() {
    _key.dispose();
    super.dispose();
  }

  Future<void> _recover() => submit((model) async {
    await model.tacita.recover(key: _key.text);
    _key.clear();
    _nickname = (await model.tacita.nickname()).name ?? '';
    await model.reload();
  });

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final muted = TextStyle(color: Palette.of(context).muted);
    return Scaffold(
      appBar: AppBar(title: Text(strings.recoverUser)),
      body: SafeArea(
        child: PageList(
          children: [
            if (_nickname case final nickname?) ...[
              Semantics(
                liveRegion: true,
                child: Text(
                  strings.recovered(nickname),
                  style: Theme.of(context).textTheme.headlineSmall,
                ),
              ),
              const SizedBox(height: 12),
              Text(strings.recoveredBody),
              const SizedBox(height: 32),
              FilledButton(
                onPressed: () =>
                    Navigator.of(context).popUntil((it) => it.isFirst),
                child: Text(strings.done),
              ),
            ] else ...[
              Text(strings.recoverBody),
              const SizedBox(height: 12),
              Text(strings.recoveryLimits, style: muted),
              const SizedBox(height: 24),
              Label(strings.recovery),
              TextField(
                controller: _key,
                autocorrect: false,
                enableSuggestions: false,
                enableIMEPersonalizedLearning: false,
                textCapitalization: TextCapitalization.characters,
                style: const TextStyle(fontFamily: 'monospace', fontSize: 18),
                minLines: 1,
                maxLines: 3,
                decoration: InputDecoration(helperText: strings.recoverHelp),
              ),
              const SizedBox(height: 24),
              ValueListenableBuilder(
                valueListenable: _key,
                builder: (context, key, _) => FilledButton(
                  onPressed: busy || key.text.trim().isEmpty ? null : _recover,
                  child: Text(busy ? strings.connecting : strings.recoverUser),
                ),
              ),
              problemText,
            ],
          ],
        ),
      ),
    );
  }
}
