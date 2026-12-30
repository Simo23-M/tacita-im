import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:intl/intl.dart';
import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../file_view.dart';
import '../media_image.dart';
import '../model.dart';
import '../playback.dart';
import '../rust/api.dart';
import '../system.dart';

/// A picture or a video as large as the screen.
class ViewerScreen extends StatelessWidget {
  const ViewerScreen(this.file, {super.key});

  final ChatFile file;

  Future<void> _save(BuildContext context, Tacita tacita, System system) async {
    final strings = Strings.of(context);
    var saved = false;
    final done = await attempt(context, () async {
      final (extension, type) = typeOf(file.format);
      final now = DateFormat('yyyyMMdd-HHmmss').format(DateTime.now());
      saved = await system.saveFile(
        name: 'tacita-$now.$extension',
        type: type,
        data: await tacita.file(message: file.message),
      );
    });
    // Not if the person has changed their mind.
    if (done && saved && context.mounted) {
      ScaffoldMessenger.of(context)
          .showSnackBar(SnackBar(content: Text(strings.fileSaved)));
    }
  }

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final model = ModelScope.read(context);
    final view = View.of(context);
    // Enough to enlarge it a little. In a page it has to come from the device.
    final side = (view.physicalSize.longestSide * 1.5).round().clamp(
      640,
      kIsWeb ? 2048 : 4096,
    );
    return Scaffold(
      backgroundColor: Colors.black,
      appBar: AppBar(
        backgroundColor: Colors.black,
        foregroundColor: Colors.white,
        actions: [
          if (model.system case final system?)
            IconButton(
              tooltip: strings.save,
              icon: const Icon(Icons.save_alt),
              onPressed: () => unawaited(_save(context, model.tacita, system)),
            ),
          const SizedBox(width: 8),
        ],
      ),
      body: switch (model.system?.player) {
        final player? when file.kind == FileKind.video => SafeArea(
          child: VideoView(
            player: player,
            what: file.message,
            read: () => file.read(model),
            width: file.width,
            height: file.height,
            still: Image(
              image: MediaImage.preview(model.tacita, file),
              fit: BoxFit.contain,
              excludeFromSemantics: true,
            ),
            color: Colors.white,
            autoplay: true,
          ),
        ),
        _ => _picture(context, model.tacita, side),
      },
    );
  }

  Widget _picture(BuildContext context, Tacita tacita, int side) =>
      SizedBox.expand(
        child: InteractiveViewer(
          maxScale: 6,
          child: Image(
            image: MediaImage.file(tacita, file.message, side: side),
            fit: BoxFit.contain,
            semanticLabel: describeFile(file.kind, Strings.of(context)),
            errorBuilder: (_, _, _) => const Center(
              child: Icon(Icons.broken_image_outlined, color: Colors.white),
            ),
          ),
        ),
      );
}

/// How a file is called outside of Tacita.
(String, String) typeOf(FileFormat format) => switch (format) {
  FileFormat.jpeg => ('jpg', 'image/jpeg'),
  FileFormat.png => ('png', 'image/png'),
  FileFormat.gif => ('gif', 'image/gif'),
  FileFormat.webp => ('webp', 'image/webp'),
  FileFormat.mp4 => ('mp4', 'video/mp4'),
  FileFormat.m4A => ('m4a', 'audio/mp4'),
  FileFormat.ogg => ('ogg', 'audio/ogg'),
  // Documents have a name of their own.
  FileFormat.unknown => ('bin', 'application/octet-stream'),
};
