import 'dart:async';
import 'dart:math';

import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import '../l10n/strings.dart';
import 'file_view.dart';
import 'model.dart';
import 'player.dart';
import 'rust/api.dart';
import 'theme.dart';

/// Minutes and seconds.
String describeDuration(Duration duration) {
  final seconds = duration.inSeconds;
  return '${seconds ~/ 60}:${'${seconds % 60}'.padLeft(2, '0')}';
}

/// Plays, or pauses if it is already playing.
Future<void> toggle(
  BuildContext context,
  Player player,
  Object what,
  Future<Uint8List> Function() read,
) async {
  if (player.playing == what && player.running) return player.pause();
  await attempt(context, () => player.play(what, read));
}

class PlayButton extends StatelessWidget {
  const PlayButton({
    required this.running,
    required this.onPressed,
    this.color,
    super.key,
  });

  final bool running;
  final VoidCallback? onPressed;
  final Color? color;

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    return IconButton(
      tooltip: running ? strings.pause : strings.play,
      icon: Icon(running ? Icons.pause : Icons.play_arrow),
      color: color,
      onPressed: onPressed,
    );
  }
}

/// How loud a voice is over time. What has been heard has another colour.
class Bars extends StatelessWidget {
  const Bars(this.levels, {this.heard = 0, this.color, super.key});

  /// From 0 to 255.
  final List<int> levels;

  /// From 0 to 1.
  final double heard;

  /// Of what has been heard.
  final Color? color;

  @override
  Widget build(BuildContext context) => CustomPaint(
    size: const Size(double.infinity, 28),
    painter: _BarsPainter(
      levels,
      heard,
      color ?? Theme.of(context).colorScheme.primary,
      Palette.of(context).muted.withValues(alpha: 0.5),
    ),
  );
}

class _BarsPainter extends CustomPainter {
  _BarsPainter(this.levels, this.heard, this.before, this.after);

  final List<int> levels;
  final double heard;
  final Color before;
  final Color after;

  @override
  void paint(Canvas canvas, Size size) {
    final step = size.width / max(levels.length, 1);
    final width = min(step * 0.6, 3.0);
    for (final (index, level) in levels.indexed) {
      // Silence is a dot, and not nothing.
      final height = max(level / 255 * size.height, width);
      canvas.drawRRect(
        RRect.fromRectAndRadius(
          Rect.fromCenter(
            center: Offset((index + 0.5) * step, size.height / 2),
            width: width,
            height: height,
          ),
          Radius.circular(width / 2),
        ),
        Paint()
          ..color = (index + 0.5) / levels.length <= heard ? before : after,
      );
    }
  }

  @override
  bool shouldRepaint(_BarsPainter old) =>
      old.heard != heard ||
      old.levels != levels ||
      old.before != before ||
      old.after != after;
}

/// A voice in a chat.
class VoiceView extends StatelessWidget {
  const VoiceView(this.file, {super.key});

  static const size = Size(260, 52);

  final ChatFile file;

  @override
  Widget build(BuildContext context) {
    final model = ModelScope.read(context);
    final player = model.system?.player;
    final strings = Strings.of(context);
    if (!file.playable) {
      final waiting = file.state == FileState.fetching;
      return _row(
        context,
        button: waiting
            ? const Padding(
                padding: EdgeInsets.all(12),
                child: SizedBox.square(
                  dimension: 24,
                  child: CircularProgressIndicator(strokeWidth: 2.5),
                ),
              )
            : IconButton(
                tooltip: file.state == FileState.gone
                    ? strings.fileGone
                    : strings.download,
                icon: Icon(
                  file.state == FileState.gone ? Icons.refresh : Icons.download,
                ),
                onPressed: () => unawaited(fetchFile(context, file)),
              ),
      );
    }
    if (player == null) return _row(context);
    return ListenableBuilder(
      listenable: player,
      builder: (context, _) {
        final playing = player.playing == file.message;
        final total = player.duration.inMilliseconds;
        void seek(double x, double width) {
          if (!playing || total == 0) return;
          final at = (x / width).clamp(0.0, 1.0) * total;
          unawaited(player.seek(Duration(milliseconds: at.round())));
        }

        return _row(
          context,
          button: PlayButton(
            running: playing && player.running,
            onPressed: () => unawaited(
              toggle(context, player, file.message, () => file.read(model)),
            ),
          ),
          heard: playing && total > 0
              ? player.position.inMilliseconds / total
              : 0,
          position: playing ? player.position : null,
          onSeek: seek,
        );
      },
    );
  }

