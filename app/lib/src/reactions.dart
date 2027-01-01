import 'package:material_ui/material_ui.dart';

import '../l10n/strings.dart';
import 'rust/api.dart';
import 'theme.dart';

/// Those at hand.
const quickEmoji = ['👍', '❤️', '😂', '😮', '😢', '🙏'];

const _moreEmoji = [
  '👎', '👏', '🙌', '👌', '🤝', '💪', '🤞', '✌️', //
  '👋', '🔥', '🎉', '✨', '💯', '✅', '❌', '❓',
  '😀', '😅', '🤣', '😊', '😍', '😘', '😎', '🤩',
  '🤔', '😐', '🙄', '😴', '😬', '😭', '😡', '🤯',
  '😱', '🥳', '🤗', '🤦', '🤷', '👀', '💔', '🧡',
  '💚', '💙', '💜', '🖤', '🌹', '☕', '🍕', '🍻',
];

/// The emoji that people have put on a message. Touching one puts the same, or takes it off.
class ReactionsView extends StatelessWidget {
  const ReactionsView(
    this.reactions, {
    required this.other,
    required this.onReact,
    super.key,
  });

  final List<Reaction> reactions;

  /// Who is on the other side, in a chat between two people.
  final String other;

  /// Called with an empty text to take it off. Missing if nothing can be done.
  final void Function(String emoji)? onReact;

  String _people(Reaction reaction, Strings strings) => [
    if (reaction.yours) strings.you,
    if (reaction.people.isNotEmpty)
      ...reaction.people
    else if (!reaction.yours || reaction.count > 1)
      other,
  ].join(', ');

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final colors = Theme.of(context).colorScheme;
    final onReact = this.onReact;
    return Wrap(
      spacing: 4,
      runSpacing: 4,
      children: [
        for (final reaction in reactions)
          Tooltip(
            message: _people(reaction, strings),
            excludeFromSemantics: true,
            child: Semantics(
              button: onReact != null,
              selected: reaction.yours,
              label: strings.reactionBy(
                reaction.emoji,
                _people(reaction, strings),
              ),
              excludeSemantics: true,
              onTap: onReact == null
                  ? null
                  : () => onReact(reaction.yours ? '' : reaction.emoji),
              child: Material(
                shape: StadiumBorder(
                  side: BorderSide(
                    color: reaction.yours ? colors.primary : colors.outline,
                  ),
                ),
                color: reaction.yours
                    ? Palette.of(context).sent
                    : colors.surface,
                clipBehavior: Clip.antiAlias,
                child: InkWell(
                  onTap: onReact == null
                      ? null
                      : () => onReact(reaction.yours ? '' : reaction.emoji),
                  child: Padding(
                    padding: const EdgeInsets.symmetric(
                      horizontal: 9,
                      vertical: 4,
                    ),
                    child: Text(
                      reaction.count > 1
                          ? '${reaction.emoji} ${reaction.count}'
                          : reaction.emoji,
                      style: const TextStyle(fontSize: 14),
                    ),
                  ),
                ),
              ),
            ),
          ),
      ],
    );
  }
}

/// An emoji to touch.
class EmojiButton extends StatelessWidget {
  const EmojiButton(
    this.emoji, {
    required this.onTap,
    this.chosen = false,
    super.key,
  });

  final String emoji;
  final bool chosen;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) => Semantics(
    label: emoji,
    button: true,
    selected: chosen,
    excludeSemantics: true,
    onTap: onTap,
    child: InkResponse(
      onTap: onTap,
      radius: 22,
      child: Container(
        width: 40,
        height: 40,
        alignment: Alignment.center,
        decoration: BoxDecoration(
          shape: BoxShape.circle,
          color: chosen ? Palette.of(context).sent : null,
        ),
        // At the same size for everyone, or the row would not fit.
        child: Text(
          emoji,
          textScaler: TextScaler.noScaling,
          style: const TextStyle(fontSize: 22),
        ),
      ),
    ),
  );
}

/// All those that can be chosen. Null if none is.
Future<String?> chooseEmoji(BuildContext context) => showDialog<String>(
  context: context,
  builder: (context) => AlertDialog(
    title: Text(Strings.of(context).react),
    scrollable: true,
    content: Wrap(
      children: [
        for (final emoji in const [...quickEmoji, ..._moreEmoji])
          EmojiButton(emoji, onTap: () => Navigator.pop(context, emoji)),
      ],
    ),
    actions: [
      TextButton(
        onPressed: () => Navigator.pop(context),
        child: Text(Strings.of(context).cancel),
      ),
    ],
  ),
);
