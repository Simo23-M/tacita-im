import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../avatar.dart';
import '../found.dart';
import '../layout.dart';
import '../model.dart';
import '../problem.dart';
import '../rust/api.dart';
import '../system.dart';
import '../theme.dart';
import 'chats.dart';
import 'find.dart';
import 'new_chat.dart';
import 'relays.dart';

/// Above the chats. It only opens [SearchScreen].
class SearchBarButton extends StatelessWidget {
  const SearchBarButton({required this.onTap, super.key});

  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final palette = Palette.of(context);
    final text = Strings.of(context).search;
    return Padding(
      padding: const EdgeInsets.fromLTRB(16, 4, 16, 8),
      child: Semantics(
        button: true,
        label: text,
        excludeSemantics: true,
        child: Material(
          color: palette.received,
          borderRadius: BorderRadius.circular(24),
          child: InkWell(
            borderRadius: BorderRadius.circular(24),
            onTap: onTap,
            child: Padding(
              padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 13),
              child: Row(
                children: [
                  Icon(Icons.search, size: 20, color: palette.muted),
                  const SizedBox(width: 12),
                  Expanded(
                    child: Text(
                      text,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: TextStyle(color: palette.muted),
                    ),
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// Finds chats and messages, which nobody else knows, and people by their nickname, on the
/// relays that this device knows. See ADR 0040.
///
/// Relays learn which nickname one looks for, so they are asked only with a button of its own:
/// what is written here is most often about the messages.
class SearchScreen extends StatefulWidget {
  const SearchScreen({super.key});

  @override
  State<SearchScreen> createState() => _SearchScreenState();
}

class _SearchScreenState extends State<SearchScreen> with Submitting {
  final _text = TextEditingController();
  SearchResult? _result;

  /// Whether there is somewhere to search. Not known at the beginning.
  bool? _somewhere;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    unawaited(_look(ModelScope.of(context).tacita));
  }

  @override
  void dispose() {
    _text.dispose();
    super.dispose();
  }

  Future<void> _look(Tacita tacita) async {
    try {
      final relays = await tacita.relays();
      if (mounted) setState(() => _somewhere = relays.isNotEmpty);
    } on Problem {
      // The banner of the chats says that they cannot be read.
    }
  }

  Future<void> _search() => submit((model) async {
    final name = _text.text.trim();
    final result = await model.tacita.search(name: name);
    // Something else may have been written in the meantime.
    if (name == _text.text.trim()) _result = result;
  });

  Future<void> _addRelay() async {
    await Navigator.of(context)
        .push(MaterialPageRoute<void>(builder: (_) => const RelaysScreen()));
    if (mounted) await _look(ModelScope.read(context).tacita);
  }

  /// Whether all the nicknames are on the global relay.
  bool get _everyone => ModelScope.of(context).user != UserState.unneeded;

  @override
  void initState() {
    super.initState();
    _text.addListener(() {
      if (_result != null || problem != null) {
        setState(() => _result = problem = null);
      }
    });
  }

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    return Scaffold(
      appBar: AppBar(title: Text(strings.search)),
      body: SafeArea(
        child: PageList(
          children: [
            FindField(_text),
            const SizedBox(height: 16),
            ValueListenableBuilder(
              valueListenable: _text,
              builder: (context, text, _) => Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  _FoundChats(text.text.trim().toLowerCase()),
                  ..._people(text.text.trim(), strings),
                ],
              ),
            ),
            FoundMessages(_text),
          ],
        ),
      ),
    );
  }

  /// What concerns nicknames, if this can be one.
  List<Widget> _people(String text, Strings strings) {
    final muted = TextStyle(color: Palette.of(context).muted);
    if (text.isEmpty || text.contains(RegExp(r'\s'))) return const [];
    return [
      if (_somewhere == false) ...[
        Text(strings.searchNoRelays, style: muted),
        TextButton(
          onPressed: () => unawaited(_addRelay()),
          child: Text(strings.relays),
        ),
      ] else if (_result case final result?)
        ..._results(result, strings)
      else ...[
        OutlinedButton.icon(
          icon: const Icon(Icons.person_search_outlined),
          label: Text(
            busy ? strings.connecting : strings.searchNickname(_bare(text)),
          ),
          onPressed: busy ? null : () => unawaited(_search()),
        ),
        const SizedBox(height: 8),
        Text(
          _everyone ? strings.searchEveryone : strings.searchBody,
          style: muted,
        ),
      ],
      problemText,
      const SizedBox(height: 24),
    ];
  }

  String _bare(String text) => text.startsWith('@') ? text.substring(1) : text;

  List<Widget> _results(SearchResult result, Strings strings) {
    final muted = TextStyle(color: Palette.of(context).muted);
    return [
      for (final person in result.found)
        ListTile(
          contentPadding: EdgeInsets.zero,
          title: Text('@${result.name}'),
          subtitle: Text(person.host, style: muted),
          trailing: _action(result.name, person, strings),
        ),
      if (result.found.isEmpty && result.silent.isEmpty)
        Semantics(
          liveRegion: true,
          child: Text(
            _everyone
                ? strings.searchNobodyThere(result.name)
                : strings.searchNobody(result.name),
          ),
        ),
      if (result.found.any((person) => !person.own)) ...[
        const SizedBox(height: 8),
        Text(strings.searchTrust, style: muted),
      ],
      if (result.silent.isNotEmpty) const SizedBox(height: 16),
      for (final relay in result.silent)
        Text(
          strings.searchSilent(relay.host, explain(relay.problem, strings)),
          style: muted,
        ),
    ];
  }

  Widget _action(String name, FoundPerson person, Strings strings) {
    final navigator = Navigator.of(context);
    return switch (person) {
      FoundPerson(own: true) => Text(strings.searchYou),
      FoundPerson(:final chat?) => TextButton(
        onPressed: () => showChat(chat),
        child: Text(strings.searchOpen),
      ),
      _ => TextButton(
        onPressed: () => unawaited(
          navigator.push(
            MaterialPageRoute<void>(builder: (_) => WriteScreen(name, person)),
          ),
        ),
        child: Text(strings.searchWrite),
      ),
    };
  }
}

/// The chats with a name that contains a text.
class _FoundChats extends StatelessWidget {
  const _FoundChats(this.text);

  /// In small letters.
  final String text;

  @override
  Widget build(BuildContext context) {
    if (text.isEmpty) return const SizedBox.shrink();
    final strings = Strings.of(context);
    final model = ModelScope.of(context);
    final found = [
      for (final chat in model.chats ?? const <ChatSummary>[])
        if ([
          chat.title,
          chat.theirName,
        ].any((name) => name.toLowerCase().contains(text)))
          chat,
    ];
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        for (final chat in found)
          ListTile(
            contentPadding: EdgeInsets.zero,
            leading: Avatar.of(chat, model.tacita),
            title: Text(chatName(chat, strings)),
            onTap: () => Navigator.of(context).openChat(chat.id),
          ),
        if (found.isNotEmpty) const SizedBox(height: 16),
      ],
    );
  }
}

/// The first message to someone found by their nickname.
class WriteScreen extends StatefulWidget {
  const WriteScreen(this.nickname, this.person, {super.key});

  final String nickname;
  final FoundPerson person;

  @override
  State<WriteScreen> createState() => _WriteScreenState();
}

class _WriteScreenState extends State<WriteScreen> with Submitting {
  late final _contact = TextEditingController(text: widget.nickname);
  final _name = TextEditingController();
  final _message = TextEditingController();
  bool _proposed = false;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (_proposed) return;
    _proposed = true;
    unawaited(proposeName(ModelScope.of(context).tacita, _name));
  }

  @override
  void dispose() {
    _contact.dispose();
    _name.dispose();
    _message.dispose();
    super.dispose();
  }

  Future<void> _send() => submit((model) async {
    final chat = await model.tacita.request(
      code: widget.person.code,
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
    return Scaffold(
      appBar: AppBar(title: Text('@${widget.nickname}')),
      body: SafeArea(
        child: PageList(
          children: [
            Text(
              widget.person.host,
              style: const TextStyle(fontWeight: FontWeight.w600),
            ),
            const SizedBox(height: 4),
            Text(
              strings.relayNotice,
              style: TextStyle(color: Palette.of(context).muted),
            ),
            const SizedBox(height: 24),
            FirstMessageField(_message, autofocus: isDesktop),
            const SizedBox(height: 24),
            NameField.yours(_name, strings),
            const SizedBox(height: 24),
            NameField(
              _contact,
              label: strings.nameLabel,
              help: strings.nameHelp,
            ),
            const SizedBox(height: 32),
            ValueListenableBuilder(
              valueListenable: _message,
              builder: (context, message, _) => FilledButton(
                onPressed: busy || message.text.trim().isEmpty ? null : _send,
                child: Text(busy ? strings.connecting : strings.send),
              ),
            ),
            problemText,
          ],
        ),
      ),
    );
  }
}

/// Where a nickname is written, one's own or that of someone else.
class NicknameField extends StatelessWidget {
  const NicknameField(
    this.controller, {
    required this.help,
    required this.action,
    this.button,
    this.onSubmitted,
    this.onChanged,
    this.autofocus = true,
    super.key,
  });

  final TextEditingController controller;
  final String help;
  final TextInputAction action;
  final Widget? button;
  final VoidCallback? onSubmitted;
  final VoidCallback? onChanged;
  final bool autofocus;

  @override
  Widget build(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.start,
    children: [
      Label(Strings.of(context).nickname),
      TextField(
        controller: controller,
        autofocus: autofocus,
        autocorrect: false,
        enableSuggestions: false,
        enableIMEPersonalizedLearning: false,
        // Some paste it with the `@`, or with spaces around it.
        maxLength: 40,
        textInputAction: action,
        onSubmitted: onSubmitted == null ? null : (_) => onSubmitted!(),
        onChanged: onChanged == null ? null : (_) => onChanged!(),
        decoration: InputDecoration(
          prefixText: '@',
          helperText: help,
          suffixIcon: button,
          counterText: '',
        ),
      ),
    ],
  );
}
