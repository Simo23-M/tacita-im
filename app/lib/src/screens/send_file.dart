import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../document.dart';
import '../file_view.dart';
import '../media_image.dart';
import '../model.dart';
import '../playback.dart';
import '../problem.dart';
import '../rust/api.dart';
import '../theme.dart';
import 'once.dart';

/// The last look at a picture or a video before sending it, with something to say about it.
class SendFileScreen extends StatefulWidget {
  const SendFileScreen({
    required this.chat,
    required this.draft,
    this.whole,
    this.answers,
    super.key,
  });

  final String chat;
  final Draft draft;

  /// Makes the same photo with all its pixels, if [draft] has fewer.
  final Future<Draft> Function()? whole;

  /// The message that it answers.
  final int? answers;

  @override
  State<SendFileScreen> createState() => _SendFileScreenState();
}

class _SendFileScreenState extends State<SendFileScreen> {
  final _caption = TextEditingController();
  late Draft _draft = widget.draft;

  /// Made only if somebody asks for it: it takes time and memory.
  Draft? _whole;

  /// For how many seconds it can be opened, only once. Zero is until it is closed, and null
  /// is always.
  int? _once;
  bool _enlarging = false;
  bool _sending = false;
  Object? _problem;

  @override
  void dispose() {
    _caption.dispose();
    super.dispose();
  }

  Future<void> _resize(bool whole) async {
    setState(() {
      _problem = null;
      _enlarging = whole && _whole == null;
      if (!_enlarging) _draft = whole ? _whole! : widget.draft;
    });
    if (!_enlarging) return;
    try {
      final draft = await widget.whole!();
      if (!mounted) return;
      _whole = draft;
      _draft = draft;
    } catch (error) {
      _problem = error;
    } finally {
      if (mounted) setState(() => _enlarging = false);
    }
  }

  Future<void> _send() async {
    if (_sending || _enlarging) return;
    final model = ModelScope.read(context);
    setState(() {
      _sending = true;
      _problem = null;
    });
    try {
      await model.tacita.sendFile(
        chat: widget.chat,
        draft: _draft,
        caption: _once == null ? _caption.text : '',
        answers: widget.answers,
        once: _once,
      );
      if (mounted) Navigator.pop(context, true);
      await model.reload();
    } catch (error) {
      if (mounted) {
        setState(() {
          _sending = false;
          _problem = error;
        });
      }
    }
  }

