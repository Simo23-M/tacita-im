import 'dart:async';
import 'dart:math';

import 'package:flutter/services.dart';
import 'package:intl/intl.dart';
import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../avatar.dart';
import '../badge.dart';
import '../calls.dart';
import '../delivery.dart';
import '../describe.dart';
import '../file_view.dart';
import '../lasting.dart';
import '../layout.dart';
import '../link.dart';
import '../media_image.dart';
import '../mention.dart';
import '../message_menu.dart';
import '../model.dart';
import '../playback.dart';
import '../poll_view.dart';
import '../player.dart';
import '../reactions.dart';
import '../readable_text.dart';
import '../problem.dart';
import '../qr_view.dart';
import '../quote.dart';
import '../recorder.dart';
import '../rust/api.dart';
import '../system.dart';
import '../theme.dart';
import '../wallpaper.dart';
import 'chats.dart';
import 'details.dart';
import 'new_poll.dart';
import 'group.dart';
import 'once.dart';
import 'send_file.dart';
import 'stickers.dart';
import 'video_note.dart';

class ChatScreen extends StatelessWidget {
  const ChatScreen({required this.id, this.at, super.key});

  final String id;

  /// The message to go to, instead of the last one.
  final int? at;

  @override
  Widget build(BuildContext context) {
    final model = ModelScope.of(context);
    final chat = model.chat(id);
    final split = SplitScope.of(context);
    final strings = Strings.of(context);
    return Scaffold(
      appBar: AppBar(
        // Beside the list there is nothing to go back to.
        automaticallyImplyLeading: !split,
        titleSpacing: split ? 24 : null,
        title: _Title(chat),
        actions: [
          if (chat case ChatSummary(company: _?, state: ChatState.ready))
            IconButton(
              tooltip: strings.block,
              icon: const Icon(Icons.block),
              onPressed: () => unawaited(blockChat(context, chat)),
            ),
          if (chat case ChatSummary(company: null, state: ChatState.ready)
              when model.system?.canCall ?? false)
            for (final (video, name, icon) in [
              (true, strings.callVideo, Icons.videocam_outlined),
              (false, strings.call, Icons.call_outlined),
            ])
              IconButton(
                tooltip: name,
                icon: Icon(icon),
                onPressed: model.calls.active
                    ? null
                    : () => unawaited(
                        attempt(
                          context,
                          () => model.calls.start(id, video: video),
                        ),
                      ),
              ),
          IconButton(
            tooltip: strings.details,
            icon: const Icon(Icons.info_outline),
            onPressed: () => unawaited(
              Navigator.of(context).push(
                MaterialPageRoute<void>(
                  builder: (_) => (chat?.group ?? false)
                      ? GroupScreen(id: id)
                      : DetailsScreen(id: id),
                ),
              ),
            ),
          ),
          const SizedBox(width: 8),
        ],
      ),
      body: SafeArea(
        child: Column(
          children: [
            if (!split) const ConnectionBanner(),
            Expanded(
              child: switch (chat?.state) {
                null => const SizedBox.shrink(),
                ChatState.connecting when chat!.group => const _WaitingGroup(),
                // The same screen before and after they join, so that what is being
                // written is not lost.
                ChatState.invited ||
                ChatState.asked ||
                ChatState.connecting ||
                ChatState.ready => _Conversation(
                  id: id,
                  at: at,
                  closed: chat!.mustWait ? strings.mustWait : null,
                  company: chat.company != null,
                  answered: chat.answered,
                  waiting: switch (chat.state) {
                    ChatState.invited => _InvitePanel(id: id),
                    ChatState.asked => _Notice(
                      strings.stateAsked,
                      strings.askedBody,
                    ),
                    ChatState.connecting => _Notice(strings.stateConnecting),
                    _ => null,
                  },
                ),
                ChatState.closed => _Conversation(
                  id: id,
                  at: at,
                  closed: chat!.restored
                      ? strings.restoredNotice
                      : chat.group
                      ? strings.removedNotice
                      : chat.blocked
                      ? strings.blockedNotice
                      : strings.closedNotice,
                ),
              },
            ),
          ],
        ),
      ),
    );
  }
}

/// Who is on the other side, with what is known for sure.
class _Title extends StatelessWidget {
  const _Title(this.chat);

  final ChatSummary? chat;

  @override
  Widget build(BuildContext context) {
    final title = chatName(chat, Strings.of(context));
    final company = chat?.company;
    final domain = company == null ? title : shortDomain(company.domain);
    final names = Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Row(
          children: [
            Flexible(child: ChatTitleText(chat, title)),
            if (chat case final chat?) ChatBadge(chat),
          ],
        ),
        // The name is this person's choice: say whose chat it is.
        if (domain != title)
          DomainText(
            domain,
            style: TextStyle(
              color: Palette.of(context).muted,
              fontSize: 13,
              fontWeight: FontWeight.w400,
            ),
          ),
      ],
    );
    // On a narrow screen there is little space: only if there is something to see.
    final narrow = MediaQuery.sizeOf(context).width < 390;
    if (chat == null || (narrow && chat?.picture == null)) return names;
    return Row(
      spacing: 12,
      children: [
        Avatar.of(chat!, ModelScope.read(context).tacita, size: 36),
        Expanded(child: names),
      ],
    );
  }
}

/// Shown until someone uses the invite.
class _InvitePanel extends StatefulWidget {
  const _InvitePanel({required this.id});

  final String id;

  @override
  State<_InvitePanel> createState() => _InvitePanelState();
}

