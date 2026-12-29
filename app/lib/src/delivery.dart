import 'package:material_ui/material_ui.dart';

import '../l10n/strings.dart';
import 'rust/api.dart';
import 'theme.dart';

/// How far a message of this device's owner has gone. A clock until it leaves, then a ring,
/// empty while only the relay has it and full once the other device does.
///
/// Nothing where nobody says that it has arrived, as in groups.
class DeliveryMark extends StatelessWidget {
  const DeliveryMark(this.message, {super.key});

  final ChatMessage message;

  static bool isShownFor(ChatMessage message) =>
      message.waiting || message.arrived != null;

  static String describe(ChatMessage message, Strings strings) =>
      switch (message) {
        ChatMessage(waiting: true) => strings.waiting,
        ChatMessage(arrived: true) => strings.deliveryArrived,
        _ => strings.deliverySent,
      };

  @override
  Widget build(BuildContext context) {
    final muted = Palette.of(context).muted;
    final label = describe(message, Strings.of(context));
    if (message.waiting) {
      return Icon(Icons.schedule, size: 13, color: muted, semanticLabel: label);
    }
    final arrived = message.arrived ?? false;
    final accent = Theme.of(context).colorScheme.primary;
    return Semantics(
      label: label,
      child: Padding(
        padding: const EdgeInsets.all(2),
        child: AnimatedContainer(
          duration: const Duration(milliseconds: 200),
          width: 9,
          height: 9,
          decoration: BoxDecoration(
            shape: BoxShape.circle,
            color: arrived ? accent : accent.withValues(alpha: 0),
            border: Border.all(color: arrived ? accent : muted, width: 1.4),
          ),
        ),
      ),
    );
  }
}
