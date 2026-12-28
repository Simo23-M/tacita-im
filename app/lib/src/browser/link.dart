import 'dart:async';

import 'package:flutter/foundation.dart';

import '../journal.dart';
import '../rust/api.dart';
import 'host.dart';

enum BrowserStatus {
  none,

  /// The page has shown its code and has not answered yet.
  meeting,
  linked,

  /// It cannot be reached now.
  away,
}

/// The browser that shows the chats of this device, if any. See ADR 0033.
class BrowserLink extends ChangeNotifier {
  BrowserLink(
    this._tacita, {
    required void Function() onChanged,
    required this.connection,
  }) {
    _host = BrowserHost(
      _tacita,
      send: (message) => _tacita.tellBrowser(message: message),
      onChanged: onChanged,
      onBye: () => _end(null),
    );
  }

  final Tacita _tacita;

  /// Whether this device is connected to its relays, as the core says.
  final AppUpdate Function() connection;
  late BrowserHost _host;
  StreamSubscription<BrowserEvent>? _events;

  BrowserStatus status = BrowserStatus.none;

  /// How the last one ended, if not because someone here or there wanted.
  BrowserNews? ending;
  Problem? problem;

  bool get active => status != BrowserStatus.none;

  /// Someone may be reading in it, so the core must not rest.
  bool get linked => status == BrowserStatus.linked;

  /// Links the page that shows this code, in place of the last one.
  void link(String code) {
    close();
    _host = _host.anew();
    _set(BrowserStatus.meeting);
    _events = _tacita
        .linkBrowser(code: code)
        .listen(
          _onEvent,
          onError: (Object error, StackTrace stack) {
            journal.note(error, stack);
            _end(
              BrowserNews.failed,
              error is Problem ? error : Problem.relayUnreachable,
            );
          },
        );
  }

  void close() {
    if (!active) return;
    _host.bye();
    _end(null);
  }

  /// What the page shows may have changed.
  void tell(AppUpdate update) {
    if (linked) _host.tell(update);
  }

  void _onEvent(BrowserEvent event) {
    switch (event.news) {
      case BrowserNews.linked:
        _host.greet(connection());
        _set(BrowserStatus.linked);
      case BrowserNews.message:
        unawaited(_host.receive(event.message));
      case BrowserNews.away:
        _set(BrowserStatus.away);
      case BrowserNews.closed:
        _end(null);
      case BrowserNews.gone || BrowserNews.expired || BrowserNews.failed:
        _end(event.news, event.problem);
    }
  }

  void _set(BrowserStatus status) {
    this.status = status;
    ending = null;
    problem = null;
    notifyListeners();
  }

  void _end(BrowserNews? news, [Problem? problem]) {
    // What arrives later is about something that is over.
    unawaited(_events?.cancel());
    _events = null;
    _tacita.closeBrowser();
    status = BrowserStatus.none;
    ending = news;
    this.problem = problem;
    notifyListeners();
  }

  @override
  void dispose() {
    unawaited(_events?.cancel());
    super.dispose();
  }
}