class _InvitePanelState extends State<_InvitePanel> {
  Future<(String, QrCode?)?>? _invite;
  bool _copied = false;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _invite ??= _read(ModelScope.of(context).tacita);
  }

  Future<(String, QrCode?)?> _read(Tacita tacita) async {
    final text = await tacita.inviteText(chat: widget.id);
    if (text == null) return null;
    return (text, await tacita.inviteQr(chat: widget.id));
  }

  Future<void> _copy(String invite) async {
    await Clipboard.setData(ClipboardData(text: invite));
    if (mounted) setState(() => _copied = true);
  }

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    return FutureBuilder(
      future: _invite,
      builder: (context, snapshot) {
        final data = snapshot.data;
        if (snapshot.hasError) {
          return Padding(
            padding: const EdgeInsets.all(24),
            child: Text(explain(snapshot.error!, strings)),
          );
        }
        if (data == null) return const SizedBox.shrink();
        final system = ModelScope.of(context).system;
        final (invite, code) = data;
        return Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Text(
              strings.inviteTitle,
              style: Theme.of(context).textTheme.titleLarge,
            ),
            const SizedBox(height: 8),
            Text(
              strings.inviteBody,
              style: TextStyle(color: Palette.of(context).muted),
            ),
            const SizedBox(height: 24),
            if (code != null) ...[
              Center(
                child: ConstrainedBox(
                  constraints: const BoxConstraints(maxWidth: 320),
                  child: ClipRRect(
                    borderRadius: BorderRadius.circular(12),
                    child: QrView(code, label: strings.qrLabel),
                  ),
                ),
              ),
              const SizedBox(height: 24),
            ],
            if (system != null && system.canShare) ...[
              FilledButton(
                onPressed: () =>
                    unawaited(system.share(strings.inviteMessage(invite))),
                child: Text(strings.share),
              ),
              const SizedBox(height: 12),
            ],
            OutlinedButton(
              onPressed: () => unawaited(_copy(invite)),
              child: Text(_copied ? strings.copied : strings.copy),
            ),
          ],
        );
      },
    );
  }
}

class _Conversation extends StatefulWidget {
  const _Conversation({
    required this.id,
    this.at,
    this.closed,
    this.company = false,
    this.answered = true,
    this.waiting,
  });

  final String id;

  /// As in [ChatScreen].
  final int? at;

  /// Why nothing can be written now, if so.
  final String? closed;

  /// Whether the other side is a company.
  final bool company;

  /// Whether the other side has ever been heard of.
  final bool answered;

  /// Shown above the messages until the other person joins. Before that only text can be
  /// written.
  final Widget? waiting;

  @override
  State<_Conversation> createState() => _ConversationState();
}

class _ConversationState extends State<_Conversation> {
  static const _page = 100;
  static const _field = OutlineInputBorder(
    borderRadius: BorderRadius.all(Radius.circular(24)),
    borderSide: BorderSide.none,
  );

  final _text = TextEditingController();
  final _scroll = ScrollController();
  List<ChatMessage>? _messages;
  int _limit = _page;
  bool _sending = false;

  /// Whether new messages can be considered read.
  bool _visible = false;
  Object? _problem;

  /// The message that the next one will answer.
  Quote? _answering;
  final _writing = FocusNode();

  /// The message being written again, and what was being written before.
  ChatMessage? _editing;
  String _before = '';

  /// What was edited after it had been read, until the person goes there.
  Revised? _revised;

  /// The members of this group, once someone is about to be called.
  List<GroupMember>? _members;
  bool _askingMembers = false;

  /// Those called so far, and the names that call them. A name may be deleted later.
  final _called = <String, String>{};

  /// The message to go to, and then the one that was reached, for a moment.
  int? _sought;
  late int? _first = widget.at;
  int? _found;
  final _soughtRow = GlobalKey();
  Timer? _foundTimer;

  System? _system;

  /// Only the latest reading counts, if two overlap.
  int _reading = 0;

  @override
  void initState() {
    super.initState();
    _scroll.addListener(_loadOlder);
    _text.addListener(_readMembers);
  }

