import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../layout.dart';
import '../model.dart';
import '../rust/api.dart';
import '../theme.dart';
import 'devices.dart';
import 'new_chat.dart';
import 'profile.dart';
import 'recovery.dart';
import 'relays.dart';
import 'search.dart';

/// The first thing anyone does: to exist for the others, on the global relay. The chats come
/// after it. See ADR 0041.
class CreateUserScreen extends StatefulWidget {
  const CreateUserScreen({super.key});

  @override
  State<CreateUserScreen> createState() => _CreateUserScreenState();
}

class _CreateUserScreenState extends State<CreateUserScreen> with Submitting {
  final _name = TextEditingController();
  final _nickname = TextEditingController();
  bool _loaded = false;
  Profile? _profile;

  /// Whether the global relay is one that this person has chosen.
  bool _chosen = false;

  /// Whether someone else has taken the nickname from before.
  String? _lost;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (_loaded) return;
    _loaded = true;
    unawaited(_load(ModelScope.of(context).tacita));
  }

  @override
  void dispose() {
    _name.dispose();
    _nickname.dispose();
    super.dispose();
  }

  /// Whoever has used Tacita from before has something of this already.
  Future<void> _load(Tacita tacita) async {
    try {
      final profile = await tacita.profile();
      final nickname = await tacita.nickname();
      final global = await tacita.globalRelay();
      if (!mounted) return;
      setState(() {
        _profile = profile;
        _chosen = !global.fixed;
        if (nickname.lost) _lost = nickname.name;
      });
      if (_name.text.isEmpty) _name.text = profile.name;
      if (_nickname.text.isEmpty && !nickname.lost) {
        _nickname.text = nickname.name ?? '';
      }
    } on Problem {
      // Only a convenience: the fields stay empty.
    }
  }

  Future<void> _changePicture(Future<void> Function(Tacita) change) =>
      submit((model) async {
        await change(model.tacita);
        _profile = await model.tacita.profile();
      });

  Future<void> _create() => submit((model) async {
    await model.tacita.setProfileName(name: _name.text);
    await model.tacita.takeNickname(name: _nickname.text, relay: '');
    if (!mounted) return;
    final navigator = Navigator.of(context);
    // The chats take the place of this screen, and before them comes what would save
    // their user.
    await model.reload();
    if (navigator.mounted) {
      navigator.open(const RecoveryKeyScreen(offer: true));
    }
  });

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final model = ModelScope.of(context);
    final muted = TextStyle(color: Palette.of(context).muted);
    return Scaffold(
      body: SafeArea(
        child: PageList(
          children: [
            const SizedBox(height: 16),
            Text(
              strings.userTitle,
              style: Theme.of(context).textTheme.headlineSmall,
            ),
            const SizedBox(height: 8),
            Text(strings.userBody, style: muted),
            if (_lost case final name?) ...[
              const SizedBox(height: 12),
              Text(strings.nicknameLost(name)),
            ],
            const SizedBox(height: 24),
            ListenableBuilder(
              listenable: _name,
              builder: (context, _) => PictureChoice(
                name: _name.text,
                picture: _profile?.picture,
                change: busy ? null : _changePicture,
              ),
            ),
            const SizedBox(height: 16),
            NameField(
              _name,
              label: strings.profileName,
              help: strings.profileNameHelp,
            ),
            const SizedBox(height: 16),
            NicknameField(
              _nickname,
              help: strings.nicknameHelp,
              action: TextInputAction.done,
              autofocus: false,
            ),
            const SizedBox(height: 24),
            Text(strings.userRisk, style: muted),
            const SizedBox(height: 24),
            ListenableBuilder(
              listenable: Listenable.merge([_name, _nickname]),
              builder: (context, _) {
                final ready = [
                  _name,
                  _nickname,
                ].every((field) => field.text.trim().isNotEmpty);
                return FilledButton(
                  onPressed: busy || !ready ? null : _create,
                  child: Text(busy ? strings.connecting : strings.userCreate),
                );
              },
            ),
            problemText,
            // Nobody should lose sight of their chats because a relay does not answer.
            if (problem != null && (model.chats?.isNotEmpty ?? false)) ...[
              const SizedBox(height: 12),
              OutlinedButton(
                onPressed: busy ? null : model.registerLater,
                child: Text(strings.userLater),
              ),
            ],
            const SizedBox(height: 24),
            for (final (label, screen) in [
              (strings.useAccount, const UseAccountScreen()),
              (strings.recoverUser, const RecoverScreen()),
              if (_chosen) (strings.globalOther, const GlobalRelayScreen()),
            ])
              TextButton(
                onPressed: busy
                    ? null
                    : () => unawaited(
                        Navigator.of(
                          context,
                        ).push(MaterialPageRoute<void>(builder: (_) => screen)),
                      ),
                child: Text(label),
              ),
          ],
        ),
      ),
    );
  }
}
