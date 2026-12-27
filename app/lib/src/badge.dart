import 'package:material_ui/material_ui.dart';

import '../l10n/strings.dart';
import 'rust/api.dart';
import 'theme.dart';

/// What Tacita can vouch for about who is on the other side, or nothing. Never about a
/// name: anyone can call themselves anything.
class ChatBadge extends StatelessWidget {
  const ChatBadge(this.chat, {super.key});

  final ChatSummary chat;

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    return switch (chat.company) {
      Company(:final domain, proven: true) => _Mark(
        Icons.storefront,
        strings.companyBadge(domain),
      ),
      Company(:final domain) => _Mark(
        Icons.storefront_outlined,
        strings.companyOld(domain),
        faded: true,
      ),
      null when chat.verified => const VerifiedBadge(),
      null => const SizedBox.shrink(),
    };
  }
}

/// This device's owner has compared the codes with them.
class VerifiedBadge extends StatelessWidget {
  const VerifiedBadge({super.key});

  @override
  Widget build(BuildContext context) =>
      _Mark(Icons.verified_user_outlined, Strings.of(context).verified);
}

class _Mark extends StatelessWidget {
  const _Mark(this.icon, this.label, {this.faded = false});

  final IconData icon;
  final String label;
  final bool faded;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsetsDirectional.only(start: 6),
    child: Tooltip(
      message: label,
      child: Icon(
        icon,
        size: 18,
        color: faded
            ? Palette.of(context).muted
            : Theme.of(context).colorScheme.primary,
        semanticLabel: label,
      ),
    ),
  );
}

/// The title of a chat in one line. A domain gets smaller instead of losing its end.
class ChatTitleText extends StatelessWidget {
  const ChatTitleText(this.chat, this.title, {this.style, super.key});

  final ChatSummary? chat;
  final String title;
  final TextStyle? style;

  @override
  Widget build(BuildContext context) =>
      chat?.company != null && chat!.name.isEmpty
      ? DomainText(title, style: style)
      : Text(title, maxLines: 1, overflow: TextOverflow.ellipsis, style: style);
}

class DomainText extends StatelessWidget {
  const DomainText(this.domain, {this.style, super.key});

  final String domain;
  final TextStyle? style;

  @override
  Widget build(BuildContext context) => FittedBox(
    fit: BoxFit.scaleDown,
    alignment: AlignmentDirectional.centerStart,
    child: Text(shortDomain(domain), style: style),
  );
}

/// A domain for a narrow space. The end stays, because that is who owns it: a long
/// `bank.example.evil.example` must not look like `bank.example`.
String shortDomain(String domain) =>
    domain.length <= 32 ? domain : '…${domain.substring(domain.length - 31)}';
