import 'dart:async';
import 'dart:math';
import 'dart:ui' as ui;

import 'package:intl/intl.dart';
import 'package:material_ui/material_ui.dart';

import '../l10n/strings.dart';
import 'media_image.dart';
import 'model.dart';
import 'problem.dart';
import 'rust/api.dart';
import 'screens/viewer.dart';

/// The most pixels worth reading for a picture in a chat.
const chatSide = 640;

/// A picture in a chat: what is known of it until it arrives, and then itself.
class FileView extends StatelessWidget {
  const FileView(this.file, {required this.outgoing, super.key});

  final ChatFile file;
  final bool outgoing;

  /// How large it is drawn, with its own proportions unless they are extreme.
  static Size sizeOf(ChatFile file, double available) {
    final longest = file.kind == FileKind.sticker ? 160.0 : 280.0;
    final most = min(longest, available);
    final ratio = (file.width / max(file.height, 1)).clamp(0.4, 2.5);
    return ratio > 1 ? Size(most, most / ratio) : Size(most * ratio, most);
  }

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final tacita = ModelScope.read(context).tacita;
    final sticker = file.kind == FileKind.sticker;
    // While it is being sent it is already on this device.
    final here =
        file.state == FileState.here || file.state == FileState.sending;
    final label = describeFile(file.kind, strings);
    final size = sizeOf(file, MediaQuery.sizeOf(context).width * 0.8);
    return Semantics(
      label: label,
      button: true,
      child: GestureDetector(
        onTap: switch (file.state) {
          _ when here && sticker =>
            outgoing ? null : () => unawaited(_keep(context)),
          _ when here => () => unawaited(
            Navigator.of(
              context,
            ).push(MaterialPageRoute<void>(builder: (_) => ViewerScreen(file))),
          ),
          FileState.fetching => null,
          _ => () => unawaited(_fetch(context)),
        },
        child: SizedBox.fromSize(
          size: size,
          child: Stack(
            fit: StackFit.expand,
            children: [
              if (file.preview.isNotEmpty && !(sticker && here))
                ImageFiltered(
                  imageFilter: ui.ImageFilter.blur(sigmaX: 6, sigmaY: 6),
                  child: _image(MediaImage.preview(tacita, file)),
                ),
              if (here)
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

  Future<void> _fetch(BuildContext context) async {
    final model = ModelScope.read(context);
    await attempt(context, () => model.tacita.fetchFile(message: file.message));
    await model.reload();
  }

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
    return Container(
      padding: const EdgeInsets.all(12),
      margin: const EdgeInsets.all(8),
      decoration: BoxDecoration(
        color: Colors.black54,
        borderRadius: BorderRadius.circular(24),
      ),
      child: text == null
          ? SizedBox.square(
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
          : Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Icon(
                  file.state == FileState.gone ? Icons.refresh : Icons.download,
                  color: white,
                  size: 20,
                ),
                const SizedBox(width: 8),
                Flexible(
                  child: Text(
                    text,
                    style: const TextStyle(color: white, fontSize: 13),
                  ),
                ),
              ],
            ),
    );
  }
}

String describeFile(FileKind kind, Strings strings) => switch (kind) {
  FileKind.photo => strings.photo,
  FileKind.animation => strings.animation,
  FileKind.sticker => strings.sticker,
  FileKind.video => strings.video,
  FileKind.voice => strings.voice,
  FileKind.videoNote => strings.videoNote,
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
  } catch (error) {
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
