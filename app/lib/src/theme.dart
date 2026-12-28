import 'package:material_ui/material_ui.dart';

/// Colours that Material has no name for.
class Palette extends ThemeExtension<Palette> {
  const Palette({
    required this.muted,
    required this.sent,
    required this.received,
  });

  final Color muted;
  final Color sent;
  final Color received;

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
        );
}

final lightTheme = _theme(
  brightness: Brightness.light,
  paper: const Color(0xFFFBFBF9),
  ink: const Color(0xFF17181C),
  line: const Color(0xFFDEDED8),
  accent: const Color(0xFF1F3FA8),
  onAccent: const Color(0xFFFFFFFF),
  error: const Color(0xFFA8261F),
  palette: const Palette(
    muted: Color(0xFF63656E),
    sent: Color(0xFFE3E9FA),
    received: Color(0xFFEFEFEB),
  ),
);

final darkTheme = _theme(
  brightness: Brightness.dark,
  paper: const Color(0xFF121316),
  ink: const Color(0xFFECECEA),
  line: const Color(0xFF33353C),
  accent: const Color(0xFFA9BAFF),
  onAccent: const Color(0xFF121A3A),
  error: const Color(0xFFFF9C94),
  palette: const Palette(
    muted: Color(0xFFA0A2AB),
    sent: Color(0xFF27325C),
    received: Color(0xFF212329),
  ),
);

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
  final shape = RoundedRectangleBorder(borderRadius: BorderRadius.circular(12));
  final border = OutlineInputBorder(
    borderRadius: BorderRadius.circular(12),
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
        fontWeight: FontWeight.w600,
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
      shape: shape,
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
