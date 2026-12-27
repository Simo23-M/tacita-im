import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../layout.dart';
import '../model.dart';
import '../problem.dart';
import '../rust/api.dart';
import '../system.dart';
import '../theme.dart';
import 'group.dart';
import 'scan.dart';

class NewChatScreen extends StatelessWidget {
  const NewChatScreen({super.key});

  @override
  Widget build(BuildContext context) => Scaffold(
    appBar: AppBar(title: Text(Strings.of(context).newChat)),
    body: const SafeArea(child: PageList(children: [NewChatOptions()])),
  );
}

/// The ways to start. For a chat between two people, only one creates the invite. For a
/// group there must be someone to invite.
class NewChatOptions extends StatelessWidget {
  const NewChatOptions({super.key});

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final chats = ModelScope.of(context).chats ?? const [];
    void open(Widget screen) => unawaited(
      Navigator.of(context)
          .push(MaterialPageRoute<void>(builder: (_) => screen)),
    );
    return Column(
      mainAxisSize: MainAxisSize.min,
      children: [
        FilledButton(
          onPressed: () => open(const InviteScreen()),
          child: Text(strings.createInvite),
        ),
        const SizedBox(height: 12),
        OutlinedButton(
          onPressed: () => open(const AcceptScreen()),
          child: Text(strings.haveInvite),
        ),
        if (chats.any(canBeInvited)) ...[
          const SizedBox(height: 12),
          OutlinedButton(
            onPressed: () => open(const NewGroupScreen()),
            child: Text(strings.newGroup),
          ),
        ],
      ],
    );
  }
}

/// Runs one action at a time and shows what went wrong.
mixin Submitting<T extends StatefulWidget> on State<T> {
  bool busy = false;
  String? problem;

  Future<void> submit(Future<void> Function(AppModel model) action) async {
    if (busy) return;
    final model = ModelScope.of(context);
    setState(() {
      busy = true;
      problem = null;
    });
    try {
      await action(model);
    } catch (error) {
      if (mounted) problem = explain(error, Strings.of(context));
    } finally {
      if (mounted) setState(() => busy = false);
    }
  }

  /// Fills a field with what was used last.
  Future<void> propose(
    Future<String?> Function() read,
    TextEditingController field,
  ) async {
    try {
      final last = await read();
      if (mounted && last != null && field.text.isEmpty) field.text = last;
    } catch (_) {
      // Only a convenience: the field stays empty.
    }
  }

  /// Leaves the list of chats behind the new one.
  void showChat(String id) {
    if (mounted) Navigator.of(context).openChat(id);
  }

  Widget get problemText => problem == null
      ? const SizedBox.shrink()
      : Padding(
          padding: const EdgeInsets.only(top: 16),
          child: Semantics(
            liveRegion: true,
            child: Text(
              problem!,
              style: TextStyle(color: Theme.of(context).colorScheme.error),
            ),
          ),
        );
}

class InviteScreen extends StatefulWidget {
  const InviteScreen({super.key});

  @override
  State<InviteScreen> createState() => _InviteScreenState();
}

class _InviteScreenState extends State<InviteScreen> with Submitting {
  final _contact = TextEditingController();
  final _name = TextEditingController();
  final _relay = TextEditingController();
  bool _proposed = false;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (_proposed) return;
    _proposed = true;
    final model = ModelScope.of(context);
    unawaited(propose(model.tacita.lastName, _name));
    unawaited(propose(model.tacita.lastRelay, _relay));
  }

  @override
  void dispose() {
    _contact.dispose();
    _name.dispose();
    _relay.dispose();
    super.dispose();
  }

  Future<void> _pick(System system) async {
    final name = await system.pickContact();
    if (mounted && name != null) _contact.text = name;
  }

  Future<void> _create() => submit((model) async {
    final chat = await model.tacita.invite(
      name: _contact.text,
      yourName: _name.text,
      relay: _relay.text,
    );
    await model.reload();
    showChat(chat);
  });

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final system = ModelScope.of(context).system;
    return Scaffold(
      appBar: AppBar(title: Text(strings.createInvite)),
      body: SafeArea(
        child: PageList(
          children: [
            NameField(
              _contact,
              label: strings.inviteeLabel,
              help: strings.inviteeHelp,
              autofocus: isDesktop,
              button: system != null && system.hasContacts
                  ? IconButton(
                      tooltip: strings.pickContact,
                      icon: const Icon(Icons.contacts_outlined),
                      onPressed: () => unawaited(_pick(system)),
                    )
                  : null,
            ),
            const SizedBox(height: 24),
            NameField.yours(_name, strings),
            const SizedBox(height: 24),
            RelayField(_relay),
            const SizedBox(height: 32),
            FilledButton(
              onPressed: busy ? null : _create,
              child: Text(busy ? strings.connecting : strings.create),
            ),
            problemText,
          ],
        ),
      ),
    );
  }
}

class AcceptScreen extends StatefulWidget {
  const AcceptScreen({super.key});

  @override
  State<AcceptScreen> createState() => _AcceptScreenState();
}

class _AcceptScreenState extends State<AcceptScreen> with Submitting {
  final _name = TextEditingController();
  final _invite = TextEditingController();
  final _contact = TextEditingController();
  final _message = TextEditingController();
  bool _proposed = false;

