import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../file_view.dart';
import '../layout.dart';
import '../media_image.dart';
import '../model.dart';
import '../rust/api.dart';
import '../system.dart';
import '../theme.dart';
import '../wallpaper.dart';

/// Chooses what is behind the messages of one chat.
class WallpaperScreen extends StatefulWidget {
  const WallpaperScreen({required this.id, super.key});

  final String id;

  @override
  State<WallpaperScreen> createState() => _WallpaperScreenState();
}

class _WallpaperScreenState extends State<WallpaperScreen> {
  bool _working = false;

  Future<void> _change(Future<void> Function(Tacita) change) async {
    if (_working) return;
    final model = ModelScope.read(context);
    setState(() => _working = true);
    final done = await attempt(context, () => change(model.tacita));
    if (done) await model.reload();
    if (mounted) setState(() => _working = false);
  }

  Future<void> _choose(Design? design) => _change(
    (tacita) => tacita.setWallpaper(chat: widget.id, design: design?.name),
  );

  Future<void> _choosePhoto(System system) => _change((tacita) async {
    final data = await system.pick();
    if (data == null) return;
    final made = await prepare(tacita, data, purpose: PictureUse.wallpaper);
    await tacita.setWallpaperPhoto(chat: widget.id, photo: made.data);
  });

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final model = ModelScope.of(context);
    final chat = model.chat(widget.id);
    final free = chat != null && !_working;
    final design = Design.of(chat?.wallpaper);
    final photo = chat?.wallpaper?.photo != null;
    return Scaffold(
      appBar: AppBar(title: Text(strings.wallpaper)),
      body: SafeArea(
        child: PageList(
          children: [
            ClipRRect(
              borderRadius: BorderRadius.circular(24),
              child: DecoratedBox(
                decoration: BoxDecoration(color: Palette.of(context).received),
                child: SizedBox(
                  height: 240,
                  child: Backdrop(chat: chat, child: const _Sample()),
                ),
              ),
            ),
            const SizedBox(height: 16),
            Text(
              strings.wallpaperHelp,
              style: TextStyle(color: Palette.of(context).muted),
            ),
            const SizedBox(height: 16),
            if (model.system case final system?) ...[
              FilledButton.icon(
                onPressed: free ? () => unawaited(_choosePhoto(system)) : null,
                icon: const Icon(Icons.add_photo_alternate_outlined),
                label: Text(
                  photo
                      ? strings.wallpaperPhotoChange
                      : strings.wallpaperPhotoChoose,
                ),
              ),
              const SizedBox(height: 24),
            ],
            GridView.extent(
              shrinkWrap: true,
              physics: const NeverScrollableScrollPhysics(),
              maxCrossAxisExtent: 116,
              mainAxisSpacing: 12,
              crossAxisSpacing: 12,
              childAspectRatio: 0.68,
              children: [
                for (final offered in [null, ...Design.values])
                  _Offered(
                    offered,
                    chosen: !photo && design == offered,
                    onTap: free ? () => unawaited(_choose(offered)) : null,
                  ),
              ],
            ),
          ],
        ),
      ),
    );
  }
}

/// Two messages without words.
class _Sample extends StatelessWidget {
  const _Sample();

  @override
  Widget build(BuildContext context) {
    final palette = Palette.of(context);
    Widget bubble(Color color, double width, {required bool sent}) => Align(
      alignment: sent
          ? AlignmentDirectional.centerEnd
          : AlignmentDirectional.centerStart,
      child: Container(
        width: width,
        height: 44,
        margin: const EdgeInsets.symmetric(vertical: 4),
        decoration: bubbleShape(color, sent: sent),
        padding: const EdgeInsets.all(14),
        child: DecoratedBox(
          decoration: BoxDecoration(
            color: palette.muted.withValues(alpha: 0.3),
            borderRadius: BorderRadius.circular(8),
          ),
        ),
      ),
    );
    return ExcludeSemantics(
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          mainAxisAlignment: MainAxisAlignment.center,
          children: [
            bubble(palette.bubble, 190, sent: false),
            bubble(palette.sent, 150, sent: true),
            bubble(palette.bubble, 120, sent: false),
          ],
        ),
      ),
    );
  }
}

class _Offered extends StatelessWidget {
  const _Offered(this.design, {required this.chosen, required this.onTap});

  /// Null for none.
  final Design? design;
  final bool chosen;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final colors = Theme.of(context).colorScheme;
    final palette = Palette.of(context);
    final design = this.design;
    final name = design?.describe(strings) ?? strings.wallpaperNone;
    return Semantics(
      button: true,
      selected: chosen,
      label: name,
      excludeSemantics: true,
      onTap: onTap,
      child: InkWell(
        borderRadius: BorderRadius.circular(18),
        onTap: onTap,
        child: Column(
          children: [
            Expanded(
              child: Container(
                foregroundDecoration: BoxDecoration(
                  borderRadius: BorderRadius.circular(18),
                  border: Border.all(
                    color: chosen ? colors.primary : colors.outline,
                    width: chosen ? 3 : 1,
                  ),
                ),
                child: ClipRRect(
                  borderRadius: BorderRadius.circular(18),
                  child: Stack(
                    fit: StackFit.expand,
                    children: [
                      if (design == null)
                        Icon(Icons.block, color: palette.muted)
                      else
                        DesignView(design),
                      if (chosen)
                        Align(
                          alignment: AlignmentDirectional.bottomEnd,
                          child: Padding(
                            padding: const EdgeInsets.all(8),
                            child: CircleAvatar(
                              radius: 11,
                              backgroundColor: colors.primary,
                              child: Icon(
                                Icons.check,
                                size: 15,
                                color: colors.onPrimary,
                              ),
                            ),
                          ),
                        ),
                    ],
                  ),
                ),
              ),
            ),
            const SizedBox(height: 6),
            Text(
              name,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: TextStyle(
                fontSize: 13,
                fontWeight: chosen ? FontWeight.w700 : FontWeight.w500,
              ),
            ),
          ],
        ),
      ),
    );
  }
}
