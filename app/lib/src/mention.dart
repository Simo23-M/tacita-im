import 'package:material_ui/material_ui.dart';

import '../l10n/strings.dart';
import 'rust/api.dart';
import 'theme.dart';

/// A part of a text, and whether it calls someone by name.
typedef CallPart = ({String text, bool calls});

/// Finds the names that follow a `@` in a text, which together the parts always give back.
List<CallPart> findMentions(String text, List<String> names) {
  if (names.isEmpty) return [(text: text, calls: false)];
  // The longest first: `@Anna Maria` is not `@Anna`.
  final longest = names.toSet().toList()
    ..sort((a, b) => b.length.compareTo(a.length));
  final called = RegExp('@(?:${longest.map(RegExp.escape).join('|')})');
  final parts = <CallPart>[];
  var written = 0;
  for (final match in called.allMatches(text)) {
    if (match.start > written) {
      parts.add((text: text.substring(written, match.start), calls: false));
    }
    parts.add((text: match[0]!, calls: true));
    written = match.end;
  }
  if (written < text.length || parts.isEmpty) {
    parts.add((text: text.substring(written), calls: false));
  }
  return parts;
}

/// What is being written after a `@`, just before the cursor, and where it begins.
({int start, String typed})? beingCalled(TextEditingValue value) {
  final cursor = value.selection;
  if (!cursor.isValid || !cursor.isCollapsed) return null;
  final before = value.text.substring(0, cursor.start);
  final start = before.lastIndexOf('@');
  if (start < 0 || cursor.start - start > 40) return null;
  // In the middle of a word it is an address.
  if (start > 0 && !RegExp(r'[\s(]').hasMatch(before[start - 1])) return null;
  final typed = before.substring(start + 1);
  return typed.contains('\n') ? null : (start: start, typed: typed);
}

/// The members of a group that can be called with what is being written.
List<GroupMember> whomToCall(List<GroupMember> members, String typed) {
  final begin = typed.toLowerCase();
  bool begins(String name) =>
      name.toLowerCase().startsWith(begin) ||
      name.toLowerCase().contains(' $begin');
  return [
    for (final member in members)
      if (!member.you && (begins(member.mention) || begins(member.name)))
        member,
  ];
}

/// Offers those who can be called, above what is being written.
class MentionOffers extends StatelessWidget {
  const MentionOffers(this.members, {required this.onChosen, super.key});

  final List<GroupMember> members;
  final void Function(GroupMember) onChosen;

  @override
  Widget build(BuildContext context) => ConstrainedBox(
    constraints: const BoxConstraints(maxHeight: 200),
    child: ListView(
      shrinkWrap: true,
      padding: EdgeInsets.zero,
      children: [
        for (final member in members)
          ListTile(
            dense: true,
            title: Text(member.name),
            // What the others will read, if it is not what this person calls them.
            subtitle: member.mention == member.name
                ? null
                : Text(
                    Strings.of(context).mentionAs(member.mention),
                    style: TextStyle(color: Palette.of(context).muted),
                  ),
            onTap: () => onChosen(member),
          ),
      ],
    ),
  );
}