  /// Runs at first and whenever the model reports a change.
  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final model = ModelScope.of(context);
    _system = model.system;
    // Also runs when a screen above this one is closed.
    _visible = model.attended && (ModalRoute.isCurrentOf(context) ?? true);
    unawaited(_load(model));
  }

  @override
  void dispose() {
    _text.dispose();
    _scroll.dispose();
    _writing.dispose();
    _foundTimer?.cancel();
    // Here there are no more buttons to stop them. Not now, while the screens cannot
    // change.
    final system = _system;
    scheduleMicrotask(() async {
      await system?.recorder.finish();
      await system?.player.stop();
    });
    super.dispose();
  }

  Future<void> _load(AppModel model) async {
    final reading = ++_reading;
    try {
      final messages = await model.tacita.messages(
        chat: widget.id,
        limit: _limit,
      );
      if (!mounted || reading != _reading) return;
      setState(() => _messages = messages);
      if (_first case final first?) {
        _first = null;
        unawaited(_goTo(first));
      }
      final chat = model.chat(widget.id);
      if (!_visible || chat == null) return;
      // Once marked as read the chat no longer says it.
      if (chat.revised case final revised?) setState(() => _revised = revised);
      if (chat.unread > 0 || chat.revised != null) {
        await model.markRead(widget.id);
      }
    } catch (error) {
      if (mounted) setState(() => _problem = error);
    }
  }

  void _loadOlder() {
    final messages = _messages;
    if (messages == null || messages.length < _limit) return;
    if (_scroll.position.extentAfter > 600) return;
    _limit += _page;
    unawaited(_load(ModelScope.of(context)));
  }

  /// On a computer Enter sends, and with Shift it starts a new line.
  KeyEventResult _onKey(FocusNode node, KeyEvent event) {
    final enter =
        event.logicalKey == LogicalKeyboardKey.enter ||
        event.logicalKey == LogicalKeyboardKey.numpadEnter;
    if (!isDesktop || !enter || HardwareKeyboard.instance.isShiftPressed) {
      return KeyEventResult.ignored;
    }
    // While choosing a character, as in Chinese, Enter confirms it.
    if (_text.value.isComposingRangeValid) return KeyEventResult.ignored;
    if (event is KeyDownEvent) unawaited(_send());
    return KeyEventResult.handled;
  }

  Future<void> _send() async {
    final written = _text.text;
    final text = written.trim();
    if (_editing case final message?) return _rewrite(message, text);
    if (text.isEmpty || _sending) return;
    final answering = _answering;
    final model = ModelScope.of(context);
    setState(() {
      _sending = true;
      _problem = null;
    });
    try {
      await model.tacita.send(
        chat: widget.id,
        text: text,
        answers: answering?.number,
        mentions: [
          for (final MapEntry(key: id, value: name) in _called.entries)
            if (text.contains('@$name')) id,
        ],
      );
      // Only now: if it fails the text must not disappear.
      if (mounted) _takeOut(written);
      if (identical(_answering, answering)) _answering = null;
    } catch (error) {
      _problem = error;
    } finally {
      if (mounted) setState(() => _sending = false);
    }
    // The next message need not wait for the screens.
    await model.reload();
  }

  void _seeRevised() {
    final last = _revised!.last;
    setState(() => _revised = null);
    unawaited(_goTo(last));
  }

  void _edit(ChatMessage message) {
    if (_editing == null) _before = _text.text;
    setState(() {
      _answering = null;
      _editing = message;
      _problem = null;
    });
    _write(message.text);
    _writing.requestFocus();
  }

  void _stopEditing() {
    setState(() => _editing = null);
    _write(_before);
  }

  void _write(String text) => _text.value = TextEditingValue(
    text: text,
    selection: TextSelection.collapsed(offset: text.length),
  );

  Future<void> _rewrite(ChatMessage message, String text) async {
    // A file remains without words, but a message without a text is nothing.
    if (_sending || (text.isEmpty && message.file == null)) return;
    final model = ModelScope.read(context);
    setState(() {
      _sending = true;
      _problem = null;
    });
    try {
      await model.tacita.edit(
        chat: widget.id,
        message: message.number,
        text: text,
      );
      if (mounted && identical(_editing, message)) _stopEditing();
    } catch (error) {
      _problem = error;
    } finally {
      if (mounted) setState(() => _sending = false);
    }
    await model.reload();
  }

  /// Runs at every letter, and asks once who is in the group.
  Future<void> _readMembers() async {
    if (_askingMembers || beingCalled(_text.value) == null) return;
    final model = ModelScope.read(context);
    if (!(model.chat(widget.id)?.group ?? false)) return;
    _askingMembers = true;
    try {
      final group = await model.tacita.group(group: widget.id);
      if (mounted) setState(() => _members = group.members);
    } on Problem {
      // Nobody is offered.
      _askingMembers = false;
    }
  }

  void _call(GroupMember member) {
    final value = _text.value;
    final being = beingCalled(value);
    if (being == null) return;
    _called[member.id] = member.mention;
    final before = '${value.text.substring(0, being.start)}@${member.mention} ';
    _text.value = TextEditingValue(
      text: before + value.text.substring(value.selection.end).trimLeft(),
      selection: TextSelection.collapsed(offset: before.length),
    );
    _writing.requestFocus();
  }

  /// Removes what has been sent. Whoever writes fast has already begun the next message,
  /// which must stay.
  void _takeOut(String sent) {
    final now = _text.text;
    final rest = now.startsWith(sent)
        ? now.substring(sent.length).trimLeft()
        : now;
    _text.value = TextEditingValue(
      text: rest,
      selection: TextSelection.collapsed(offset: rest.length),
    );
  }

  /// Shows a message that is above, perhaps so far that it has not been read yet.
  Future<void> _goTo(int number) async {
    if (_sought != null) return;
    final model = ModelScope.read(context);
    setState(() => _sought = number);
    try {
      bool isHere() => _messages!.any((message) => message.number == number);
      while (!isHere()) {
        final messages = _messages!;
        if (messages.length < _limit) return;
        _limit *= 2;
        await _load(model);
        // A change may have begun another reading, or it may have failed.
        if (!mounted || identical(messages, _messages)) return;
      }
      // Nothing knows how tall the messages in between are, until they are laid out.
      while (true) {
        await WidgetsBinding.instance.endOfFrame;
        if (!mounted || !_scroll.hasClients) return;
        if (_soughtRow.currentContext != null) break;
        final position = _scroll.position;
        if (position.pixels >= position.maxScrollExtent) return;
        _scroll.jumpTo(
          min(
            position.pixels + position.viewportDimension,
            position.maxScrollExtent,
          ),
        );
      }
      await Scrollable.ensureVisible(
        _soughtRow.currentContext!,
        alignment: 0.5,
        duration: const Duration(milliseconds: 250),
        curve: Curves.easeOut,
      );
      if (!mounted) return;
      setState(() => _found = number);
      _foundTimer?.cancel();
      _foundTimer = Timer(const Duration(milliseconds: 900), () {
        setState(() => _found = null);
      });
    } finally {
      if (mounted) setState(() => _sought = null);
    }
  }

  void _answer(ChatMessage message) {
    if (_editing != null) _stopEditing();
    setState(() => _answering = quoteOf(message));
    _writing.requestFocus();
  }

  /// Makes a picture or a video ready, then shows it before sending. `choose` gives null
  /// if there is none.
  Future<void> _sendMedia(
    Future<Uint8List?> Function() choose, {
    bool note = false,
  }) async {
    if (_sending) return;
    final model = ModelScope.read(context);
    final navigator = Navigator.of(context);
    setState(() {
      _sending = true;
      _problem = null;
    });
    try {
      final data = await choose();
      if (data == null) return;
      final draft = await _prepare(model, data, note: note);
      if (!mounted) return;
      unawaited(
        _review(
          navigator,
          MaterialPageRoute<bool>(
            builder: (_) => SendFileScreen(
              chat: widget.id,
              draft: draft,
              answers: _answering?.number,
              whole: () =>
                  prepare(model.tacita, data, purpose: PictureUse.fullPhoto),
            ),
          ),
        ),
      );
    } catch (error) {
      _problem = error;
    } finally {
      if (mounted) setState(() => _sending = false);
    }
  }

  /// Any other file, which leaves as it is.
  Future<void> _sendDocument(System system) async {
    if (_sending) return;
    final model = ModelScope.read(context);
    final navigator = Navigator.of(context);
    setState(() {
      _sending = true;
      _problem = null;
    });
    try {
      final chosen = await system.pickFile();
      if (chosen == null) return;
      final draft = await model.tacita.prepareDocument(
        name: chosen.name,
        data: chosen.data,
      );
      if (!mounted) return;
      unawaited(
        _review(
          navigator,
          MaterialPageRoute<bool>(
            builder: (_) => SendFileScreen(
              chat: widget.id,
              draft: draft,
              answers: _answering?.number,
            ),
          ),
        ),
      );
    } catch (error) {
      _problem = error;
    } finally {
      if (mounted) setState(() => _sending = false);
    }
  }

  /// Opens the screen that sends, which says whether it did.
  Future<void> _review(NavigatorState navigator, Route<bool> route) async {
    final sent = await navigator.push(route) ?? false;
    if (sent && mounted) setState(() => _answering = null);
  }

  Future<Draft> _prepare(
    AppModel model,
    Uint8List data, {
    required bool note,
  }) async {
    final tacita = model.tacita;
    if (!await tacita.isVideo(data: data)) return prepare(tacita, data);
    final player = model.system?.player ?? (throw MediaProblem.badVideo);
    final (moment, duration) = await player.probe(data);
    try {
      return await tacita.prepareVideo(
        data: data,
        note: note,
        moment: moment,
        duration: duration.inMilliseconds,
      );
    } on Problem catch (problem) {
      throw problem == Problem.badPicture ? MediaProblem.badVideo : problem;
    }
  }

  Future<void> _record(System system) async {
    final calls = ModelScope.read(context).calls;
    // The microphone is busy.
    setState(() => _problem = calls.active ? Problem.inCall : null);
    if (calls.active) return;
    await system.player.stop();
    final started = await system.recorder.start();
    if (!mounted) return;
    if (!started) setState(() => _problem = MediaProblem.noMicrophone);
  }

  Future<void> _sendVoice(Recorder recorder) async {
    final model = ModelScope.read(context);
    try {
      final recording = await recorder.finish();
      if (recording == null) return;
      final draft = await model.tacita.prepareVoice(
        data: recording.data,
        levels: recording.levels,
        duration: recording.duration.inMilliseconds,
      );
      await model.tacita.sendFile(
        chat: widget.id,
        draft: draft,
        caption: '',
        answers: _answering?.number,
      );
      if (mounted) setState(() => _answering = null);
      await model.reload();
    } catch (error) {
      if (mounted) setState(() => _problem = error);
    }
  }

  Future<void> _sendSticker() async {
    final model = ModelScope.read(context);
    final sticker = await chooseSticker(context);
    if (sticker == null || !mounted) return;
    final sent = await attempt(
      context,
      () => model.tacita.sendSticker(
        chat: widget.id,
        id: sticker,
        answers: _answering?.number,
      ),
    );
    if (sent && mounted) setState(() => _answering = null);
    await model.reload();
  }

  Future<void> _sendVideoNote() async {
    if (ModelScope.read(context).calls.active) {
      return setState(() => _problem = Problem.inCall);
    }
    await _system?.player.stop();
    if (!mounted) return;
    final navigator = Navigator.of(context);
    await _sendMedia(
      () => navigator.push(
        MaterialPageRoute<Uint8List>(builder: (_) => const VideoNoteScreen()),
      ),
      note: true,
    );
  }

  /// What some keyboards offer beside the letters.
  Future<void> _insert(KeyboardInsertedContent content) async {
    if (widget.waiting == null) await _sendMedia(() async => content.data);
  }

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final messages = _messages;
    final actions = MessageActions(
      chat: widget.id,
      open: widget.closed == null && widget.waiting == null,
      onAnswer: _answer,
      onEdit: _edit,
    );
    final chat = ModelScope.of(context).chat(widget.id);
    final other = chatName(chat, strings);
    return Column(
      children: [
        Expanded(
          child: Backdrop(
            chat: chat,
            child: switch (messages) {
              null => const SizedBox.shrink(),
              [] when widget.waiting != null => PageList(
                children: [Sheet(chat: chat, child: widget.waiting!)],
              ),
              [] when widget.closed != null => const SizedBox.shrink(),
              [] => _Ready(
                id: widget.id,
                company: widget.company,
                answered: widget.answered,
              ),
              _ => ListView.builder(
                controller: _scroll,
                // Starts from the bottom, where the latest message is.
                reverse: true,
                padding: const EdgeInsets.all(16),
                itemCount: messages.length + (widget.waiting == null ? 0 : 1),
                itemBuilder: (context, index) {
                  if (index == messages.length) {
                    return LayoutBuilder(
                      builder: (context, constraints) => Padding(
                        // The list has margins too.
                        padding:
                            pageMargins(constraints) -
                            const EdgeInsets.symmetric(horizontal: 16),
                        child: Sheet(chat: chat, child: widget.waiting!),
                      ),
                    );
                  }
                  final message = messages[index];
                  final older = index + 1 < messages.length
                      ? _time(messages[index + 1])
                      : null;
                  final newDay =
                      older == null ||
                      !DateUtils.isSameDay(older, _time(message));
                  return Column(
                    children: [
                      if (newDay) _Day(_time(message)),
                      if (message.event case final event?)
                        _Event(
                          describeEvent(
                            event,
                            authorOf(message, other),
                            strings,
                          ),
                        )
                      else if (message.call case final call?)
                        _PastCall(message, call)
                      else if (message.groupCall case final call?)
                        _GroupCall(widget.id, message, call)
                      else if (message.invite case final invite?)
                        _GroupInvite(message, invite)
                      else
                        _Bubble(
                          message,
                          key: message.number == _sought ? _soughtRow : null,
                          other: other,
                          actions: actions,
                          found: message.number == _found,
                          onQuote: (number) => unawaited(_goTo(number)),
                          // Not on every message in a row from the same person.
                          author: newDay || !_sameAuthor(messages, index)
                              ? message.author
                              : null,
                        ),
                    ],
                  );
                },
              ),
            },
          ),
        ),
        if (!widget.answered &&
            widget.waiting == null &&
            widget.closed == null &&
            (messages?.isNotEmpty ?? false))
          Padding(
            padding: const EdgeInsets.fromLTRB(16, 12, 16, 0),
            child: Text(
              strings.unansweredNotice,
              style: TextStyle(color: Palette.of(context).muted, fontSize: 13),
            ),
          ),
        if (widget.closed case final reason?)
          Padding(
            padding: const EdgeInsets.all(24),
            child: Semantics(
              liveRegion: true,
              child: Text(
                reason,
                style: TextStyle(color: Palette.of(context).muted),
              ),
            ),
          ),
        if (_problem case final problem?)
          Padding(
            padding: const EdgeInsets.fromLTRB(16, 12, 16, 0),
            child: Semantics(
              liveRegion: true,
              child: Text(
                explain(problem, strings),
                style: TextStyle(color: Theme.of(context).colorScheme.error),
              ),
            ),
          ),
        if (_revised case final revised?)
          _RevisedNotice(
            revised.count,
            onSee: _seeRevised,
            onClose: () => setState(() => _revised = null),
          ),
        if (_sending) const LinearProgressIndicator(minHeight: 2),
        if (_members case final members? when widget.closed == null)
          ValueListenableBuilder(
            valueListenable: _text,
            builder: (context, text, _) => switch (beingCalled(text)) {
              final being? => MentionOffers(
                whomToCall(members, being.typed),
                onChosen: _call,
              ),
              null => const SizedBox.shrink(),
            },
          ),
        if (_editing != null && widget.closed == null)
          Padding(
            padding: const EdgeInsetsDirectional.fromSTEB(16, 8, 8, 0),
            child: Row(
              children: [
                Icon(
                  Icons.edit_outlined,
                  size: 18,
                  color: Theme.of(context).colorScheme.primary,
                ),
                const SizedBox(width: 12),
                Expanded(
                  child: Text(
                    strings.editingUntil(
                      DateFormat.Hm(strings.localeName).format(
                        DateTime.fromMillisecondsSinceEpoch(
                          _editing!.editableUntil! * 1000,
                        ),
                      ),
                    ),
                  ),
                ),
                IconButton(
                  tooltip: strings.editCancel,
                  icon: const Icon(Icons.close),
                  onPressed: _stopEditing,
                ),
              ],
            ),
          ),
        if (_answering case final quote? when widget.closed == null)
          Padding(
            padding: const EdgeInsetsDirectional.fromSTEB(16, 8, 8, 0),
            child: Row(
              children: [
                Expanded(child: QuoteView(quote, other: other)),
                IconButton(
                  tooltip: strings.replyCancel,
                  icon: const Icon(Icons.close),
                  onPressed: () => setState(() => _answering = null),
                ),
              ],
            ),
          ),
        if (widget.closed == null)
          Padding(
            padding: const EdgeInsets.fromLTRB(4, 8, 8, 8),
            child: _Composer(
              recorder: ModelScope.of(context).system?.recorder,
              onSend: _sendVoice,
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.end,
                children: [
                  if (widget.waiting != null || _editing != null)
                    const SizedBox(width: 12)
                  else
                    _Attach(
                      onPicture: switch (ModelScope.of(context).system) {
                        final system? when !_sending => () => unawaited(
                          _sendMedia(() => system.pick(video: true)),
                        ),
                        _ => null,
                      },
                      onVideoNote: isDesktop || _sending
                          ? null
                          : () => unawaited(_sendVideoNote()),
                      onFile: switch (ModelScope.of(context).system) {
                        final system? when !_sending => () => unawaited(
                          _sendDocument(system),
                        ),
                        _ => null,
                      },
                      onSticker: _sending
                          ? null
                          : () => unawaited(_sendSticker()),
                      onPoll: _sending
                          ? null
                          : () => unawaited(
                              _review(
                                Navigator.of(context),
                                MaterialPageRoute<bool>(
                                  builder: (_) => NewPollScreen(
                                    chat: widget.id,
                                    answers: _answering?.number,
                                  ),
                                ),
                              ),
                            ),
                    ),
                  Expanded(
                    child: Focus(
                      canRequestFocus: false,
                      onKeyEvent: _onKey,
                      child: TextField(
                        controller: _text,
                        focusNode: _writing,
                        // On a phone this would open the keyboard over the messages.
                        autofocus: isDesktop,
                        // Keeps what is written here out of the keyboard's memory.
                        enableIMEPersonalizedLearning: false,
                        contentInsertionConfiguration:
                            ContentInsertionConfiguration(
                              allowedMimeTypes: const [
                                'image/gif',
                                'image/webp',
                                'image/png',
                                'image/jpeg',
                              ],
                              onContentInserted: (content) =>
                                  unawaited(_insert(content)),
                            ),
                        textCapitalization: TextCapitalization.sentences,
                        keyboardType: TextInputType.multiline,
                        minLines: 1,
                        maxLines: 6,
                        decoration: InputDecoration(
                          hintText: strings.messageHint,
                          filled: true,
                          fillColor: Palette.of(context).received,
                          border: _field,
                          enabledBorder: _field,
                          focusedBorder: _field,
                          contentPadding: const EdgeInsets.symmetric(
                            horizontal: 18,
                            vertical: 12,
                          ),
                        ),
                      ),
                    ),
                  ),
                  const SizedBox(width: 8),
                  ValueListenableBuilder(
                    valueListenable: _text,
                    builder: (context, text, _) => switch (_system) {
                      final system?
                          when system.canRecord &&
                              text.text.trim().isEmpty &&
                              _editing == null &&
                              widget.waiting == null =>
                        IconButton.filledTonal(
                          tooltip: strings.recordVoice,
                          icon: const Icon(Icons.mic_none),
                          onPressed: _sending
                              ? null
                              : () => unawaited(_record(system)),
                        ),
                      _ => IconButton.filled(
                        tooltip: strings.send,
                        icon: const Icon(Icons.arrow_upward),
                        onPressed: _sending ? null : _send,
                      ),
                    },
                  ),
                ],
              ),
            ),
          ),
      ],
    );
  }
}

