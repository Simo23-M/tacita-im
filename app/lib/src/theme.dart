import 'package:material_ui/material_ui.dart';

/// Colours that Material has no name for.
class Palette extends ThemeExtension<Palette> {
  const Palette({
    required this.muted,
    required this.sent,
    required this.received,
    required this.bubble,
  });

  final Color muted;
  final Color sent;

  /// Behind what is not a message: fields, codes, pictures that are missing.
  final Color received;

  /// Behind the messages of the others.
  final Color bubble;

  static Palette of(BuildContext context) =>
      Theme.of(context).extension<Palette>()!;

  @override
  Palette copyWith() => this;

  @override
  Palette lerp(Palette? other, double t) => other == null
      ? this
      : Palette(
          muted: Color.lerp(muted, other.muted, t)!,
          sent: Color.lerp(sent, other.sent, t)!,
          received: Color.lerp(received, other.received, t)!,
          bubble: Color.lerp(bubble, other.bubble, t)!,
        );
}

final lightTheme = _theme(
  brightness: Brightness.light,
  paper: const Color(0xFFF7F8FD),
  ink: const Color(0xFF15172A),
  line: const Color(0xFFDFE2EE),
  accent: const Color(0xFF3D4FE0),
  onAccent: const Color(0xFFFFFFFF),
  error: const Color(0xFFB3261E),
  palette: const Palette(
    muted: Color(0xFF5A5E75),
    sent: Color(0xFFDDE3FF),
    received: Color(0xFFECEEF8),
    bubble: Color(0xFFFFFFFF),
  ),
);

final darkTheme = _theme(
  brightness: Brightness.dark,
  paper: const Color(0xFF0F1017),
  ink: const Color(0xFFECEDF6),
  line: const Color(0xFF2C2F3F),
  accent: const Color(0xFFAEB9FF),
  onAccent: const Color(0xFF11173A),
  error: const Color(0xFFFF9C94),
  palette: const Palette(
    muted: Color(0xFFAAAEC2),
    sent: Color(0xFF2D3770),
    received: Color(0xFF1C1F2B),
    bubble: Color(0xFF222533),
  ),
);

/// A message. The corner towards whoever wrote it is sharper.
BoxDecoration bubbleShape(Color color, {required bool sent}) {
  const round = Radius.circular(20);
  const sharp = Radius.circular(6);
  return BoxDecoration(
    color: color,
    borderRadius: BorderRadiusDirectional.only(
      topStart: round,
      topEnd: round,
      bottomStart: sent ? round : sharp,
      bottomEnd: sent ? sharp : round,
    ),
    boxShadow: const [
      BoxShadow(color: Color(0x14101430), blurRadius: 4, offset: Offset(0, 1)),
    ],
  );
}

class _NoTransition extends PageTransitionsBuilder {
  const _NoTransition();

  @override
  Widget buildTransitions<T>(
    PageRoute<T> route,
    BuildContext context,
    Animation<double> animation,
    Animation<double> secondaryAnimation,
    Widget child,
  ) => child;
}

/// Null means the usual color.
WidgetStateProperty<Color?> _whenOff(Color color) =>
    WidgetStateProperty.resolveWith(
      (states) =>
          states.contains(WidgetState.selected) ||
              states.contains(WidgetState.disabled)
          ? null
          : color,
    );

ThemeData _theme({
  required Brightness brightness,
  required Color paper,
  required Color ink,
  required Color line,
  required Color accent,
  required Color onAccent,
  required Color error,
  required Palette palette,
}) {
  final shape = RoundedRectangleBorder(borderRadius: BorderRadius.circular(16));
  final border = OutlineInputBorder(
    borderRadius: BorderRadius.circular(16),
    borderSide: BorderSide(color: line),
  );
  return ThemeData(
    brightness: brightness,
    colorScheme: ColorScheme.fromSeed(
      seedColor: accent,
      brightness: brightness,
      primary: accent,
      onPrimary: onAccent,
      surface: paper,
      onSurface: ink,
      error: error,
      outline: line,
    ),
    scaffoldBackgroundColor: paper,
    extensions: [palette],
    appBarTheme: AppBarTheme(
      backgroundColor: paper,
      foregroundColor: ink,
      scrolledUnderElevation: 0,
      centerTitle: false,
      titleTextStyle: TextStyle(
        color: ink,
        fontSize: 20,
        fontWeight: FontWeight.w700,
        letterSpacing: -0.2,
      ),
    ),
    // A window changes at once: sliding whole screens is for phones.
    pageTransitionsTheme: const PageTransitionsTheme(
      builders: {
        TargetPlatform.android: PredictiveBackPageTransitionsBuilder(),
        TargetPlatform.linux: _NoTransition(),
      },
    ),
    dividerTheme: DividerThemeData(color: line, thickness: 1, space: 1),
    dialogTheme: DialogThemeData(
      backgroundColor: paper,
      shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(24)),
      titleTextStyle: TextStyle(
        color: ink,
        fontSize: 20,
        fontWeight: FontWeight.w600,
      ),
    ),
    // With the usual colors, one that is off looks like one that cannot be used.
    switchTheme: SwitchThemeData(
      thumbColor: _whenOff(palette.muted),
      trackOutlineColor: _whenOff(palette.muted),
    ),
    // Above where one writes, and not over it.
    snackBarTheme: SnackBarThemeData(
      behavior: SnackBarBehavior.floating,
      insetPadding: const EdgeInsets.fromLTRB(16, 0, 16, 80),
      shape: shape,
    ),
    popupMenuTheme: PopupMenuThemeData(color: palette.bubble, shape: shape),
    menuTheme: MenuThemeData(
      style: MenuStyle(
        backgroundColor: WidgetStatePropertyAll(palette.bubble),
        shape: WidgetStatePropertyAll(shape),
      ),
    ),
    floatingActionButtonTheme: FloatingActionButtonThemeData(
      backgroundColor: accent,
      foregroundColor: onAccent,
      elevation: 3,
      shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(20)),
    ),
    filledButtonTheme: FilledButtonThemeData(
      style: FilledButton.styleFrom(
        minimumSize: const Size.fromHeight(52),
        shape: shape,
        elevation: 0,
      ),
    ),
    outlinedButtonTheme: OutlinedButtonThemeData(
      style: OutlinedButton.styleFrom(
        minimumSize: const Size.fromHeight(52),
        shape: shape,
        side: BorderSide(color: line),
      ),
    ),
    inputDecorationTheme: InputDecorationTheme(
      border: border,
      enabledBorder: border,
      contentPadding: const EdgeInsets.symmetric(horizontal: 16, vertical: 14),
      hintStyle: TextStyle(color: palette.muted),
      helperMaxLines: 4,
      errorMaxLines: 4,
    ),
  );
}
