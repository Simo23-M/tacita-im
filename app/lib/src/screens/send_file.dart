import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../file_view.dart';
import '../media_image.dart';
import '../model.dart';
import '../problem.dart';
import '../rust/api.dart';
import '../theme.dart';

/// The last look at a picture before sending it, with something to say about it.
class SendFileScreen extends StatefulWidget {
  const SendFileScreen({required this.chat, required this.draft, super.key});

  final String chat;
  final Draft draft;

  @override
  State<SendFileScreen> createState() => _SendFileScreenState();
}

class _SendFileScreenState extends State<SendFileScreen> {
  final _caption = TextEditingController();
  bool _sending = false;
  Object? _problem;

  @override
  void dispose() {
    _caption.dispose();
    super.dispose();
  }

  Future<void> _send() async {
    if (_sending) return;
    final model = ModelScope.read(context);
    setState(() {
      _sending = true;
      _problem = null;
    });
    try {
      await model.tacita.sendFile(
        chat: widget.chat,
        draft: widget.draft,
        caption: _caption.text,
      );
      if (mounted) Navigator.pop(context);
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

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final tacita = ModelScope.read(context).tacita;
    final draft = widget.draft;
    final muted = Palette.of(context).muted;
    return Scaffold(
      appBar: AppBar(title: Text(describeFile(draft.kind, strings))),
      body: SafeArea(
        child: Column(
          children: [
            Expanded(
              child: Padding(
                padding: const EdgeInsets.symmetric(horizontal: 16),
                child: Image(
                  image: MediaImage.draft(tacita, draft, side: 1280),
                  fit: BoxFit.contain,
                  excludeFromSemantics: true,
                ),
              ),
            ),
            Padding(
              padding: const EdgeInsets.fromLTRB(16, 8, 16, 8),
              child: Semantics(
                liveRegion: _problem != null,
                child: Text(
                  _problem == null
                      ? '${fileSize(draft.data.length, strings)} · ${strings.cleaned}'
                      : explain(_problem!, strings),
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
            const Divider(),
            Padding(
              padding: const EdgeInsets.fromLTRB(16, 8, 8, 8),
              child: Row(
                children: [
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
                    onPressed: _sending ? null : () => unawaited(_send()),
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