/// Where to write or, while it is being recorded, what is known of a voice.
class _Composer extends StatelessWidget {
  const _Composer({
    required this.recorder,
    required this.onSend,
    required this.child,
  });

  final Recorder? recorder;
  final Future<void> Function(Recorder) onSend;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final recorder = this.recorder;
    if (recorder == null) return child;
    return ListenableBuilder(
      listenable: recorder,
      builder: (context, child) => recorder.recording
          ? _RecordingBar(recorder, onSend: () => onSend(recorder))
          : child!,
      child: child,
    );
  }
}

class _RecordingBar extends StatefulWidget {
  const _RecordingBar(this.recorder, {required this.onSend});

  final Recorder recorder;
  final Future<void> Function() onSend;

  @override
  State<_RecordingBar> createState() => _RecordingBarState();
}

class _RecordingBarState extends State<_RecordingBar> {
  static const _shown = 48;

  @override
  void didUpdateWidget(_RecordingBar old) {
    super.didUpdateWidget(old);
    if (widget.recorder.duration >= Recorder.longest) {
      scheduleMicrotask(widget.onSend);
    }
  }

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final colors = Theme.of(context).colorScheme;
    final levels = widget.recorder.levels;
    final latest = levels.sublist(max(0, levels.length - _shown));
    return Row(
      children: [
        IconButton(
          tooltip: strings.discard,
          icon: const Icon(Icons.delete_outline),
          onPressed: () => unawaited(widget.recorder.finish()),
        ),
        Icon(Icons.fiber_manual_record, size: 14, color: colors.error),
        const SizedBox(width: 8),
        Text(describeDuration(widget.recorder.duration)),
        const SizedBox(width: 12),
        Expanded(
          // The newest is always on the right.
          child: Bars([
            ...List.filled(_shown - latest.length, 0),
            ...latest,
          ], heard: 1),
        ),
        IconButton.filled(
          tooltip: strings.send,
          icon: const Icon(Icons.arrow_upward),
          onPressed: () => unawaited(widget.onSend()),
        ),
      ],
    );
  }
}

