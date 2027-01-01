import 'dart:async';
import 'dart:math';
import 'dart:ui' as ui;

import 'package:intl/intl.dart';
import 'package:material_ui/material_ui.dart';

import '../l10n/strings.dart';
import 'document.dart';
import 'media_image.dart';
import 'model.dart';
import 'playback.dart';
import 'player.dart';
import 'journal.dart';
import 'problem.dart';
import 'rust/api.dart';
import 'screens/viewer.dart';

/// The most pixels worth reading for a picture in a chat.
const chatSide = 640;

/// A file in a chat: what is known of it until it arrives, and then itself.
class FileView extends StatelessWidget {
  const FileView(this.file, {required this.outgoing, super.key});

  final ChatFile file;
  final bool outgoing;

  /// How large it is drawn, with its own proportions unless they are extreme.
  static Size sizeOf(ChatFile file, double available) {
    if (file.kind == FileKind.voice) return VoiceView.size;
    if (file.kind == FileKind.document) return DocumentView.size;
    final longest = switch (file.kind) {
      FileKind.sticker => 160.0,
      FileKind.videoNote => 200.0,
      _ => 280.0,
    };
    final most = min(longest, available);
    if (file.kind == FileKind.videoNote) return Size.square(most);
    final ratio = (file.width / max(file.height, 1)).clamp(0.4, 2.5);
    return ratio > 1 ? Size(most, most / ratio) : Size(most * ratio, most);
  }

  @override
  Widget build(BuildContext context) {
    if (file.kind == FileKind.voice) return VoiceView(file);
    if (file.kind == FileKind.document) return DocumentView(file);
    final strings = Strings.of(context);
    final model = ModelScope.read(context);
    final tacita = model.tacita;
    final sticker = file.kind == FileKind.sticker;
    final note = file.kind == FileKind.videoNote;
    final video = note || file.kind == FileKind.video;
    final here = file.playable;
    final label = describeFile(file.kind, strings);
    final size = sizeOf(file, MediaQuery.sizeOf(context).width * 0.8);
    final view = Semantics(
      label: label,
      button: true,
      child: GestureDetector(
        onTap: switch (file.state) {
          _ when here && sticker =>
            outgoing ? null : () => unawaited(_keep(context)),
          _ when here && note => switch (model.system?.player) {
            final player? => () => unawaited(
              toggle(context, player, file.message, () => file.read(model)),
            ),
            null => null,
          },
          _ when here => () => unawaited(
            Navigator.of(
              context,
            ).push(MaterialPageRoute<void>(builder: (_) => ViewerScreen(file))),
          ),
          FileState.fetching => null,
          _ => () => unawaited(fetchFile(context, file)),
        },
        child: SizedBox.fromSize(
          size: size,
          child: Stack(
            fit: StackFit.expand,
            children: [
              if (file.preview.isNotEmpty && !(sticker && here))
                ImageFiltered(
                  imageFilter: ui.ImageFilter.blur(sigmaX: 6, sigmaY: 6),
                  // Of a video there is nothing better to show until it plays.
                  enabled: !(video && here),
                  child: _image(MediaImage.preview(tacita, file)),
                ),
              if (here && video)
                _Video(file, model.system?.player)
              else if (here)
                _image(
                  MediaImage.file(tacita, file.message, side: chatSide),
                  fit: sticker ? BoxFit.contain : BoxFit.cover,
                ),
              if (file.state != FileState.here)
                Center(child: _Progress(file, strings)),
            ],
          ),
        ),
      ),
    );
    return note ? ClipOval(child: view) : view;
  }

  Widget _image(MediaImage image, {BoxFit fit = BoxFit.cover}) => Image(
    image: image,
    fit: fit,
    gaplessPlayback: true,
    excludeFromSemantics: true,
    // What someone sends may not be a picture at all.
    errorBuilder: (_, _, _) =>
        const Center(child: Icon(Icons.broken_image_outlined)),
  );

  Future<void> _keep(BuildContext context) async {
    final strings = Strings.of(context);
    final tacita = ModelScope.read(context).tacita;
    final keep = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        title: Text(strings.keepSticker),
        content: Center(
          heightFactor: 1,
          child: Image(
            image: MediaImage.file(tacita, file.message, side: chatSide),
            height: 160,
          ),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(context),
            child: Text(strings.cancel),
          ),
          TextButton(
            onPressed: () => Navigator.pop(context, true),
            child: Text(strings.keep),
          ),
        ],
      ),
    );
    if (keep != true || !context.mounted) return;
    await attempt(
      context,
      () => tacita.addReceivedSticker(message: file.message),
      done: strings.stickerKept,
    );
  }
}

