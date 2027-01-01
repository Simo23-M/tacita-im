import 'dart:async';
import 'dart:math';

import 'package:material_ui/material_ui.dart';

import '../l10n/strings.dart';
import 'rust/api.dart';
import 'theme.dart';

/// The answers to a question, to choose from and with what everyone has chosen.
class PollView extends StatefulWidget {
  const PollView(
    this.poll, {
    required this.other,
    required this.onVote,
    super.key,
  });

  final Poll poll;

  /// Who is on the other side, in a chat between two people.
  final String other;

  /// Called with the places of all that is chosen now. Missing if one cannot vote.
  final Future<void> Function(List<int> choices)? onVote;

  @override
  State<PollView> createState() => _PollViewState();
}

class _PollViewState extends State<PollView> {
  /// Each vote says all that is chosen, so the next one waits to know what that is.
  bool _voting = false;

  Future<void> _choose(int place) async {
    if (_voting) return;
    final Poll(:options, :multiple) = widget.poll;
    final choices = [
      for (final (index, option) in options.indexed)
        if (index == place ? !option.yours : multiple && option.yours) index,
    ];
    _voting = true;
    try {
      await widget.onVote!(choices);
    } finally {
      _voting = false;
    }
  }

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final muted = Palette.of(context).muted;
    final Poll(:options, :multiple, :voters) = widget.poll;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          multiple ? strings.pollMany : strings.pollOne,
          style: TextStyle(color: muted, fontSize: 13),
        ),
        const SizedBox(height: 4),
        for (final (place, option) in options.indexed)
          _Option(
            option,
            multiple: multiple,
            share: option.count / max(voters, 1),
            onTap: widget.onVote == null
                ? null
                : () => unawaited(_choose(place)),
          ),
        if (voters > 0)
          TextButton(
            style: TextButton.styleFrom(
              padding: EdgeInsets.zero,
              visualDensity: VisualDensity.compact,
            ),
            onPressed: () => unawaited(_showVotes()),
            child: Text(strings.pollVoters(voters)),
          )
        else
          Padding(
            padding: const EdgeInsets.symmetric(vertical: 6),
            child: Text(
              strings.pollNobody,
              style: TextStyle(color: muted, fontSize: 13),
            ),
          ),
      ],
    );
  }

  Future<void> _showVotes() => showDialog<void>(
    context: context,
    builder: (context) {
      final strings = Strings.of(context);
      return AlertDialog(
        title: Text(strings.pollVotes),
        scrollable: true,
        content: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            for (final option in widget.poll.options)
              if (option.count > 0) ...[
                Text(
                  option.text,
                  style: const TextStyle(fontWeight: FontWeight.w600),
                ),
                Padding(
                  padding: const EdgeInsets.only(top: 2, bottom: 16),
                  child: Text(
                    [
                      if (option.yours) strings.you,
                      if (option.people.isNotEmpty)
                        ...option.people
                      else if (option.count > (option.yours ? 1 : 0))
                        widget.other,
                    ].join(', '),
                  ),
                ),
              ],
          ],
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(context),
            child: Text(strings.close),
          ),
        ],
      );
    },
  );
}

class _Option extends StatelessWidget {
  const _Option(
    this.option, {
    required this.multiple,
    required this.share,
    required this.onTap,
  });

  final PollOption option;
  final bool multiple;

  /// Of all those who have voted, how many have chosen this.
  final double share;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).colorScheme;
    final yours = option.yours;
    return Semantics(
      checked: yours,
      inMutuallyExclusiveGroup: !multiple,
      label: Strings.of(context).pollOption(option.text, option.count),
      excludeSemantics: true,
      onTap: onTap,
      child: InkWell(
        borderRadius: BorderRadius.circular(8),
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.symmetric(vertical: 8),
          child: Row(
            children: [
              Icon(
                switch ((multiple, yours)) {
                  (true, true) => Icons.check_box,
                  (true, false) => Icons.check_box_outline_blank,
                  (false, true) => Icons.radio_button_checked,
                  (false, false) => Icons.radio_button_unchecked,
                },
                size: 22,
                color: yours ? colors.primary : Palette.of(context).muted,
              ),
              const SizedBox(width: 10),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Row(
                      children: [
                        Expanded(
                          child: Text(
                            option.text,
                            style: const TextStyle(fontSize: 16),
                          ),
                        ),
                        const SizedBox(width: 8),
                        Text('${option.count}'),
                      ],
                    ),
                    const SizedBox(height: 4),
                    LinearProgressIndicator(
                      value: share,
                      minHeight: 4,
                      borderRadius: BorderRadius.circular(2),
                      color: colors.primary,
                      backgroundColor: colors.outline.withValues(alpha: 0.3),
                    ),
                  ],
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
