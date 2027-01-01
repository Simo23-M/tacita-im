import 'dart:async';

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../l10n/strings.dart';
import 'mention.dart';
import 'model.dart';

/// A part of a text, with where it leads if it is an address of the web.
typedef TextPart = ({String text, Uri? link});

final _address = RegExp(
  r'(?:https?://|www\.)[^\s<>"«»“”]+',
  caseSensitive: false,
);

/// What a browser shows is not always what was written: only plain names of sites.
final _host = RegExp(r'^[a-z0-9.-]+$');

/// Finds the addresses of the web in a text, which together the parts always give back.
List<TextPart> findLinks(String text) {
  final parts = <TextPart>[];
  var written = 0;
  for (final match in _address.allMatches(text)) {
    // Not in the middle of a word.
    if (match.start > 0 &&
        RegExp(
          r'[\p{L}\p{N}@/._-]',
          unicode: true,
        ).hasMatch(text[match.start - 1])) {
      continue;
    }
    final found = _withoutEnd(match[0]!);
    final link = _read(found);
    if (link == null) continue;
    if (match.start > written) {
      parts.add((text: text.substring(written, match.start), link: null));
    }
    parts.add((text: found, link: link));
    written = match.start + found.length;
  }
  if (written < text.length || parts.isEmpty) {
    parts.add((text: text.substring(written), link: null));
  }
  return parts;
}

/// Leaves out what belongs to the sentence around it.
String _withoutEnd(String found) {
  var end = found.length;
  while (end > 0) {
    final last = found[end - 1];
    final opened = switch (last) {
      ')' => '(',
      ']' => '[',
      '}' => '{',
      _ => null,
    };
    if (opened != null) {
      final inside = found.substring(0, end);
      // It closes something of the address itself, as on Wikipedia.
      if (opened.allMatches(inside).length >= last.allMatches(inside).length) {
        break;
      }
    } else if (!".,;:!?'’*_~…".contains(last)) {
      break;
    }
    end--;
  }
  return found.substring(0, end);
}

Uri? _read(String found) {
  final whole = found.toLowerCase().startsWith('http')
      ? found
      : 'https://$found';
  final link = Uri.tryParse(whole);
  if (link == null || !_host.hasMatch(link.host) || !link.host.contains('.')) {
    return null;
  }
  // `https://bank.example@other.example` leads to the second.
  return link.userInfo.isEmpty ? link : null;
}

/// Asks before opening an address, showing all of it: the site will know who comes.
Future<void> openLink(BuildContext context, Uri link) async {
  final strings = Strings.of(context);
  final messenger = ScaffoldMessenger.of(context);
  final system = ModelScope.read(context).system;
  final open = await showDialog<bool>(
    context: context,
    builder: (context) => AlertDialog(
      title: Text(strings.linkTitle),
      scrollable: true,
      content: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        mainAxisSize: MainAxisSize.min,
        spacing: 12,
        children: [
          Text(link.host, style: const TextStyle(fontWeight: FontWeight.w600)),
          Text('$link'),
          Text(strings.linkBody),
        ],
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.pop(context),
          child: Text(strings.cancel),
        ),
        TextButton(
          onPressed: () => Navigator.pop(context, false),
          child: Text(strings.copy),
        ),
        if (system != null)
          TextButton(
            onPressed: () => Navigator.pop(context, true),
            child: Text(strings.linkOpen),
          ),
      ],
    ),
  );
  if (open == null) return;
  if (open && await system!.openLink(link)) return;
  await Clipboard.setData(ClipboardData(text: '$link'));
  messenger
    ..hideCurrentSnackBar()
    ..showSnackBar(
      SnackBar(
        content: Text(open ? strings.linkNoBrowser : strings.linkCopied),
      ),
    );
}

/// Makes the pieces of a text whose addresses can be opened. The names of [mentions] stand
/// out where they follow a `@`.
class LinkedText extends StatefulWidget {
  const LinkedText(
    this.text, {
    required this.builder,
    this.mentions = const [],
    super.key,
  });

  final String text;
  final List<String> mentions;
  final Widget Function(BuildContext context, TextSpan span) builder;

  @override
  State<LinkedText> createState() => _LinkedTextState();
}

class _LinkedTextState extends State<LinkedText> {
  late List<TextPart> _parts;
  final _taps = <Uri, TapGestureRecognizer>{};

  @override
  void initState() {
    super.initState();
    _parts = findLinks(widget.text);
  }

  @override
  void didUpdateWidget(LinkedText old) {
    super.didUpdateWidget(old);
    if (old.text == widget.text) return;
    _forget();
    _parts = findLinks(widget.text);
  }

  void _forget() {
    for (final tap in _taps.values) {
      tap.dispose();
    }
    _taps.clear();
  }

  @override
  void dispose() {
    _forget();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final accent = Theme.of(context).colorScheme.primary;
    return widget.builder(
      context,
      TextSpan(
        children: [
          for (final (:text, :link) in _parts)
            if (link == null)
              for (final (:text, :calls) in findMentions(text, widget.mentions))
                TextSpan(
                  text: text,
                  style: calls
                      ? TextStyle(color: accent, fontWeight: FontWeight.w600)
                      : null,
                )
            else
              TextSpan(
                text: text,
                style: TextStyle(
                  color: accent,
                  decoration: TextDecoration.underline,
                  decorationColor: accent,
                ),
                recognizer: _taps[link] ??= TapGestureRecognizer()
                  ..onTap = () => unawaited(openLink(this.context, link)),
              ),
        ],
      ),
    );
  }
}
