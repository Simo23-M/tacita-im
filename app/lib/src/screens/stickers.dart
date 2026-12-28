import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../media_image.dart';
import '../model.dart';
import '../problem.dart';
import '../rust/api.dart';
import '../system.dart';
import '../theme.dart';

/// The stickers of this person. Returns the one to send, if any.
Future<int?> chooseSticker(BuildContext context) => showModalBottomSheet<int>(
  context: context,
  showDragHandle: true,
  isScrollControlled: true,
  backgroundColor: Theme.of(context).colorScheme.surface,
  constraints: const BoxConstraints(maxWidth: 560, maxHeight: 480),
  builder: (_) => const _Stickers(),
);

class _Stickers extends StatefulWidget {
  const _Stickers();

  @override
  State<_Stickers> createState() => _StickersState();
}

class _StickersState extends State<_Stickers> {
  List<Sticker>? _stickers;
  bool _adding = false;
  Object? _problem;

  Tacita get _tacita => ModelScope.read(context).tacita;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (_stickers == null) unawaited(_load());
  }

  /// Does something and reads the stickers again. Problems are shown here, above the
  /// screen that this covers.
  Future<void> _run(Future<void> Function(Tacita) action) async {
    final tacita = _tacita;
    Object? problem;
    try {
      await action(tacita);
    } catch (error) {
      problem = error;
    }
    try {
      final stickers = await tacita.stickers();
      if (mounted) setState(() => _stickers = stickers);
    } catch (error) {
      problem = error;
    }
    if (mounted) setState(() => _problem = problem);
  }

  Future<void> _load() => _run((_) async {});

  Future<void> _add(System system) async {
    setState(() => _adding = true);
    await _run((tacita) async {
      final data = await system.pick();
      if (data == null) return;
      await tacita.addSticker(
        draft: await prepare(tacita, data, purpose: PictureUse.sticker),
      );
    });
    if (mounted) setState(() => _adding = false);
  }

  Future<void> _remove(Sticker sticker) async {
    final strings = Strings.of(context);
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        title: Text(strings.removeSticker),
        content: Text(strings.removeStickerBody),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(context),
            child: Text(strings.cancel),
          ),
          TextButton(
            onPressed: () => Navigator.pop(context, true),
            child: Text(strings.removeIt),
          ),
        ],
      ),
    );
    if (confirmed != true || !mounted) return;
    await _run((tacita) => tacita.forgetSticker(id: sticker.id));
  }

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final stickers = _stickers ?? const [];
    final problem = _problem;
    final system = ModelScope.read(context).system;
    if (_stickers == null && problem == null) {
      return const SizedBox(height: 200);
    }
    return SafeArea(
      child: CustomScrollView(
        shrinkWrap: true,
        slivers: [
          SliverPadding(
            padding: const EdgeInsets.fromLTRB(24, 0, 24, 16),
            sliver: SliverToBoxAdapter(
              child: Semantics(
                liveRegion: problem != null,
                child: Text(
                  problem != null
                      ? explain(problem, strings)
                      : stickers.isEmpty
                      ? strings.noStickers
                      : strings.stickersHelp,
                  style: TextStyle(
                    color: problem == null
                        ? Palette.of(context).muted
                        : Theme.of(context).colorScheme.error,
                  ),
                ),
              ),
            ),
          ),
          SliverPadding(
            padding: const EdgeInsets.fromLTRB(16, 0, 16, 16),
            sliver: SliverGrid.extent(
              maxCrossAxisExtent: 104,
              children: [
                if (system != null)
                  IconButton(
                    tooltip: strings.addSticker,
                    icon: const Icon(Icons.add),
                    onPressed: _adding ? null : () => unawaited(_add(system)),
                  ),
                for (final sticker in stickers)
                  Semantics(
                    label: strings.sticker,
                    button: true,
                    child: InkWell(
                      borderRadius: BorderRadius.circular(12),
                      onTap: () => Navigator.pop(context, sticker.id),
                      onLongPress: () => unawaited(_remove(sticker)),
                      onSecondaryTap: () => unawaited(_remove(sticker)),
                      child: Padding(
                        padding: const EdgeInsets.all(8),
                        child: Image(
                          image: MediaImage.sticker(
                            _tacita,
                            sticker.id,
                            side: 240,
                          ),
                          excludeFromSemantics: true,
                        ),
                      ),
                    ),
                  ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}
