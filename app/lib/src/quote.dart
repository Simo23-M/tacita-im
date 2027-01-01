import 'dart:async';

import 'package:flutter/gestures.dart';
import 'package:flutter/semantics.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../l10n/strings.dart';
import 'file_view.dart';
import 'rust/api.dart';
import 'theme.dart';

/// The message that another one answers, or is about to, in two lines.
class QuoteView extends StatelessWidget {
  const QuoteView(this.quote, {required this.other, this.onOpen, super.key});

  final Quote quote;

  /// Who is on the other side, in a chat between two people.
  final String other;

  /// Goes to the message, if it is still there.
  final void Function(int number)? onOpen;

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final muted = Palette.of(context).muted;
    final accent = Theme.of(context).colorScheme.primary;
    final number = quote.number;
    final known = number != null;
    final view = Container(
      padding: const EdgeInsetsDirectional.only(start: 10),
      decoration: BoxDecoration(
        border: BorderDirectional(start: BorderSide(color: accent, width: 2)),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        mainAxisSize: MainAxisSize.min,
        children: [
          if (known)
            Text(
              quote.outgoing ? strings.you : quote.author ?? other,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: TextStyle(
                color: accent,
                fontSize: 13,
                fontWeight: FontWeight.w600,
              ),
            ),
          Text(
            known ? _said(strings) : strings.quoteMissing,
            maxLines: 2,
            overflow: TextOverflow.ellipsis,
            style: TextStyle(color: muted, fontSize: 14),
          ),
        ],
      ),
    );
    final onOpen = this.onOpen;
    if (onOpen == null || number == null) return view;
    return Semantics(
      button: true,
      hint: strings.quoteOpen,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: () => onOpen(number),
        child: MouseRegion(cursor: SystemMouseCursors.click, child: view),
      ),
    );
  }

  String _said(Strings strings) => switch (quote) {
    Quote(once: true) => strings.oncePhoto,
    Quote(text: '', :final file?) => describeFile(file, strings),
    _ => quote.text.replaceAll('\n', ' '),
  };
}

/// What a message will look like in the one that answers it.
Quote quoteOf(ChatMessage message) => Quote(
  number: message.number,
  author: message.author,
  outgoing: message.outgoing,
  text: message.text.isEmpty ? message.file?.name ?? '' : message.text,
  file: message.file?.kind,
  once: message.spent || message.file?.once != null,
);

/// Answers a message by dragging it a little with a finger, and shows what else can be done
/// after pressing it for a while, or with the other button of a mouse.
class Answerable extends StatefulWidget {
  const Answerable({
    required this.onAnswer,
    required this.onMenu,
    required this.child,
    super.key,
  });

  /// Missing if this message cannot be answered.
  final VoidCallback? onAnswer;

  /// Asks for the menu at this point of the screen.
  final void Function(Offset) onMenu;
  final Widget child;

  @override
  State<Answerable> createState() => _AnswerableState();
}

class _AnswerableState extends State<Answerable> {
  static const _enough = 56.0;

  double _dragged = 0;

  void _end({required bool answer}) {
    final answered = answer && _dragged >= _enough;
    setState(() => _dragged = 0);
    if (answered) widget.onAnswer!();
  }

  /// For those who do not point at the screen.
  void _menuInMiddle() {
    final box = context.findRenderObject()! as RenderBox;
    widget.onMenu(box.localToGlobal(box.size.center(Offset.zero)));
  }

  @override
  Widget build(BuildContext context) {
    final onAnswer = widget.onAnswer;
    final strings = Strings.of(context);
    return Semantics(
      customSemanticsActions: {
        CustomSemanticsAction(label: strings.reply): ?onAnswer,
        CustomSemanticsAction(label: strings.messageMenu): _menuInMiddle,
      },
      child: GestureDetector(
        behavior: HitTestBehavior.translucent,
        excludeFromSemantics: true,
        onLongPressStart: (press) {
          unawaited(HapticFeedback.selectionClick());
          widget.onMenu(press.globalPosition);
        },
        onSecondaryTapUp: (tap) => widget.onMenu(tap.globalPosition),
        child: Stack(
          alignment: AlignmentDirectional.centerStart,
          children: [
            // First, to keep its place and its state when the others come and go.
            Transform.translate(
              offset: Offset(_dragged, 0),
              child: widget.child,
            ),
            if (_dragged > 0)
              Opacity(
                opacity: (_dragged / _enough).clamp(0, 1),
                child: Icon(Icons.reply, color: Palette.of(context).muted),
              ),
            // Above the text, which would otherwise take a quick movement for a
            // selection. What it does not want goes through it.
            if (onAnswer != null)
              Positioned.fill(
                child: RawGestureDetector(
                  behavior: HitTestBehavior.translucent,
                  excludeFromSemantics: true,
                  gestures: {_Drag: _drag},
                ),
              ),
          ],
        ),
      ),
    );
  }

  GestureRecognizerFactory get _drag =>
      GestureRecognizerFactoryWithHandlers<_Drag>(
        _Drag.new,
        (drag) => drag
          ..onUpdate = ((details) => setState(
            () => _dragged = (_dragged + details.delta.dx).clamp(
              0,
              _enough * 1.25,
            ),
          ))
          ..onEnd = ((_) => _end(answer: true))
          ..onCancel = (() => _end(answer: false)),
      );
}

/// With a finger, and before the text below takes it for a selection.
class _Drag extends HorizontalDragGestureRecognizer {
  _Drag() : super(supportedDevices: const {PointerDeviceKind.touch}) {
    gestureSettings = const DeviceGestureSettings(touchSlop: 12);
  }

  /// What the screen says would take the place of this.
  @override
  set gestureSettings(DeviceGestureSettings? settings) =>
      super.gestureSettings = const DeviceGestureSettings(touchSlop: 12);
}
