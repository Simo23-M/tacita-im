import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

/// Text to read, which can also be selected and copied.
class ReadableText extends StatelessWidget {
  const ReadableText(this.text, {this.style, super.key});

  final String text;
  final TextStyle? style;

  @override
  Widget build(BuildContext context) => kIsWeb
      // In a page the other one is a field without a value for screen readers.
      ? SelectionArea(child: Text(text, style: style))
      : SelectableText(text, style: style);
}