/// What a video shows above its first moment: that it can be played or, for a note, itself.
class _Video extends StatelessWidget {
  const _Video(this.file, this.player);

  final ChatFile file;
  final Player? player;

  @override
  Widget build(BuildContext context) {
    final player = this.player;
    if (player == null) return const SizedBox.shrink();
    return ListenableBuilder(
      listenable: player,
      builder: (context, _) {
        final playing =
            player.playing == file.message && file.kind == FileKind.videoNote;
        return Stack(
          fit: StackFit.expand,
          children: [
            if (playing)
              if (player.texture case final texture?)
                VideoFrame(
                  texture,
                  width: file.width,
                  height: file.height,
                  fit: BoxFit.cover,
                ),
            if (!(playing && player.running) && file.state == FileState.here)
              Center(
                child: _Pill([
                  const Icon(Icons.play_arrow, color: Colors.white, size: 20),
                  Text(
                    describeDuration(Duration(milliseconds: file.duration)),
                    style: const TextStyle(color: Colors.white, fontSize: 13),
                  ),
                ]),
              ),
          ],
        );
      },
    );
  }
}

/// Something to read above a picture, whatever its colours.
class _Pill extends StatelessWidget {
  const _Pill(this.children);

  final List<Widget> children;

  @override
  Widget build(BuildContext context) => Container(
    padding: const EdgeInsets.all(12),
    margin: const EdgeInsets.all(8),
    decoration: BoxDecoration(
      color: Colors.black54,
      borderRadius: BorderRadius.circular(24),
    ),
    child: Row(mainAxisSize: MainAxisSize.min, spacing: 8, children: children),
  );
}

/// How far it is, or what to do to have it.
class _Progress extends StatelessWidget {
  const _Progress(this.file, this.strings);

  final ChatFile file;
  final Strings strings;

  @override
  Widget build(BuildContext context) {
    final text = switch (file.state) {
      FileState.offered => fileSize(file.size, strings),
      FileState.gone => strings.fileGone,
      _ => null,
    };
    const white = Colors.white;
    return _Pill([
      if (text == null)
        SizedBox.square(
          dimension: 24,
          child: CircularProgressIndicator(
            // Turns until there is something to measure.
            value: file.progress == 0 ? null : file.progress,
            strokeWidth: 2.5,
            color: white,
            semanticsLabel: file.state == FileState.sending
                ? strings.fileSending
                : strings.fileFetching,
          ),
        )
      else ...[
        Icon(
          file.state == FileState.gone ? Icons.refresh : Icons.download,
          color: white,
          size: 20,
        ),
        Flexible(
          child: Text(text, style: const TextStyle(color: white, fontSize: 13)),
        ),
      ],
    ]);
  }
}

/// Asks for a file that has not come by itself.
Future<void> fetchFile(BuildContext context, ChatFile file) async {
  final model = ModelScope.read(context);
  await attempt(context, () => model.tacita.fetchFile(message: file.message));
  await model.reload();
}

String describeFile(FileKind kind, Strings strings) => switch (kind) {
  FileKind.photo => strings.photo,
  FileKind.animation => strings.animation,
  FileKind.sticker => strings.sticker,
  FileKind.video => strings.video,
  FileKind.voice => strings.voice,
  FileKind.videoNote => strings.videoNote,
  FileKind.document => strings.document,
};

String fileSize(int bytes, Strings strings) {
  // Never nothing.
  final megabytes = max(bytes / (1024 * 1024), 0.1);
  final format = NumberFormat.decimalPatternDigits(
    locale: strings.localeName,
    decimalDigits: megabytes < 10 ? 1 : 0,
  );
  return strings.megabytes(format.format(megabytes));
}

/// Does something, and says at the bottom of the screen how it went.
Future<bool> attempt(
  BuildContext context,
  Future<void> Function() action, {
  String? done,
}) async {
  final messenger = ScaffoldMessenger.of(context);
  final strings = Strings.of(context);
  String? text = done;
  var succeeded = true;
  try {
    await action();
  } catch (error, stack) {
    journal.note(error, stack);
    text = explain(error, strings);
    succeeded = false;
  }
  if (text != null) {
    messenger
      ..hideCurrentSnackBar()
      ..showSnackBar(SnackBar(content: Text(text)));
  }
  return succeeded;
}
