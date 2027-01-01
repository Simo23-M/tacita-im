import 'dart:async';
import 'dart:math';

import 'package:material_ui/material_ui.dart';

import 'model.dart';
import 'screens/chat.dart';
import 'screens/chats.dart';

/// With enough space the list of chats stays on the left and the other screens open
/// beside it. Otherwise each screen covers the one before.
///
/// Both ways use the same navigator, so changing the size of the window loses nothing.
class AppLayout extends StatelessWidget {
  const AppLayout({
    required this.navigator,
    required this.opened,
    required this.child,
    super.key,
  });

  static const _enough = 720.0;

  final GlobalKey<NavigatorState> navigator;
  final OpenedChat opened;

  /// Holds the navigator.
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final wide = MediaQuery.sizeOf(context).width >= _enough;
    // Without chats there is only one thing to do, and it gets all the space.
    final model = ModelScope.of(context);
    final any = model.chats?.isNotEmpty ?? false;
    final split = wide && any && !model.mustRegister;
    return SplitScope(
      split: split,
      child: split
          ? Row(
              children: [
                SizedBox(
                  width: 320,
                  // For the tooltips, which look for one above them.
                  child: Overlay.wrap(
                    child: ValueListenableBuilder(
                      valueListenable: opened.chat,
                      builder: (context, chat, _) =>
                          ChatList(navigator: navigator, selected: chat),
                    ),
                  ),
                ),
                const VerticalDivider(),
                Expanded(
                  // Screens hide what is behind them from screen readers. The list is not
                  // behind but beside, so this must stop there.
                  child: Semantics(container: true, child: child),
                ),
              ],
            )
          : child,
    );
  }
}

/// Tells the screens whether the list of chats is beside them.
class SplitScope extends InheritedWidget {
  const SplitScope({required this.split, required super.child, super.key});

  final bool split;

  static bool of(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<SplitScope>()?.split ?? false;

  @override
  bool updateShouldNotify(SplitScope old) => split != old.split;
}

/// Follows the navigator to know which chat is on the screen, if any, also while its
/// details cover it.
class OpenedChat extends NavigatorObserver {
  final chat = ValueNotifier<String?>(null);
  final _routes = <Route<dynamic>>[];

  void _changed() => chat.value = _routes.reversed
      .map((route) => route.settings.arguments)
      .whereType<_ChatId>()
      .firstOrNull
      ?.id;

  @override
  void didPush(Route<dynamic> route, Route<dynamic>? previousRoute) {
    _routes.add(route);
    _changed();
  }

  @override
  void didPop(Route<dynamic> route, Route<dynamic>? previousRoute) =>
      didRemove(route, previousRoute);

  @override
  void didRemove(Route<dynamic> route, Route<dynamic>? previousRoute) {
    _routes.remove(route);
    _changed();
  }
}

class _ChatId {
  const _ChatId(this.id);

  final String id;
}

extension Screens on NavigatorState {
  /// Opens a screen on top of the list of chats, closing any other.
  void open(Widget screen, {Object? arguments}) => unawaited(
    pushAndRemoveUntil(
      MaterialPageRoute<void>(
        builder: (_) => screen,
        settings: RouteSettings(arguments: arguments),
      ),
      (route) => route.isFirst,
    ),
  );

  /// With [at] it goes to that message.
  void openChat(String id, {int? at}) => open(
    ChatScreen(key: ValueKey(id), id: id, at: at),
    arguments: _ChatId(id),
  );
}

/// A screen that scrolls, in a column that stays easy to read in a wide window.
class PageList extends StatelessWidget {
  const PageList({required this.children, super.key});

  final List<Widget> children;

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (context, constraints) =>
        ListView(padding: pageMargins(constraints), children: children),
  );
}

EdgeInsets pageMargins(BoxConstraints constraints) => EdgeInsets.symmetric(
  horizontal: max(24, (constraints.maxWidth - 520) / 2),
  vertical: 24,
);
