import 'dart:async';

import 'package:intl/intl.dart';
import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../layout.dart';
import '../model.dart';
import '../readable_text.dart';
import '../problem.dart';
import '../rust/api.dart';
import '../theme.dart';
import 'new_chat.dart';

/// Those who have written to the public id. Their messages can be read here, and they learn
/// something only if one is accepted.
class RequestsScreen extends StatefulWidget {
  const RequestsScreen({super.key});

  @override
  State<RequestsScreen> createState() => _RequestsScreenState();
}

class _RequestsScreenState extends State<RequestsScreen> {
  /// Runs at first and whenever the model reports a change.
  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final model = ModelScope.of(context);
    if (!model.attended || !(ModalRoute.isCurrentOf(context) ?? true)) return;
    // Not now, while the screens are being built.
    scheduleMicrotask(model.markRequestsSeen);
  }

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final requests = ModelScope.of(context).requests;
    return Scaffold(
      appBar: AppBar(title: Text(strings.requests)),
      body: SafeArea(
        child: PageList(
          children: [
            Text(
              requests.isEmpty ? strings.noRequests : strings.requestsBody,
              style: TextStyle(color: Palette.of(context).muted),
            ),
            for (final request in requests) ...[
              const SizedBox(height: 24),
              _Request(request, key: ValueKey(request.id)),
            ],
          ],
        ),
      ),
    );
  }
}

class _Request extends StatelessWidget {
  const _Request(this.request, {super.key});

  final ContactRequest request;

  Future<void> _accept(BuildContext context) async {
    final navigator = Navigator.of(context);
    final chat = await showDialog<String>(
      context: context,
      builder: (_) => _AcceptDialog(request),
    );
    if (chat != null && navigator.mounted) navigator.openChat(chat);
  }

  Future<void> _refuse(BuildContext context, {required bool block}) async {
    final model = ModelScope.read(context);
    final strings = Strings.of(context);
    final messenger = ScaffoldMessenger.of(context);
    if (block) {
      final confirmed = await showDialog<bool>(
        context: context,
        builder: (context) => AlertDialog(
          title: Text(strings.blockTitle(_name(request, strings))),
          content: Text(strings.blockRequestBody),
          actions: [
            TextButton(
              onPressed: () => Navigator.of(context).pop(false),
              child: Text(strings.cancel),
            ),
            TextButton(
              onPressed: () => Navigator.of(context).pop(true),
              style: TextButton.styleFrom(
                foregroundColor: Theme.of(context).colorScheme.error,
              ),
              child: Text(strings.block),
            ),
          ],
        ),
      );
      if (confirmed != true) return;
    }
    try {
      await model.tacita.refuseRequest(id: request.id, block: block);
    } catch (error) {
      messenger.showSnackBar(SnackBar(content: Text(explain(error, strings))));
    }
    await model.reload();
  }

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final locale = Localizations.localeOf(context).toString();
    final time = DateTime.fromMillisecondsSinceEpoch(request.time * 1000);
    return Container(
      padding: const EdgeInsets.all(16),
      decoration: BoxDecoration(
        color: Palette.of(context).received,
        borderRadius: BorderRadius.circular(16),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            _name(request, strings),
            style: const TextStyle(fontSize: 17, fontWeight: FontWeight.w600),
          ),
          Text(
            DateFormat.MMMd(locale).add_Hm().format(time),
            style: TextStyle(color: Palette.of(context).muted, fontSize: 13),
          ),
          const SizedBox(height: 12),
          ReadableText(
            request.text,
            style: const TextStyle(fontSize: 16, height: 1.35),
          ),
          const SizedBox(height: 16),
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              FilledButton(
                style: FilledButton.styleFrom(minimumSize: const Size(0, 44)),
                onPressed: () => unawaited(_accept(context)),
                child: Text(strings.accept),
              ),
              TextButton(
                onPressed: () => unawaited(_refuse(context, block: false)),
                child: Text(strings.delete),
              ),
              TextButton(
                onPressed: () => unawaited(_refuse(context, block: true)),
                child: Text(strings.block),
              ),
            ],
          ),
        ],
      ),
    );
  }
}

String _name(ContactRequest request, Strings strings) =>
    request.name.isEmpty ? strings.unnamed : request.name;

class _AcceptDialog extends StatefulWidget {
  const _AcceptDialog(this.request);

  final ContactRequest request;

  @override
  State<_AcceptDialog> createState() => _AcceptDialogState();
}

class _AcceptDialogState extends State<_AcceptDialog> with Submitting {
  final _yourName = TextEditingController();
  bool _proposed = false;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (_proposed) return;
    _proposed = true;
    unawaited(propose(ModelScope.of(context).tacita.lastName, _yourName));
  }

  @override
  void dispose() {
    _yourName.dispose();
    super.dispose();
  }

  Future<void> _accept() => submit((model) async {
    final chat = await model.tacita.acceptRequest(
      id: widget.request.id,
      yourName: _yourName.text,
    );
    await model.reload();
    if (mounted) Navigator.of(context).pop(chat);
  });

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    return AlertDialog(
      title: Text(strings.acceptTitle(_name(widget.request, strings))),
      scrollable: true,
      content: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        mainAxisSize: MainAxisSize.min,
        children: [
          Text(strings.acceptBody),
          const SizedBox(height: 24),
          NameField.yours(_yourName, strings),
          problemText,
        ],
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.of(context).pop(),
          child: Text(strings.cancel),
        ),
        TextButton(
          onPressed: busy ? null : _accept,
          child: Text(strings.accept),
        ),
      ],
    );
  }
}