  /// Set once the invite, or the public id, has been read. Going on shows this device's
  /// IP address to that host, so people decide first (ADR 0007).
  CodeInfo? _code;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (_proposed) return;
    _proposed = true;
    unawaited(propose(ModelScope.of(context).tacita.lastName, _name));
  }

  @override
  void dispose() {
    _name.dispose();
    _invite.dispose();
    _contact.dispose();
    _message.dispose();
    super.dispose();
  }

  Future<void> _scan() async {
    final strings = Strings.of(context);
    final invite = await Navigator.of(context).push(
      MaterialPageRoute<String>(
        builder: (_) => ScanScreen(
          hint: strings.scanHint,
          wrong: strings.scanNotInvite,
          read: _inviteIn,
        ),
      ),
    );
    if (invite == null || !mounted) return;
    _invite.text = invite;
    await _read();
  }

  static Future<String?> _inviteIn(Tacita tacita, String text) async {
    try {
      await tacita.readCode(text: text);
      return text;
    } on Problem {
      return null;
    }
  }

  Future<void> _read() => submit((model) async {
    final code = await model.tacita.readCode(text: _invite.text);
    if (mounted) setState(() => _code = code);
  });

  Future<void> _accept() => submit((model) async {
    final chat = await model.tacita.accept(
      yourName: _name.text,
      invite: _invite.text,
    );
    await model.reload();
    showChat(chat);
  });

  Future<void> _ask() => submit((model) async {
    final chat = await model.tacita.request(
      code: _invite.text,
      name: _contact.text,
      yourName: _name.text,
      text: _message.text.trim(),
    );
    await model.reload();
    showChat(chat);
  });

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final code = _code;
    final public = code?.public ?? false;
    return Scaffold(
      appBar: AppBar(title: Text(strings.haveInvite)),
      body: SafeArea(
        child: PageList(
          children: [
            NameField.yours(_name, strings, autofocus: isDesktop),
            const SizedBox(height: 24),
            Label(strings.inviteLabel),
            if (defaultTargetPlatform == TargetPlatform.android) ...[
              OutlinedButton(
                onPressed: busy ? null : _scan,
                child: Text(strings.scan),
              ),
              const SizedBox(height: 12),
            ],
            TextField(
              controller: _invite,
              enabled: !busy,
              autocorrect: false,
              enableSuggestions: false,
              enableIMEPersonalizedLearning: false,
              keyboardType: TextInputType.multiline,
              minLines: 3,
              maxLines: 6,
              style: const TextStyle(fontFamily: 'monospace', fontSize: 14),
              decoration: InputDecoration(hintText: strings.inviteHint),
              onChanged: (_) => setState(() => _code = null),
            ),
            if (code != null) ...[
              const SizedBox(height: 24),
              Text(
                code.host,
                style: const TextStyle(fontWeight: FontWeight.w600),
              ),
              const SizedBox(height: 4),
              Text(
                strings.relayNotice,
                style: TextStyle(color: Palette.of(context).muted),
              ),
            ],
            if (public) ...[
              const SizedBox(height: 24),
              NameField(
                _contact,
                label: strings.nameLabel,
                help: strings.nameHelp,
              ),
              const SizedBox(height: 24),
              Label(strings.firstMessageLabel),
              TextField(
                controller: _message,
                enableIMEPersonalizedLearning: false,
                textCapitalization: TextCapitalization.sentences,
                keyboardType: TextInputType.multiline,
                minLines: 2,
                maxLines: 6,
                decoration: InputDecoration(helperText: strings.requestHelp),
              ),
            ],
            const SizedBox(height: 32),
            ValueListenableBuilder(
              valueListenable: _message,
              builder: (context, message, _) => FilledButton(
                onPressed: busy || (public && message.text.trim().isEmpty)
                    ? null
                    : code == null
                    ? _read
                    : public
                    ? _ask
                    : _accept,
                child: Text(
                  busy
                      ? strings.connecting
                      : code == null
                      ? strings.next
                      : public
                      ? strings.send
                      : strings.accept,
                ),
              ),
            ),
            problemText,
          ],
        ),
      ),
    );
  }
}

class NameField extends StatelessWidget {
  const NameField(
    this.controller, {
    required this.label,
    required this.help,
    this.autofocus = false,
    this.button,
    super.key,
  });

  NameField.yours(
    TextEditingController controller,
    Strings strings, {
    bool autofocus = false,
    String? help,
    Key? key,
  }) : this(
         controller,
         key: key,
         label: strings.yourNameLabel,
         help: help ?? strings.yourNameHelp,
         autofocus: autofocus,
       );

  final TextEditingController controller;
  final String label;
  final String help;
  final bool autofocus;
  final Widget? button;

  @override
  Widget build(BuildContext context) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Label(label),
        TextField(
          controller: controller,
          autofocus: autofocus,
          maxLength: 60,
          enableIMEPersonalizedLearning: false,
          textCapitalization: TextCapitalization.words,
          textInputAction: TextInputAction.next,
          decoration: InputDecoration(
            helperText: help,
            suffixIcon: button,
            counterText: '',
          ),
        ),
      ],
    );
  }
}

class RelayField extends StatelessWidget {
  const RelayField(this.controller, {super.key});

  final TextEditingController controller;

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Label(strings.relayLabel),
        TextField(
          controller: controller,
          autocorrect: false,
          enableSuggestions: false,
          enableIMEPersonalizedLearning: false,
          keyboardType: TextInputType.multiline,
          minLines: 2,
          maxLines: 4,
          style: const TextStyle(fontFamily: 'monospace', fontSize: 14),
          decoration: InputDecoration(helperText: strings.relayHelp),
        ),
      ],
    );
  }
}

class Label extends StatelessWidget {
  const Label(this.text, {super.key});

  final String text;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.only(bottom: 8),
    child: Text(text, style: const TextStyle(fontWeight: FontWeight.w600)),
  );
}
