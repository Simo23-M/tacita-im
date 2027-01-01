import 'package:material_ui/material_ui.dart';

import 'media_image.dart';
import 'model.dart';
import 'rust/api.dart';
import 'theme.dart';

/// The picture of a person in a circle or, without one, how their name begins.
class Avatar extends StatelessWidget {
  const Avatar({
    required this.name,
    this.picture,
    this.icon = Icons.person_outline,
    this.size = 44,
    super.key,
  });

  /// The other side of a chat. Of a group there is no picture.
  Avatar.of(ChatSummary chat, Tacita tacita, {double size = 44, Key? key})
    : this(
        key: key,
        name: chat.group ? '' : chat.title,
        icon: chat.group ? Icons.group_outlined : Icons.person_outline,
        picture: chat.picture == null
            ? null
            : MediaImage.face(tacita, chat, side: side),
        size: size,
      );

  /// The most pixels worth reading: as many as there can be.
  static const side = 256;

  final String name;
  final MediaImage? picture;

  /// Shown when there is no name either.
  final IconData icon;
  final double size;

  @override
  Widget build(BuildContext context) {
    final muted = Palette.of(context).muted;
    final initial = name.characters.firstOrNull?.toUpperCase();
    final instead = Center(
      child: initial == null
          ? Icon(icon, size: size * 0.5, color: muted)
          : Text(
              initial,
              // It always fits in the circle.
              textScaler: TextScaler.noScaling,
              style: TextStyle(
                color: muted,
                fontSize: size * 0.42,
                fontWeight: FontWeight.w600,
              ),
            ),
    );
    // Whoever cannot see it already hears the name.
    return ExcludeSemantics(
      child: ClipOval(
        child: Container(
          width: size,
          height: size,
          color: Palette.of(context).received,
          child: switch (picture) {
            final picture? => Image(
              image: picture,
              fit: BoxFit.cover,
              gaplessPlayback: true,
              // What someone sends may not be a picture at all.
              errorBuilder: (_, _, _) => instead,
            ),
            null => instead,
          },
        ),
      ),
    );
  }
}
