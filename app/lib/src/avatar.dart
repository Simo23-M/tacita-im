import 'package:material_ui/material_ui.dart';

import 'media_image.dart';
import 'model.dart';
import 'rust/api.dart';

/// The picture of a person in a circle or, without one, how their name begins.
class Avatar extends StatelessWidget {
  const Avatar({
    required this.name,
    this.picture,
    this.icon = Icons.person_outline,
    this.size = 48,
    this.seed,
    super.key,
  });

  /// The other side of a chat. Of a group there is no picture.
  Avatar.of(ChatSummary chat, Tacita tacita, {double size = 48, Key? key})
    : this(
        key: key,
        name: chat.group ? '' : chat.title,
        icon: chat.group ? Icons.group_outlined : Icons.person_outline,
        picture: chat.picture == null
            ? null
            : MediaImage.face(tacita, chat, side: side),
        size: size,
        seed: chat.id,
      );

  /// The most pixels worth reading: as many as there can be.
  static const side = 256;

  final String name;
  final MediaImage? picture;

  /// Shown when there is no name either.
  final IconData icon;
  final double size;

  /// Chooses the colours, instead of the name, which can change.
  final String? seed;

  /// White can be read on all of them.
  static const _colors = [
    [Color(0xFFE0526E), Color(0xFFB8327A)],
    [Color(0xFFD9622B), Color(0xFFB5421F)],
    [Color(0xFFA8740A), Color(0xFF8A5A00)],
    [Color(0xFF2F8F5B), Color(0xFF1C6E57)],
    [Color(0xFF1488A0), Color(0xFF0F6485)],
    [Color(0xFF3E7BE0), Color(0xFF2F55C8)],
    [Color(0xFF6A5AE0), Color(0xFF4B3BB8)],
    [Color(0xFFA24BD0), Color(0xFF7A35A8)],
  ];

  @override
  Widget build(BuildContext context) {
    // Not `hashCode`, which can change with the platform.
    final colors =
        _colors[(seed ?? name).codeUnits.fold(
              0,
              (sum, unit) => (sum * 31 + unit) % 9973,
            ) %
            _colors.length];
    final initial = name.characters.firstOrNull?.toUpperCase();
    final instead = Center(
      child: initial == null
          ? Icon(icon, size: size * 0.5, color: Colors.white)
          : Text(
              initial,
              // It always fits in the circle.
              textScaler: TextScaler.noScaling,
              style: TextStyle(
                color: Colors.white,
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
          decoration: BoxDecoration(
            gradient: LinearGradient(
              begin: Alignment.topLeft,
              end: Alignment.bottomRight,
              colors: colors,
            ),
          ),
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
