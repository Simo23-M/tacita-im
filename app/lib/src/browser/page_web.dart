import 'dart:async';
import 'dart:js_interop';
import 'dart:typed_data';

import 'package:web/web.dart' as web;

import 'page_link.dart';

/// `browser/src/page.rs`, compiled to WebAssembly.
extension type _Module(JSObject _) implements JSObject {
  /// Loads the code.
  @JS('default')
  external JSPromise<JSAny?> load();

  external JSUint8Array squares(String text);

  @JS('Channel')
  external JSFunction get channel;
}

extension type _Channel(JSObject _) implements JSObject {
  external String code();
  external String room();
  external JSUint8Array enter();
  external JSArray<JSAny?> receive(JSUint8Array packet);
  external JSArray<JSUint8Array> seal(JSUint8Array message);
}

@JS('Reflect.construct')
external JSObject _construct(JSFunction type, JSArray<JSAny?> arguments);

String _address(String path) =>
    Uri.parse(web.document.baseURI).resolve(path).toString();

/// Asks the relay who it is, and prepares a new code.
Future<Channel> openChannel() async {
  final answer = await web.window.fetch(_address('relay').toJS).toDart;
  if (!answer.ok) throw StateError('no relay: ${answer.status}');
  final key = (await answer.text().toDart).toDart.trim();
  if (key.length != 64) throw const FormatException('not a key');
  final relay = Uint8List.fromList([
    for (var at = 0; at < key.length; at += 2)
      int.parse(key.substring(at, at + 2), radix: 16),
  ]);
  final address = _address('channel/tacita_browser.js');
  final module = _Module(await importModule(address.toJS).toDart);
  await module.load().toDart;
  final channel = _construct(module.channel, [relay.toJS].toJS);
  return _WebChannel(module, _Channel(channel));
}

class _WebChannel implements Channel {
  _WebChannel(this._module, this._channel);

  final _Module _module;
  final _Channel _channel;

  @override
  late final String code = _channel.code();

  @override
  late final (int, Uint8List) squares = () {
    final squares = _module.squares(code).toDart;
    var side = 0;
    while (side * side < squares.length) {
      side++;
    }
    return (side, squares);
  }();

  @override
  String get room => _channel.room();

  @override
  Uint8List enter() => _channel.enter().toDart;

  @override
  (Brought, Uint8List) receive(Uint8List packet) {
    final brought = _channel.receive(packet.toJS).toDart;
    final kind = (brought[0]! as JSNumber).toDartInt;
    return (Brought.values[kind], (brought[1]! as JSUint8Array).toDart);
  }

  @override
  List<Uint8List> seal(Uint8List message) => [
    for (final packet in _channel.seal(message.toJS).toDart) packet.toDart,
  ];
}

class WebLine implements Line {
  WebLine(String room)
    : _socket = web.WebSocket(
        Uri.parse(_address('browser/$room'))
            .replace(
              scheme: web.window.location.protocol == 'https:' ? 'wss' : 'ws',
            )
            .toString(),
      ) {
    _socket
      ..binaryType = 'arraybuffer'
      ..onopen = ((web.Event _) => _ready.complete()).toJS
      ..onmessage = ((web.MessageEvent event) {
        if (event.data.isA<JSArrayBuffer>()) {
          final packet = (event.data! as JSArrayBuffer).toDart;
          _packets.add(packet.asUint8List());
        }
      }).toJS
      // Also comes after an error.
      ..onclose = ((web.Event _) => unawaited(_packets.close())).toJS;
  }

  final web.WebSocket _socket;
  final _ready = Completer<void>();
  final _packets = StreamController<Uint8List>();

  @override
  Stream<Uint8List> get packets => _packets.stream;

  @override
  Future<void> get ready => _ready.future;

  @override
  void send(Uint8List packet) {
    // If it is closing, all that has no answer is asked again on the next one.
    if (_socket.readyState == web.WebSocket.OPEN) _socket.send(packet.toJS);
  }

  /// What was sent before still leaves.
  @override
  void close() => _socket.close();
}

/// Calls `leave` when the page is closed or loaded again.
void onLeaving(void Function() leave) => web.window.addEventListener(
  'pagehide',
  ((web.Event _) => leave()).toJS,
  web.AddEventListenerOptions(once: true),
);
