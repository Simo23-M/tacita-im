import 'dart:async';

import 'package:flutter/services.dart';
import 'package:intl/intl.dart';
import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../layout.dart';
import '../model.dart';
import '../rust/api.dart';
import '../system.dart';
import '../theme.dart';
import 'new_chat.dart';

/// Copies the chats to an encrypted file, or brings them back from one. See ADR 0045.
class BackupScreen extends StatelessWidget {
  const BackupScreen({super.key});

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final muted = TextStyle(color: Palette.of(context).muted);
    void open(Widget screen) => unawaited(
      Navigator.of(context)
          .push(MaterialPageRoute<void>(builder: (_) => screen)),
    );
    return Scaffold(
      appBar: AppBar(title: Text(strings.backup)),
      body: SafeArea(
        child: PageList(
          children: [
            Text(strings.backupBody),
            const SizedBox(height: 12),
            Text(strings.backupLimits, style: muted),
            const SizedBox(height: 32),
            FilledButton(
              onPressed: () => open(const _CreateScreen()),
              child: Text(strings.backupCreate),
            ),
            const SizedBox(height: 12),
            OutlinedButton(
              onPressed: () => open(const _RestoreScreen()),
              child: Text(strings.backupRestore),
            ),
          ],
        ),
      ),
    );
  }
}

class _CreateScreen extends StatefulWidget {
  const _CreateScreen();

  @override
  State<_CreateScreen> createState() => _CreateScreenState();
}

class _CreateScreenState extends State<_CreateScreen> with Submitting {
  bool _withFiles = true;
  bool _saved = false;

  /// On the screen and nowhere else.
  String? _key;
  System? _system;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _system = ModelScope.of(context).system;
  }

  @override
  void dispose() {
    unawaited(_system?.dropCopy());
    super.dispose();
  }

  Future<void> _create() => submit((model) async {
    final path = await model.system!.copyPath();
    _key = await model.tacita.backUp(path: path, withFiles: _withFiles);
  });

  Future<void> _save() => submit((model) async {
    final day = DateFormat('yyyy-MM-dd').format(DateTime.now());
    final saved = await model.system!.saveCopy('tacita-$day.backup');
    _saved = _saved || saved;
  });

  Future<void> _copy(String key, Strings strings) async {
    final messenger = ScaffoldMessenger.of(context);
    await Clipboard.setData(ClipboardData(text: key));
    messenger.showSnackBar(SnackBar(content: Text(strings.recoveryCopied)));
  }

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final muted = TextStyle(color: Palette.of(context).muted);
    return Scaffold(
      appBar: AppBar(title: Text(strings.backupCreate)),
      body: SafeArea(
        child: PageList(
          children: [
            if (_key case final key?) ...[
              Text(strings.backupWrite),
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
              if (_saved) ...[
                Semantics(liveRegion: true, child: Text(strings.backupSaved)),
                const SizedBox(height: 12),
                FilledButton(
                  onPressed: () => Navigator.of(context).pop(),
                  child: Text(strings.recoveryWritten),
                ),
              ] else
                FilledButton(
                  onPressed: busy ? null : _save,
                  child: Text(strings.backupSave),
                ),
            ] else ...[
              Text(strings.backupContains),
              const SizedBox(height: 12),
              SwitchListTile(
                contentPadding: EdgeInsets.zero,
                title: Text(strings.backupFiles),
                subtitle: Text(strings.backupFilesHelp, style: muted),
                value: _withFiles,
                onChanged: busy
                    ? null
                    : (on) => setState(() => _withFiles = on),
              ),
              const SizedBox(height: 24),
              FilledButton(
                onPressed: busy ? null : _create,
                child: Text(busy ? strings.backupWorking : strings.create),
              ),
            ],
            problemText,
          ],
        ),
      ),
    );
  }
}

class _RestoreScreen extends StatefulWidget {
  const _RestoreScreen();

  @override
  State<_RestoreScreen> createState() => _RestoreScreenState();
}

class _RestoreScreenState extends State<_RestoreScreen> with Submitting {
  final _key = TextEditingController();

  /// Where the chosen file is, once there is one.
  String? _path;
  Restored? _restored;
  System? _system;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _system = ModelScope.of(context).system;
  }

  @override
  void dispose() {
    unawaited(_system?.dropCopy());
    _key.dispose();
    super.dispose();
  }

  Future<void> _choose() => submit((model) async {
    final system = model.system!;
    final path = await system.copyPath();
    _path = null;
    if (await system.pickCopy()) _path = path;
  });

  Future<void> _restore() => submit((model) async {
    _restored = await model.tacita.restore(path: _path!, key: _key.text);
    _key.clear();
    await model.reload();
  });

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final muted = TextStyle(color: Palette.of(context).muted);
    return Scaffold(
      appBar: AppBar(title: Text(strings.backupRestore)),
      body: SafeArea(
        child: PageList(
          children: [
            if (_restored case final restored?) ...[
              Semantics(
                liveRegion: true,
                child: Text(
                  strings.backupRestored(restored.chats),
                  style: Theme.of(context).textTheme.headlineSmall,
                ),
              ),
              if (restored.present > 0) ...[
                const SizedBox(height: 12),
                Text(strings.backupPresent(restored.present)),
              ],
              const SizedBox(height: 32),
              FilledButton(
                onPressed: () =>
                    Navigator.of(context).popUntil((it) => it.isFirst),
                child: Text(strings.done),
              ),
            ] else ...[
              Text(strings.backupRestoreBody, style: muted),
              const SizedBox(height: 24),
              OutlinedButton(
                onPressed: busy ? null : _choose,
                child: Text(
                  _path == null ? strings.backupChoose : strings.backupChosen,
                ),
              ),
              const SizedBox(height: 24),
              Label(strings.backupKey),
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
                  onPressed: busy || _path == null || key.text.trim().isEmpty
                      ? null
                      : _restore,
                  child: Text(
                    busy ? strings.backupWorking : strings.backupRestore,
                  ),
                ),
              ),
            ],
            problemText,
          ],
        ),
      ),
    );
  }
}
