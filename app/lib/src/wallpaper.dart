import 'dart:async';
import 'dart:math';

import 'package:material_ui/material_ui.dart';

import '../l10n/strings.dart';
import 'media_image.dart';
import 'model.dart';
import 'rust/api.dart';
import 'screens/wallpaper.dart';
import 'theme.dart';

/// What is drawn over the colours of a design.
enum _Motif { dots, waves, dunes, rings, leaves, stars }

/// Those that come with the app. Their names are saved: never change one.
enum Design {
  dawn(
    _Motif.dunes,
    [0xFFFFE3D3, 0xFFFFD0DC, 0xFFDCD0FF],
    [0xFF3A2430, 0xFF2E2140, 0xFF1B1B38],
  ),
  sky(_Motif.rings, [0xFFDDF0FF, 0xFFC6DDFF], [0xFF16304A, 0xFF141E3C]),
  sea(_Motif.waves, [0xFFD3F5F1, 0xFFA9DDEA], [0xFF0F3A42, 0xFF0E2436]),
  forest(_Motif.leaves, [0xFFE6F4DC, 0xFFC0E2CB], [0xFF1D3527, 0xFF10241F]),
  lavender(_Motif.dots, [0xFFF0E8FF, 0xFFD8CCFB], [0xFF2E2548, 0xFF1D1933]),
  sand(_Motif.dunes, [0xFFFBF0DC, 0xFFF0D9B4], [0xFF3A3022, 0xFF241E17]),
  graphite(_Motif.dots, [0xFFEDEEF2, 0xFFD6D9E1], [0xFF25272E, 0xFF17181D]),
  // Dark for everyone.
  night(_Motif.stars, [0xFF2A2F6B, 0xFF141735], [0xFF1D2152, 0xFF0B0D22]);

  const Design(this._motif, this._light, this._dark);

  final _Motif _motif;
  final List<int> _light;
  final List<int> _dark;

  /// Null also for one that only a newer app has.
  static Design? of(Wallpaper? wallpaper) =>
      values.where((it) => it.name == wallpaper?.design).firstOrNull;

  String describe(Strings strings) => switch (this) {
    dawn => strings.wallpaperDawn,
    sky => strings.wallpaperSky,
    sea => strings.wallpaperSea,
    forest => strings.wallpaperForest,
    lavender => strings.wallpaperLavender,
    sand => strings.wallpaperSand,
    graphite => strings.wallpaperGraphite,
    night => strings.wallpaperNight,
  };
}

String describeWallpaper(Wallpaper? wallpaper, Strings strings) =>
    wallpaper?.photo != null
    ? strings.wallpaperPhoto
    : Design.of(wallpaper)?.describe(strings) ?? strings.wallpaperNone;

/// The colours and the drawing of a design, as large as there is space.
class DesignView extends StatelessWidget {
  const DesignView(this.design, {super.key});

  final Design design;

  @override
  Widget build(BuildContext context) => RepaintBoundary(
    child: CustomPaint(
      size: Size.infinite,
      painter: _DesignPainter(
        design,
        dark: Theme.of(context).brightness == Brightness.dark,
      ),
    ),
  );
}

/// The messages of a chat, or what stands for them, over its wallpaper.
class Backdrop extends StatelessWidget {
  const Backdrop({required this.chat, required this.child, super.key});

  final ChatSummary? chat;
  final Widget child;

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (context, constraints) {
      final view = View.of(context);
      // The keyboard covers it, instead of squeezing it.
      final height =
          constraints.maxHeight +
          view.viewInsets.bottom / view.devicePixelRatio;
      return ClipRect(
        child: Stack(
          fit: StackFit.expand,
          children: [
            // Always here, or without it the messages would lose their place.
            Positioned(
              top: 0,
              left: 0,
              right: 0,
              height: height,
              child: ExcludeSemantics(child: _behind(context)),
            ),
            child,
          ],
        ),
      );
    },
  );

  Widget _behind(BuildContext context) {
    final chat = this.chat;
    if (chat?.wallpaper?.photo case final photo?) {
      return Image(
        image: MediaImage.wallpaper(
          ModelScope.read(context).tacita,
          chat!.id,
          photo,
        ),
        fit: BoxFit.cover,
        gaplessPlayback: true,
        // In the dark a bright photo would dazzle.
        color: Theme.of(context).brightness == Brightness.dark
            ? const Color(0x66000000)
            : null,
        colorBlendMode: BlendMode.srcATop,
        errorBuilder: (_, _, _) => const SizedBox.shrink(),
      );
    }
    final design = Design.of(chat?.wallpaper);
    return design == null ? const SizedBox.shrink() : DesignView(design);
  }
}

/// Text that is not in a bubble: whatever is behind it, it can be read.
class Afloat extends StatelessWidget {
  const Afloat({required this.child, super.key});

  final Widget child;

  @override
  Widget build(BuildContext context) => DecoratedBox(
    decoration: BoxDecoration(
      color: Palette.of(context).bubble.withValues(alpha: 0.94),
      borderRadius: BorderRadius.circular(14),
    ),
    child: Padding(
      padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 5),
      child: child,
    ),
  );
}

/// The same for something longer. Without a wallpaper it needs nothing behind it.
class Sheet extends StatelessWidget {
  const Sheet({required this.chat, required this.child, super.key});

  final ChatSummary? chat;
  final Widget child;

