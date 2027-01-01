import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../l10n/strings.dart';
import 'confirm.dart';
import 'file_view.dart';
import 'model.dart';
import 'playback.dart';
import 'rust/api.dart';
import 'theme.dart';

/// A document in a chat. Tacita never opens one: it can only be saved.
class DocumentView extends StatelessWidget {
  const DocumentView(this.file, {super.key});

  static const size = Size(260, 60);

  final ChatFile file;

  Future<void> _save(BuildContext context) async {
    final strings = Strings.of(context);
    final model = ModelScope.read(context);
    final messenger = ScaffoldMessenger.of(context);
    final confirmed = await confirm(
      context,
      title: strings.documentSave,
      body: strings.documentSaveBody(file.name),
      action: strings.save,
      grave: false,
    );
    if (!confirmed || !context.mounted) return;
    var saved = false;
    final done = await attempt(context, () async {
      saved = await model.system!.saveFile(
        name: file.name,
        // Not what it says to be: nothing should open it by itself.
        type: 'application/octet-stream',
        data: await file.read(model),
      );
    });
    // Not if the person has changed their mind.
    if (done && saved) {
      messenger.showSnackBar(SnackBar(content: Text(strings.fileSaved)));
    }
  }

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final canSave = ModelScope.read(context).system != null;
    final onTap = switch (file.state) {
      _ when file.playable => canSave ? () => unawaited(_save(context)) : null,
      FileState.fetching => null,
      _ => () => unawaited(fetchFile(context, file)),
    };
    return Semantics(
      button: onTap != null,
      label: strings.document,
      child: InkWell(
        onTap: onTap,
        child: DocumentRow(
          name: file.name,
          size: file.size,
          leading: switch (file.state) {
            FileState.fetching || FileState.sending => SizedBox.square(
              dimension: 24,
              child: CircularProgressIndicator(
                value: file.progress == 0 ? null : file.progress,
                strokeWidth: 2.5,
                semanticsLabel: file.state == FileState.sending
                    ? strings.fileSending
                    : strings.fileFetching,
              ),
            ),
            FileState.offered => const Icon(Icons.download),
            FileState.gone => const Icon(Icons.refresh),
            FileState.here => const Icon(Icons.insert_drive_file_outlined),
          },
          note: file.state == FileState.gone ? strings.fileGone : null,
        ),
      ),
    );
  }
}

/// The name of a document and what is known of it.
class DocumentRow extends StatelessWidget {
  const DocumentRow({
    required this.name,
    required this.size,
    required this.leading,
    this.note,
    super.key,
  });

  final String name;
  final int size;
  final Widget leading;
  final String? note;

  /// Said apart, because the end of a long name does not fit.
  static String? kindOf(String name) {
    final dot = name.lastIndexOf('.');
    if (dot <= 0 || dot == name.length - 1 || name.length - dot > 9) {
      return null;
    }
    return name.substring(dot + 1).toUpperCase();
  }

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    return ConstrainedBox(
      constraints: BoxConstraints(minHeight: DocumentView.size.height),
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
        child: Row(
          spacing: 12,
          children: [
            leading,
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                mainAxisSize: MainAxisSize.min,
                children: [
                  Text(
                    name,
                    maxLines: 2,
                    overflow: TextOverflow.ellipsis,
                    style: const TextStyle(fontWeight: FontWeight.w600),
                  ),
                  Text(
                    [
                      ?kindOf(name),
                      note ?? fileSize(size, strings),
                    ].join(' · '),
                    style: TextStyle(
                      color: Palette.of(context).muted,
                      fontSize: 13,
                    ),
                  ),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }
}
