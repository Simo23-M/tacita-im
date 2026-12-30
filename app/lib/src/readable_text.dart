import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

/// Text to read, which can also be selected and copied.
class ReadableText extends StatelessWidget {
  ReadableText(String text, {TextStyle? style, Key? key})
    : this.rich(
        TextSpan(text: text),
        style: style,
        key: key,
      );

  const ReadableText.rich(
    this.span, {
    this.style,
    this.offers = const {},
    super.key,
  });

  final TextSpan span;
  final TextStyle? style;

  /// Offered beside copying: names, and what they do at a point of the screen.
  final Map<String, void Function(Offset)> offers;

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
          child: Text.rich(span, style: style),
        )
      : SelectableText.rich(
          span,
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
      for (final MapEntry(key: label, value: action) in offers.entries)
        ContextMenuButtonItem(
          label: label,
          onPressed: () {
            hide();
            action(anchors.primaryAnchor);
          },
        ),
      ...usual,
    ],
  );
}