  @override
  Widget build(BuildContext context) => chat?.wallpaper == null
      ? child
      : DecoratedBox(
          decoration: BoxDecoration(
            color: Theme.of(context).colorScheme.surface,
            borderRadius: BorderRadius.circular(20),
          ),
          child: Padding(padding: const EdgeInsets.all(20), child: child),
        );
}

/// Opens the choice from the details of a chat.
class WallpaperTile extends StatelessWidget {
  const WallpaperTile(this.chat, {super.key});

  final ChatSummary chat;

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    return ListTile(
      contentPadding: EdgeInsets.zero,
      leading: const Icon(Icons.wallpaper),
      title: Text(strings.wallpaper),
      subtitle: Text(
        describeWallpaper(chat.wallpaper, strings),
        style: TextStyle(color: Palette.of(context).muted),
      ),
      onTap: () => unawaited(
        Navigator.of(context).push(
          MaterialPageRoute<void>(builder: (_) => WallpaperScreen(id: chat.id)),
        ),
      ),
    );
  }
}

class _DesignPainter extends CustomPainter {
  const _DesignPainter(this.design, {required this.dark});

  final Design design;
  final bool dark;

  @override
  void paint(Canvas canvas, Size size) {
    if (size.isEmpty) return;
    final area = Offset.zero & size;
    canvas.clipRect(area);
    canvas.drawRect(
      area,
      Paint()
        ..shader = LinearGradient(
          begin: Alignment.topLeft,
          end: Alignment.bottomRight,
          colors: [
            for (final color in dark ? design._dark : design._light)
              Color(color),
          ],
        ).createShader(area),
    );
    // Barely there: it is behind words.
    final bright = dark || design == Design.night;
    final color = bright
        ? Colors.white.withValues(alpha: 0.06)
        : const Color(0xFF2B2F66).withValues(alpha: 0.07);
    final fill = Paint()..color = color;
    final line = Paint()
      ..color = color
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1.5;
    switch (design._motif) {
      case _Motif.dots:
        _dots(canvas, size, fill);
      case _Motif.waves:
        _waves(canvas, size, line);
      case _Motif.dunes:
        _dunes(canvas, size, fill);
      case _Motif.rings:
        _rings(canvas, size, line);
      case _Motif.leaves:
        _leaves(canvas, size, fill);
      case _Motif.stars:
        _stars(canvas, size);
    }
  }

  void _dots(Canvas canvas, Size size, Paint paint) {
    const step = 22.0;
    var odd = false;
    for (var y = step / 2; y < size.height; y += step) {
      for (var x = odd ? step : step / 2; x < size.width; x += step) {
        canvas.drawCircle(Offset(x, y), 2, paint);
      }
      odd = !odd;
    }
  }

  void _waves(Canvas canvas, Size size, Paint paint) {
    const length = 56.0;
    const height = 9.0;
    for (var y = 14.0; y < size.height + height; y += 26) {
      final path = Path()..moveTo(-length, y);
      for (var x = -length; x < size.width; x += length) {
        path
          ..relativeQuadraticBezierTo(length / 4, -height, length / 2, 0)
          ..relativeQuadraticBezierTo(length / 4, height, length / 2, 0);
      }
      canvas.drawPath(path, paint);
    }
  }

  void _dunes(Canvas canvas, Size size, Paint paint) {
    final Size(:width, :height) = size;
    for (final (left, top, right) in [
      (0.52, 0.40, 0.60),
      (0.74, 0.56, 0.66),
      (0.80, 0.92, 0.78),
    ]) {
      canvas.drawPath(
        Path()
          ..moveTo(0, height * left)
          ..cubicTo(
            width * 0.35,
            height * top,
            width * 0.6,
            height * (top + 0.24),
            width,
            height * right,
          )
          ..lineTo(width, height)
          ..lineTo(0, height)
          ..close(),
        paint,
      );
    }
  }

  void _rings(Canvas canvas, Size size, Paint paint) {
    final longest = size.longestSide;
    for (final center in [
      Offset(size.width, 0),
      Offset(0, size.height * 0.85),
    ]) {
      for (var radius = 28.0; radius < longest * 0.6; radius += 28) {
        canvas.drawCircle(center, radius, paint);
      }
    }
  }

  void _leaves(Canvas canvas, Size size, Paint paint) {
    const step = 58.0;
    final leaf = Path()
      ..moveTo(0, -15)
      ..quadraticBezierTo(12, 0, 0, 15)
      ..quadraticBezierTo(-12, 0, 0, -15);
    var row = 0;
    for (var y = step / 2; y < size.height + step; y += step) {
      var column = 0;
      for (var x = row.isOdd ? step : step / 2; x < size.width + step;) {
        canvas
          ..save()
          ..translate(x, y)
          ..rotate((row * 5 + column * 3) % 8 * pi / 8)
          ..drawPath(leaf, paint)
          ..restore();
        x += step;
        column++;
      }
      row++;
    }
  }

  void _stars(Canvas canvas, Size size) {
    // Always the same sky.
    final random = Random(7);
    final count = (size.width * size.height / 2600).clamp(12, 600).round();
    for (var star = 0; star < count; star++) {
      canvas.drawCircle(
        Offset(
          random.nextDouble() * size.width,
          random.nextDouble() * size.height,
        ),
        0.5 + random.nextDouble() * 1.1,
        Paint()
          ..color = Colors.white.withValues(
            alpha: 0.15 + random.nextDouble() * 0.45,
          ),
      );
    }
  }

  @override
  bool shouldRepaint(_DesignPainter old) =>
      design != old.design || dark != old.dark;
}
