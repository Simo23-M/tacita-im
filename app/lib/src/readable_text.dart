import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import '../l10n/strings.dart';

/// Text to read, which can also be selected and copied.
class ReadableText extends StatelessWidget {
  const ReadableText(this.text, {this.style, this.onAnswer, super.key});

  final String text;
  final TextStyle? style;

  /// Offered beside copying, if present.
  final VoidCallback? onAnswer;

  @override
  Widget build(BuildContext context) => kIsWeb
      // In a page the other one is a field without a value for screen readers.
      ? SelectionArea(
          contextMenuBuilder: (context, area) => _menu(
            context,
            area.contextMenuAnchors,
            area.contextMenuButtonItems,
            area.hideToolbar,
          ),
          child: Text(text, style: style),
        )
      : SelectableText(
          text,
          style: style,
          contextMenuBuilder: (context, field) => _menu(
            context,
            field.contextMenuAnchors,
            field.contextMenuButtonItems,
            field.hideToolbar,
          ),
        );

  Widget _menu(
    BuildContext context,
    TextSelectionToolbarAnchors anchors,
    List<ContextMenuButtonItem> usual,
    VoidCallback hide,
  ) => AdaptiveTextSelectionToolbar.buttonItems(
    anchors: anchors,
    buttonItems: [
      if (onAnswer case final onAnswer?)
        ContextMenuButtonItem(
          label: Strings.of(context).reply,
          onPressed: () {
            hide();
            onAnswer();
          },
        ),
      ...usual,
    ],
  );
}