/// What can be sent besides text.
class _Attach extends StatelessWidget {
  const _Attach({
    required this.onPicture,
    required this.onVideoNote,
    required this.onFile,
    required this.onSticker,
    required this.onPoll,
  });

  final VoidCallback? onPicture;
  final VoidCallback? onFile;

  /// Missing where there is no camera to use.
  final VoidCallback? onVideoNote;
  final VoidCallback? onSticker;
  final VoidCallback? onPoll;

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    return MenuAnchor(
      menuChildren: [
        MenuItemButton(
          leadingIcon: const Icon(Icons.image_outlined),
          onPressed: onPicture,
          child: Text(strings.sendMedia),
        ),
        if (!isDesktop)
          MenuItemButton(
            leadingIcon: const Icon(Icons.videocam_outlined),
            onPressed: onVideoNote,
            child: Text(strings.videoNote),
          ),
        MenuItemButton(
          leadingIcon: const Icon(Icons.attach_file),
          onPressed: onFile,
          child: Text(strings.sendDocument),
        ),
        MenuItemButton(
          leadingIcon: const Icon(Icons.emoji_emotions_outlined),
          onPressed: onSticker,
          child: Text(strings.sticker),
        ),
        MenuItemButton(
          leadingIcon: const Icon(Icons.ballot_outlined),
          onPressed: onPoll,
          child: Text(strings.poll),
        ),
      ],
      builder: (context, menu, _) => IconButton(
        tooltip: strings.attach,
        icon: const Icon(Icons.add),
        onPressed: () => menu.isOpen ? menu.close() : menu.open(),
      ),
    );
  }
}

