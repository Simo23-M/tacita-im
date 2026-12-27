import 'package:material_ui/material_ui.dart';

import 'rust/api.dart';

/// Draws a QR code. Always black on white: many readers miss swapped colours.
class QrView extends StatelessWidget {
  const QrView(this.code, {required this.label, super.key});

  final QrCode code;

  /// For those who cannot see it.
  final String label;

  @override
  Widget build(BuildContext context) => Semantics(
    image: true,
    label: label,
    child: AspectRatio(
      aspectRatio: 1,
      child: RepaintBoundary(child: CustomPaint(painter: _QrPainter(code))),
    ),
  );
}

class _QrPainter extends CustomPainter {
  _QrPainter(this.code);

  final QrCode code;

  @override
  void paint(Canvas canvas, Size size) {
    canvas.drawRect(Offset.zero & size, Paint()..color = Colors.white);
    final square = size.width / (code.size + 2 * code.border);
    // Without smoothing, or thin lines appear between neighbours.
    final dark = Paint()
      ..color = Colors.black
      ..isAntiAlias = false;
    for (var at = 0; at < code.squares.length; at++) {
      if (code.squares[at] == 0) continue;
      final x = at % code.size + code.border;
      final y = at ~/ code.size + code.border;
      canvas.drawRect(
        Rect.fromLTWH(x * square, y * square, square, square),
        dark,
      );
    }
  }

  @override
  bool shouldRepaint(_QrPainter old) => old.code != code;
}