  Widget _image(MediaImage image) =>
      Image(image: image, fit: BoxFit.contain, excludeFromSemantics: true);

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final model = ModelScope.read(context);
    final draft = _draft;
    final photo = draft.kind == FileKind.photo;
    final document = draft.kind == FileKind.document;
    final note = draft.kind == FileKind.videoNote;
    final muted = Palette.of(context).muted;
    return Scaffold(
      appBar: AppBar(title: Text(describeFile(draft.kind, strings))),
      body: SafeArea(
        child: Column(
          children: [
            Expanded(
              child: Padding(
                padding: const EdgeInsets.symmetric(horizontal: 16),
                child: switch (model.system?.player) {
                  _ when document => Center(
                    child: DocumentRow(
                      name: draft.name,
                      size: draft.data.length,
                      leading: const Icon(Icons.insert_drive_file_outlined),
                    ),
                  ),
                  final player? when note || draft.kind == FileKind.video =>
                    VideoView(
                      player: player,
                      what: draft,
                      read: () async => draft.data,
                      width: draft.width,
                      height: draft.height,
                      still: _image(MediaImage.moment(model.tacita, draft)),
                    ),
                  // It looks the same at any size, and is already on the screen.
                  _ => _image(
                    MediaImage.draft(model.tacita, widget.draft, side: 1280),
                  ),
                },
              ),
            ),
            // On a small screen with large text this alone would fill it.
            ConstrainedBox(
              constraints: BoxConstraints(
                maxHeight: MediaQuery.heightOf(context) * 0.45,
              ),
              child: SingleChildScrollView(
                child: Column(
                  children: [
                    if (widget.draft.reduced)
                      Padding(
                        padding: const EdgeInsets.fromLTRB(16, 12, 16, 0),
                        child: SegmentedButton<bool>(
                          showSelectedIcon: false,
                          segments: [
                            ButtonSegment(
                              value: false,
                              label: Text(strings.photoSmaller),
                            ),
                            ButtonSegment(
                              value: true,
                              label: Text(strings.photoWhole),
                            ),
                          ],
                          selected: {
                            _enlarging || !identical(draft, widget.draft),
                          },
                          onSelectionChanged: _sending || _enlarging
                              ? null
                              : (chosen) => unawaited(_resize(chosen.single)),
                        ),
                      ),
                    if (photo)
                      _OnceMenu(
                        once: _once,
                        onChanged: _sending
                            ? null
                            : (once) => setState(() => _once = once),
                      ),
                    Padding(
                      padding: const EdgeInsets.fromLTRB(16, 8, 16, 8),
                      child: Semantics(
                        liveRegion: _problem != null,
                        child: Text(
                          switch (_problem) {
                            final problem? => explain(problem, strings),
                            null when _enlarging => strings.photoEnlarging,
                            null when _once != null => strings.onceHelp,
                            null when document => strings.documentHelp,
                            null => [
                              if (photo) '${draft.width} × ${draft.height}',
                              fileSize(draft.data.length, strings),
                              strings.cleaned,
                            ].join(' · '),
                          },
                          textAlign: TextAlign.center,
                          style: TextStyle(
                            color: _problem == null
                                ? muted
                                : Theme.of(context).colorScheme.error,
                            fontSize: 13,
                          ),
                        ),
                      ),
                    ),
                  ],
                ),
              ),
            ),
            const Divider(),
            Padding(
              padding: const EdgeInsets.fromLTRB(16, 8, 8, 8),
              child: Row(
                children: [
                  // A note says everything by itself, and a caption would remain.
                  if (note || _once != null)
                    const Spacer()
                  else
                    Expanded(
                      child: TextField(
                        controller: _caption,
                        enableIMEPersonalizedLearning: false,
                        textCapitalization: TextCapitalization.sentences,
                        minLines: 1,
                        maxLines: 3,
                        maxLength: 1000,
                        decoration: InputDecoration(
                          hintText: strings.captionHint,
                          counterText: '',
                          border: InputBorder.none,
                          enabledBorder: InputBorder.none,
                          focusedBorder: InputBorder.none,
                          contentPadding: const EdgeInsets.symmetric(
                            vertical: 12,
                          ),
                        ),
                      ),
                    ),
                  IconButton(
                    tooltip: strings.send,
                    icon: const Icon(Icons.arrow_upward),
                    color: Theme.of(context).colorScheme.primary,
                    onPressed: _sending || _enlarging
                        ? null
                        : () => unawaited(_send()),
                  ),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }
}

/// How many times the photo can be opened.
class _OnceMenu extends StatelessWidget {
  const _OnceMenu({required this.once, required this.onChanged});

  final int? once;
  final void Function(int?)? onChanged;

  static String _describe(int? once, Strings strings) => once == null
      ? strings.onceNo
      : strings.onceYes(describeOnce(once, strings));

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    return MenuAnchor(
      menuChildren: [
        for (final choice in const [null, 3, 10, 0])
          MenuItemButton(
            leadingIcon: Icon(choice == once ? Icons.check : null),
            onPressed: () => onChanged?.call(choice),
            // With large text it needs two lines: a menu can be wider than the screen.
            child: ConstrainedBox(
              constraints: BoxConstraints(
                maxWidth: MediaQuery.widthOf(context) - 120,
              ),
              child: Text(_describe(choice, strings)),
            ),
          ),
      ],
      builder: (context, menu, _) => TextButton.icon(
        icon: Icon(once == null ? Icons.timer_off_outlined : Icons.timer),
        onPressed: onChanged == null
            ? null
            : () => menu.isOpen ? menu.close() : menu.open(),
        label: Text(_describe(once, strings)),
      ),
    );
  }
}