/// Whether the message before this one is from the same person.
bool _sameAuthor(List<ChatMessage> messages, int index) {
  if (index + 1 >= messages.length) return false;
  final before = messages[index + 1];
  return before.event == null &&
      before.call == null &&
      before.groupCall == null &&
      before.outgoing == messages[index].outgoing &&
      before.author == messages[index].author;
}

DateTime _time(ChatMessage message) =>
    DateTime.fromMillisecondsSinceEpoch(message.time * 1000);

/// The moment to compare codes is before writing anything.
class _Ready extends StatelessWidget {
  const _Ready({
    required this.id,
    required this.company,
    required this.answered,
  });

  final String id;
  final bool company;

  /// If not, perhaps the invite had already been used by someone else.
  final bool answered;

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    return Center(
      child: SingleChildScrollView(
        padding: const EdgeInsets.all(24),
        child: Sheet(
          chat: ModelScope.of(context).chat(id),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              Text(
                answered ? strings.readyTitle : strings.unansweredTitle,
                textAlign: TextAlign.center,
                style: Theme.of(context).textTheme.titleLarge,
              ),
              const SizedBox(height: 8),
              Text(
                !answered
                    ? strings.unansweredNotice
                    : company
                    ? strings.companyReady
                    : strings.readyBody,
                textAlign: TextAlign.center,
                style: TextStyle(color: Palette.of(context).muted),
              ),
              const SizedBox(height: 16),
              TextButton(
                onPressed: () => unawaited(
                  Navigator.of(context).push(
                    MaterialPageRoute<void>(
                      builder: (_) => DetailsScreen(id: id),
                    ),
                  ),
                ),
                child: Text(company ? strings.details : strings.compareCodes),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class _Day extends StatelessWidget {
  const _Day(this.day);

  final DateTime day;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.symmetric(vertical: 14),
    child: Afloat(
      child: Text(
        DateFormat.MMMMEEEEd(Localizations.localeOf(context).toString())
            .format(day),
        style: TextStyle(
          color: Palette.of(context).muted,
          fontSize: 13,
          fontWeight: FontWeight.w600,
        ),
      ),
    ),
  );
}

/// Why the other person cannot be reached yet.
class _Notice extends StatelessWidget {
  const _Notice(this.title, [this.body]);

  final String title;
  final String? body;

  @override
  Widget build(BuildContext context) => Column(
    children: [
      Text(
        title,
        textAlign: TextAlign.center,
        style: Theme.of(context).textTheme.titleLarge,
      ),
      if (body case final body?) ...[
        const SizedBox(height: 8),
        Text(
          body,
          textAlign: TextAlign.center,
          style: TextStyle(color: Palette.of(context).muted),
        ),
      ],
    ],
  );
}

/// The invite has been accepted, but only a member can open the door.
class _WaitingGroup extends StatelessWidget {
  const _WaitingGroup();

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    return Center(
      child: SingleChildScrollView(
        padding: const EdgeInsets.all(24),
        child: Column(
          children: [
            Text(
              strings.stateWaitingGroup,
              style: Theme.of(context).textTheme.titleLarge,
            ),
            const SizedBox(height: 8),
            Text(
              strings.waitingGroupBody,
              textAlign: TextAlign.center,
              style: TextStyle(color: Palette.of(context).muted),
            ),
          ],
        ),
      ),
    );
  }
}

/// Something that happened in a group.
class _Event extends StatelessWidget {
  const _Event(this.text);

  final String text;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.symmetric(vertical: 6, horizontal: 24),
    child: Afloat(
      child: Text(
        text,
        textAlign: TextAlign.center,
        style: TextStyle(color: Palette.of(context).muted, fontSize: 13),
      ),
    ),
  );
}

class _PastCall extends StatelessWidget {
  const _PastCall(this.message, this.call);

  final ChatMessage message;
  final PastCall call;

  @override
  Widget build(BuildContext context) {
    return _CallLine(
      message,
      describeCall(call, Strings.of(context), outgoing: message.outgoing),
    );
  }
}

/// A call of this group. While it goes on one can enter.
class _GroupCall extends StatefulWidget {
  const _GroupCall(this.chat, this.message, this.call);

  final String chat;
  final ChatMessage message;
  final PastGroupCall call;

  @override
  State<_GroupCall> createState() => _GroupCallState();
}

class _GroupCallState extends State<_GroupCall> {
  /// Only the relay knows whether someone is still there.
  static const _checkEvery = Duration(seconds: 20);

  Timer? _checking;

  @override
  void initState() {
    super.initState();
    _follow();
  }

  @override
  void didUpdateWidget(_GroupCall old) {
    super.didUpdateWidget(old);
    _follow();
  }

  void _follow() {
    if (widget.call.over) {
      _checking?.cancel();
      _checking = null;
    } else if (_checking == null) {
      _check();
      _checking = Timer.periodic(_checkEvery, (_) => _check());
    }
  }

  void _check() => unawaited(
    ModelScope.read(context).tacita
        .checkGroupCalls(chat: widget.chat)
        .catchError(
          // Without storage the banner says so.
          (_) {},
          test: (error) => error is Problem,
        ),
  );

  @override
  void dispose() {
    _checking?.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final model = ModelScope.of(context);
    final strings = Strings.of(context);
    final message = widget.message;
    final line = _CallLine(
      message,
      describeGroupCall(widget.call, strings, outgoing: message.outgoing),
      open: !widget.call.over,
    );
    final canCall = model.system?.canCall ?? false;
    if (widget.call.over || !canCall) return line;
    final chat = model.chat(widget.chat);
    final canEnter = chat?.state == ChatState.ready && !model.calls.active;
    return Column(
      children: [
        line,
        FilledButton.icon(
          onPressed: canEnter
              ? () => unawaited(
                  attempt(context, () => model.calls.start(widget.chat)),
                )
              : null,
          icon: const Icon(Icons.call_outlined),
          label: Text(strings.callJoin),
        ),
        const SizedBox(height: 8),
      ],
    );
  }
}

class _CallLine extends StatelessWidget {
  const _CallLine(this.message, this.text, {this.open = false});

  final ChatMessage message;
  final String text;

  /// It is still going on.
  final bool open;

  @override
  Widget build(BuildContext context) {
    final locale = Localizations.localeOf(context).toString();
    final time = DateFormat.Hm(locale).format(_time(message));
    final missed = message.isMissedCall && !open;
    final color = missed
        ? Theme.of(context).colorScheme.error
        : Palette.of(context).muted;
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 6, horizontal: 24),
      child: Afloat(
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(
              switch (message) {
                _ when open => Icons.call,
                _ when missed => Icons.call_missed,
                ChatMessage(outgoing: true) => Icons.call_made,
                _ => Icons.call_received,
              },
              size: 16,
              color: color,
            ),
            const SizedBox(width: 6),
            Flexible(
              child: Text(
                '$text · $time',
                style: TextStyle(color: color, fontSize: 13),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class _GroupInvite extends StatelessWidget {
  const _GroupInvite(this.message, this.invite);

  final ChatMessage message;
  final GroupInvite invite;

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    return Align(
      alignment: message.outgoing
          ? AlignmentDirectional.centerEnd
          : AlignmentDirectional.centerStart,
      child: Container(
        margin: const EdgeInsets.symmetric(vertical: 3),
        padding: const EdgeInsets.fromLTRB(14, 12, 14, 12),
        constraints: BoxConstraints(
          maxWidth: min(MediaQuery.sizeOf(context).width * 0.8, 560),
        ),
        decoration: BoxDecoration(
          color: Palette.of(context).bubble,
          border: Border.all(color: Theme.of(context).dividerColor),
          borderRadius: BorderRadius.circular(20),
        ),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(
              describeInvite(invite, strings, sent: message.outgoing),
              style: const TextStyle(fontSize: 16, height: 1.35),
            ),
            if (invite.open) ...[
              const SizedBox(height: 12),
              FilledButton(
                onPressed: () => unawaited(joinGroup(context, invite)),
                child: Text(strings.join),
              ),
            ],
          ],
        ),
      ),
    );
  }
}

class _Bubble extends StatelessWidget {
  const _Bubble(
    this.message, {
    required this.other,
    required this.actions,
    required this.onQuote,
    this.found = false,
    this.author,
    super.key,
  });

  final ChatMessage message;

  /// The name of the chat.
  final String other;

  final MessageActions actions;

  /// Goes to the message that this one answers.
  final void Function(int number) onQuote;

  /// Someone has just come here from an answer.
  final bool found;

  /// Shown above the text, if any.
  final String? author;

  @override
  Widget build(BuildContext context) {
    final palette = Palette.of(context);
    final strings = Strings.of(context);
    final locale = Localizations.localeOf(context).toString();
    final time = DateFormat.Hm(locale).format(_time(message));
    // One that can be opened once does not show itself.
    final once = message.spent || message.file?.once != null;
    final file = once ? null : message.file;
    // These have their own shape.
    final bare =
        file?.kind == FileKind.sticker || file?.kind == FileKind.videoNote;
    void showMenu(Offset at) => unawaited(actions.show(context, message, at));
    final onAnswer = actions.answer(message);
    final bubble = Container(
      margin: const EdgeInsets.symmetric(vertical: 3),
      padding: file == null
          ? const EdgeInsets.fromLTRB(14, 9, 14, 8)
          : EdgeInsets.all(bare ? 0 : 4),
      constraints: BoxConstraints(
        maxWidth: file == null || bare
            ? min(MediaQuery.sizeOf(context).width * 0.8, 560)
            // A caption is not wider than its picture.
            : FileView.sizeOf(
                    file,
                    MediaQuery.sizeOf(context).width * 0.8,
                  ).width +
                  8,
      ),
      decoration: bare
          ? null
          : bubbleShape(
              message.outgoing ? palette.sent : palette.bubble,
              sent: message.outgoing,
            ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.end,
        children: [
          // As wide as what is widest, with the name on the opposite side.
          Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              if (author case final author?)
                Padding(
                  padding: const EdgeInsets.only(bottom: 2),
                  child: Text(
                    author,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(
                      color: Theme.of(context).colorScheme.primary,
                      fontSize: 13,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                ),
              if (message.forwarded)
                Padding(
                  padding: file == null
                      ? const EdgeInsets.only(bottom: 2)
                      : const EdgeInsets.fromLTRB(8, 4, 8, 6),
                  child: Text(
                    strings.forwarded,
                    style: TextStyle(
                      color: palette.muted,
                      fontSize: 13,
                      fontStyle: FontStyle.italic,
                    ),
                  ),
                ),
              if (message.quote case final quote?)
                Padding(
                  padding: file == null
                      ? const EdgeInsets.only(top: 2, bottom: 6)
                      : const EdgeInsets.fromLTRB(8, 6, 8, 8),
                  child: QuoteView(quote, other: other, onOpen: onQuote),
                ),
              if (once) OnceView(message),
              if (message.later || message.deleted)
                Text(
                  message.later ? strings.laterMessage : strings.deletedMessage,
                  style: TextStyle(
                    color: palette.muted,
                    fontSize: 16,
                    fontStyle: FontStyle.italic,
                  ),
                ),
              if (file != null)
                ClipRRect(
                  borderRadius: BorderRadius.circular(bare ? 0 : 16),
                  child: FileView(file, outgoing: message.outgoing),
                ),
              if (message.text.isNotEmpty)
                Padding(
                  padding: file == null
                      ? EdgeInsets.zero
                      : const EdgeInsets.fromLTRB(10, 6, 10, 0),
                  child: LinkedText(
                    message.text,
                    mentions: message.mentions,
                    builder: (context, text) {
                      const style = TextStyle(fontSize: 16, height: 1.35);
                      // With a finger, pressing it for a while is for the menu.
                      if (!isDesktop) return Text.rich(text, style: style);
                      return ReadableText.rich(
                        text,
                        style: style,
                        offers: {
                          if (onAnswer != null)
                            strings.reply: (_) => onAnswer(),
                          strings.messageMenu: showMenu,
                        },
                      );
                    },
                  ),
                ),
              if (message.poll case final poll?)
                PollView(
                  poll,
                  other: other,
                  onVote: actions.vote(context, message),
                ),
            ],
          ),
          const SizedBox(height: 2),
          Container(
            padding: file == null
                ? EdgeInsets.zero
                : bare
                ? const EdgeInsets.symmetric(horizontal: 8, vertical: 2)
                : const EdgeInsets.fromLTRB(10, 0, 10, 4),
            // Nothing else is behind it.
            decoration: bare
                ? ShapeDecoration(
                    color: palette.bubble.withValues(alpha: 0.94),
                    shape: const StadiumBorder(),
                  )
                : null,
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Text(
                  message.edited ? strings.editedAt(time) : time,
                  style: TextStyle(color: palette.muted, fontSize: 12),
                ),
                if (message.lasting > 0) ...[
                  const SizedBox(width: 4),
                  Icon(
                    Icons.timer_outlined,
                    size: 13,
                    color: palette.muted,
                    semanticLabel: strings.lastingMark(
                      describeLasting(message.lasting, strings),
                    ),
                  ),
                ],
                if (DeliveryMark.isShownFor(message)) ...[
                  const SizedBox(width: 4),
                  DeliveryMark(message),
                ],
              ],
            ),
          ),
        ],
      ),
    );
    return AnimatedContainer(
      duration: const Duration(milliseconds: 300),
      decoration: BoxDecoration(
        color: Theme.of(context).colorScheme.primary
            .withValues(alpha: found ? 0.16 : 0),
        borderRadius: BorderRadius.circular(16),
      ),
      child: Answerable(
        onAnswer: onAnswer,
        onMenu: showMenu,
        child: Align(
          alignment: message.outgoing
              ? AlignmentDirectional.centerEnd
              : AlignmentDirectional.centerStart,
          child: Column(
            crossAxisAlignment: message.outgoing
                ? CrossAxisAlignment.end
                : CrossAxisAlignment.start,
            children: [
              bubble,
              if (message.reactions.isNotEmpty)
                Padding(
                  padding: const EdgeInsets.only(bottom: 6),
                  child: ReactionsView(
                    message.reactions,
                    other: other,
                    onReact: actions.react(context, message),
                  ),
                ),
            ],
          ),
        ),
      ),
    );
  }
}

/// Says that what this person had read has changed, and leads there.
class _RevisedNotice extends StatelessWidget {
  const _RevisedNotice(
    this.count, {
    required this.onSee,
    required this.onClose,
  });

  final int count;
  final VoidCallback onSee;
  final VoidCallback onClose;

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    return Material(
      color: Palette.of(context).received,
      child: InkWell(
        onTap: onSee,
        child: Padding(
          padding: const EdgeInsetsDirectional.fromSTEB(16, 4, 8, 4),
          child: Row(
            children: [
              Icon(
                Icons.edit_outlined,
                size: 18,
                color: Theme.of(context).colorScheme.primary,
              ),
              const SizedBox(width: 12),
              Expanded(
                child: Semantics(
                  liveRegion: true,
                  button: true,
                  child: Text(strings.revisedNotice(count)),
                ),
              ),
              IconButton(
                tooltip: strings.close,
                icon: const Icon(Icons.close),
                onPressed: onClose,
              ),
            ],
          ),
        ),
      ),
    );
  }
}
