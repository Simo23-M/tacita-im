import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../browser/remote.dart';
import '../confirm.dart';
import '../layout.dart';
import '../model.dart';
import '../rust/api.dart';
import '../theme.dart';
import 'new_chat.dart';
import 'relays.dart';
import 'search.dart';

/// The name by which others can find this person, if they want. See ADR 0040.
class NicknameScreen extends StatefulWidget {
  const NicknameScreen({super.key});

  @override
  State<NicknameScreen> createState() => _NicknameScreenState();
}

class _NicknameScreenState extends State<NicknameScreen> with Submitting {
  final _name = TextEditingController();
  final _relay = TextEditingController();
  NicknameInfo? _info;

  /// Whether to choose another, instead of the one there is.
  bool _changing = false;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    // Again at every change: another device of this person may have made one.
    unawaited(_load(ModelScope.of(context)));
  }

  @override
  void dispose() {
    _name.dispose();
    _relay.dispose();
    super.dispose();
  }

  Future<void> _load(AppModel model) async {
    try {
      final info = await model.tacita.nickname();
      if (mounted) setState(() => _info = info);
    } on Problem {
      // The banner of the chats says that they cannot be read.
    }
  }

  /// The profile behind this screen shows it too.
  Future<void> _refresh(AppModel model) async {
    await _load(model);
    await model.reload();
  }

  Future<void> _take() => submit((model) async {
    await model.tacita.takeNickname(name: _name.text, relay: _relay.text);
    _changing = false;
    _name.clear();
    await _refresh(model);
  });

  Future<void> _receive() => submit((model) async {
    await model.tacita.receiveNicknameHere();
    await _refresh(model);
  });

  Future<void> _drop(Strings strings) async {
    final action = _global ? strings.userDelete : strings.nicknameDrop;
    final sure = await confirm(
      context,
      title: action,
      body: _global ? strings.userDeleteBody : strings.nicknameChangeBody,
      action: action,
    );
    if (!sure || !mounted) return;
    await submit((model) async {
      await model.tacita.dropNickname();
      await _refresh(model);
      // Behind there is now the screen that creates another.
      if (mounted && model.mustRegister) {
        Navigator.of(context).popUntil((it) => it.isFirst);
      }
    });
  }

  /// Whether it is on the global relay, where it makes this person a user.
  bool get _global => ModelScope.of(context).user != UserState.unneeded;

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final info = _info;
    return Scaffold(
      appBar: AppBar(title: Text(strings.nickname)),
      body: SafeArea(
        child: PageList(
          children: [
            ...switch (info) {
              null => const [],
              NicknameInfo(:final name?, lost: false) when !_changing => _shown(
                name,
                info,
                strings,
              ),
              _ => _choice(info, strings),
            },
            problemText,
          ],
        ),
      ),
    );
  }

  List<Widget> _shown(String name, NicknameInfo info, Strings strings) {
    final muted = TextStyle(color: Palette.of(context).muted);
    return [
      SelectableText('@$name', style: const TextStyle(fontSize: 28)),
      const SizedBox(height: 4),
      Text(info.host ?? '', style: muted),
      const SizedBox(height: 16),
      Text(_global ? strings.nicknameUser : strings.nicknameBody, style: muted),
      if (!info.here) ...[
        const SizedBox(height: 16),
        Text(strings.nicknameElsewhere),
        const SizedBox(height: 12),
        OutlinedButton(
          onPressed: busy ? null : _receive,
          child: Text(busy ? strings.connecting : strings.nicknameHere),
        ),
      ],
      const SizedBox(height: 40),
      OutlinedButton(
        onPressed: busy ? null : () => setState(() => _changing = true),
        child: Text(strings.nicknameChange),
      ),
      // In a browser there would be nothing left to show.
      if (!_global || ModelScope.of(context).tacita is! RemoteTacita) ...[
        const SizedBox(height: 12),
        OutlinedButton(
          onPressed: busy ? null : () => unawaited(_drop(strings)),
          style: OutlinedButton.styleFrom(
            foregroundColor: Theme.of(context).colorScheme.error,
          ),
          child: Text(_global ? strings.userDelete : strings.nicknameDrop),
        ),
      ],
    ];
  }

  List<Widget> _choice(NicknameInfo info, Strings strings) {
    final muted = TextStyle(color: Palette.of(context).muted);
    return [
      if (info case NicknameInfo(:final name?, lost: true)) ...[
        Text(strings.nicknameLost(name)),
        const SizedBox(height: 16),
      ],
      Text(_global ? strings.nicknameUser : strings.nicknameBody, style: muted),
      const SizedBox(height: 12),
      Text(_global ? strings.userRisk : strings.nicknameRisk, style: muted),
      if (_changing) ...[
        const SizedBox(height: 12),
        Text(strings.nicknameChangeBody, style: muted),
      ],
      const SizedBox(height: 24),
      NicknameField(
        _name,
        help: strings.nicknameHelp,
        action: TextInputAction.done,
      ),
      if (!_global) ...[
        const SizedBox(height: 24),
        if (info.host case final host?)
          Text(strings.nicknameWhere(host), style: muted)
        else
          RelayField(_relay),
      ],
      const SizedBox(height: 32),
      ValueListenableBuilder(
        valueListenable: _name,
        builder: (context, name, _) => FilledButton(
          onPressed: busy || name.text.trim().isEmpty ? null : _take,
          child: Text(busy ? strings.connecting : strings.nicknameTake),
        ),
      ),
      if (_changing) ...[
        const SizedBox(height: 12),
        OutlinedButton(
          onPressed: busy ? null : () => setState(() => _changing = false),
          child: Text(strings.cancel),
        ),
      ],
    ];
  }
}