  Widget _row(
    BuildContext context, {
    Widget button = const SizedBox(width: 12),
    double heard = 0,
    Duration? position,
    void Function(double x, double width)? onSeek,
  }) => Semantics(
    container: true,
    label: Strings.of(context).voice,
    child: SizedBox.fromSize(
      size: size,
      child: Row(
        children: [
          button,
          Expanded(
            child: LayoutBuilder(
              builder: (context, constraints) => GestureDetector(
                behavior: HitTestBehavior.opaque,
                excludeFromSemantics: true,
                onTapDown: (details) => onSeek?.call(
                  details.localPosition.dx,
                  constraints.maxWidth,
                ),
                child: Bars(file.preview, heard: heard),
              ),
            ),
          ),
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: 10),
            child: Text(
              describeDuration(
                position ?? Duration(milliseconds: file.duration),
              ),
              style: TextStyle(color: Palette.of(context).muted, fontSize: 13),
            ),
          ),
        ],
      ),
    ),
  );
}

/// What is on the screen of a video that is playing. `width` and `height` are those of the
/// video when it is straight.
class VideoFrame extends StatelessWidget {
  const VideoFrame(
    this.texture, {
    required this.width,
    required this.height,
    required this.fit,
    super.key,
  });

  final VideoTexture texture;
  final int width;
  final int height;
  final BoxFit fit;

  @override
  Widget build(BuildContext context) => FittedBox(
    fit: fit,
    clipBehavior: Clip.hardEdge,
    child: SizedBox(
      width: max(width, 1).toDouble(),
      height: max(height, 1).toDouble(),
      child: RotatedBox(
        quarterTurns: texture.turns,
        // In a page there are elements and not textures.
        child: kIsWeb
            ? HtmlElementView(viewType: videoElement, key: ValueKey(texture.id))
            : Texture(textureId: texture.id),
      ),
    ),
  );
}

/// A video with its controls, in all the space there is.
class VideoView extends StatefulWidget {
  const VideoView({
    required this.player,
    required this.what,
    required this.read,
    required this.width,
    required this.height,
    required this.still,
    this.color,
    this.autoplay = false,
    super.key,
  });

  final Player player;

  /// See [Player.play].
  final Object what;
  final Future<Uint8List> Function() read;
  final int width;
  final int height;

  /// Shown while it is not playing.
  final Widget still;

  /// Of the controls.
  final Color? color;
  final bool autoplay;

  @override
  State<VideoView> createState() => _VideoViewState();
}

class _VideoViewState extends State<VideoView> {
  late final AppLifecycleListener _lifecycle;

  @override
  void initState() {
    super.initState();
    _lifecycle = AppLifecycleListener(
      onHide: () {
        if (_playing) unawaited(widget.player.pause());
      },
    );
    if (widget.autoplay) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) unawaited(_toggle());
      });
    }
  }

  @override
  void dispose() {
    _lifecycle.dispose();
    // Not now, while the screens cannot change.
    if (_playing) scheduleMicrotask(widget.player.stop);
    super.dispose();
  }

  bool get _playing => widget.player.playing == widget.what;

  Future<void> _toggle() =>
      toggle(context, widget.player, widget.what, widget.read);

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: widget.player,
    builder: (context, _) {
      final player = widget.player;
      final total = _playing ? player.duration.inMilliseconds : 0;
      final position = _playing ? player.position : Duration.zero;
      return Column(
        children: [
          Expanded(
            child: GestureDetector(
              behavior: HitTestBehavior.opaque,
              excludeFromSemantics: true,
              onTap: () => unawaited(_toggle()),
              child: SizedBox.expand(
                child: switch (_playing ? player.texture : null) {
                  final texture? => VideoFrame(
                    texture,
                    width: widget.width,
                    height: widget.height,
                    fit: BoxFit.contain,
                  ),
                  null => widget.still,
                },
              ),
            ),
          ),
          Row(
            children: [
              PlayButton(
                running: _playing && player.running,
                color: widget.color,
                onPressed: () => unawaited(_toggle()),
              ),
              Expanded(
                child: Slider(
                  value: min(position.inMilliseconds, total).toDouble(),
                  max: max(total, 1).toDouble(),
                  semanticFormatterCallback: (at) =>
                      describeDuration(Duration(milliseconds: at.round())),
                  onChanged: total == 0
                      ? null
                      : (at) => unawaited(
                          player.seek(Duration(milliseconds: at.round())),
                        ),
                ),
              ),
              Padding(
                padding: const EdgeInsets.only(right: 16),
                child: Text(
                  describeDuration(position),
                  style: TextStyle(color: widget.color, fontSize: 13),
                ),
              ),
            ],
          ),
        ],
      );
    },
  );
}

extension PlayableFile on ChatFile {
  /// While it is being sent it is already on this device.
  bool get playable => state == FileState.here || state == FileState.sending;

  Future<Uint8List> read(AppModel model) => model.tacita.file(message: message);
}
