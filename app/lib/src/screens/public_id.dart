import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../confirm.dart';
import '../layout.dart';
import '../model.dart';
import '../qr_view.dart';
import '../rust/api.dart';
import '../theme.dart';
import 'new_chat.dart';
import 'relays.dart';

/// Lets anyone write to this device without an invite, if its owner wants.
class PublicIdScreen extends StatefulWidget {
  const PublicIdScreen({super.key});

  @override
  State<PublicIdScreen> createState() => _PublicIdScreenState();
}

class _PublicIdScreenState extends State<PublicIdScreen> with Submitting {
  final _relay = TextEditingController();
  bool _loading = false;
  bool _loaded = false;
  bool _copied = false;

  /// The id as text and as a picture, if there is one.
  String? _id;
  QrCode? _picture;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (_loading) return;
    _loading = true;
    unawaited(submit(_load));
  }

  @override
  void dispose() {
    _relay.dispose();
    super.dispose();
  }

  Future<void> _load(AppModel model) async {
    _picture = await model.tacita.publicIdQr();
    _id = await model.tacita.publicId();
    _copied = false;
    _loaded = true;
  }

  Future<void> _create() => submit((model) async {
    await model.tacita.createPublicId(relay: _relay.text);
    await _load(model);
  });

  Future<void> _replace(Strings strings) async {
    if (!await _confirm(strings.replaceId, strings.replaceIdBody)) return;
    await _create();
  }

  Future<void> _delete(Strings strings) async {
    if (!await _confirm(strings.deleteId, strings.deleteIdBody)) return;
    await submit((model) async {
      await model.tacita.deletePublicId();
      await _load(model);
    });
  }

  Future<bool> _confirm(String action, String body) async =>
      await confirm(context, title: action, body: body, action: action) &&
      mounted;

  Future<void> _copy(String id) async {
    await Clipboard.setData(ClipboardData(text: id));
    if (mounted) setState(() => _copied = true);
  }

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final muted = TextStyle(color: Palette.of(context).muted);
    final model = ModelScope.of(context);
    final system = model.system;
    // A user always has one, on the global relay.
    final global = model.user != UserState.unneeded;
    return Scaffold(
      appBar: AppBar(title: Text(strings.publicId)),
      body: SafeArea(
        child: PageList(
          children: [
            if (_id case final id?) ...[
              Text(strings.publicIdBody, style: muted),
              const SizedBox(height: 12),
              Text(strings.publicIdOn, style: muted),
              const SizedBox(height: 24),
              if (_picture case final picture?) ...[
                Center(
                  child: ConstrainedBox(
                    constraints: const BoxConstraints(maxWidth: 320),
                    child: ClipRRect(
                      borderRadius: BorderRadius.circular(12),
                      child: QrView(picture, label: strings.publicIdQr),
                    ),
                  ),
                ),
                const SizedBox(height: 24),
              ],
              if (system != null && system.canShare) ...[
                FilledButton(
                  onPressed: () =>
                      unawaited(system.share(strings.publicIdMessage(id))),
                  child: Text(strings.share),
                ),
                const SizedBox(height: 12),
              ],
              OutlinedButton(
                onPressed: () => unawaited(_copy(id)),
                child: Text(_copied ? strings.recordCopied : strings.copy),
              ),
              const SizedBox(height: 40),
              OutlinedButton(
                onPressed: busy ? null : () => unawaited(_replace(strings)),
                child: Text(strings.replaceId),
              ),
              if (!global) ...[
                const SizedBox(height: 12),
                OutlinedButton(
                  onPressed: busy ? null : () => unawaited(_delete(strings)),
                  style: OutlinedButton.styleFrom(
                    foregroundColor: Theme.of(context).colorScheme.error,
                  ),
                  child: Text(strings.deleteId),
                ),
              ],
            ] else if (_loaded) ...[
              Text(strings.publicIdBody, style: muted),
              const SizedBox(height: 12),
              Text(strings.publicIdRisk, style: muted),
              if (!global) ...[const SizedBox(height: 24), RelayField(_relay)],
              const SizedBox(height: 32),
              FilledButton(
                onPressed: busy ? null : _create,
                child: Text(busy ? strings.connecting : strings.createId),
              ),
            ],
            problemText,
          ],
        ),
      ),
    );
  }
}
