import 'dart:convert';
import 'dart:io';
import 'dart:math';

import 'package:flutter_secure_storage/flutter_secure_storage.dart';
import 'package:path_provider/path_provider.dart';

import 'rust/api.dart';

/// To try the app with another global relay than its own: see ../README.md.
const _global = String.fromEnvironment('GLOBAL');

const _name = 'database_key';
const _storage = FlutterSecureStorage(
  // By default an error makes the plugin delete everything it holds. That would
  // lose the key, and all messages with it, because of a passing problem.
  aOptions: AndroidOptions(resetOnError: false),
);

/// Opens the encrypted database with a key kept by the system.
Future<Tacita> openTacita() async {
  final folder = await getApplicationSupportDirectory();
  final path = '${folder.path}/tacita.db';
  final key = await _key(create: !await File(path).exists());
  return Tacita.open(
    path: path,
    key: key,
    global: _global.isEmpty ? null : _global,
  );
}

/// Deletes every chat, for a device that is no longer of the same person. Without its key,
/// what the disk still holds cannot be read.
Future<void> eraseTacita() async {
  final folder = await getApplicationSupportDirectory();
  for (final end in ['', '-wal', '-shm', '-journal']) {
    final file = File('${folder.path}/tacita.db$end');
    if (await file.exists()) await file.delete();
  }
  await _storage.delete(key: _name);
}

/// Without its key an existing database is lost, so never replace it: failing
/// leaves a chance that the system gives it back.
Future<List<int>> _key({required bool create}) async {
  final saved = await _storage.read(key: _name);
  if (saved != null) return base64Decode(saved);
  if (!create) throw Problem.locked;

  final random = Random.secure();
  final key = List.generate(32, (_) => random.nextInt(256));
  await _storage.write(key: _name, value: base64Encode(key));
  // Better to find out now than after saving messages.
  final check = await _storage.read(key: _name);
  if (check != base64Encode(key)) throw Problem.storage;
  return key;
}
