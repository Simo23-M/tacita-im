import 'journal.dart';
import 'system.dart';

/// The same as in `pubspec.yaml`, which the app cannot read. A test compares them.
const appVersion = '0.25.0';

const _issues = 'github.com';
const _newIssue = '/Simo23-M/tacita-im/issues/new';

/// Longer addresses are refused.
const _longest = 7000;

/// What helps to understand a problem and is not about anyone: the version, the device and
/// what went wrong.
class Details {
  const Details({required this.device, required this.troubles});

  static Future<Details> read(System? system) async {
    String? device;
    try {
      device = await system?.describe();
    } catch (error, stack) {
      // One more reason to report.
      journal.note(error, stack);
    }
    return Details(device: device ?? '?', troubles: journal.entries);
  }

  final String device;

  /// See [Journal.entries].
  final List<String> troubles;

  String text({int? most}) => [
    'Tacita $appVersion',
    device,
    ...troubles.take(most ?? troubles.length),
  ].join('\n');
}

/// The whole report, to be pasted somewhere.
String reportText(String story, Details? details, {int? most}) => [
  story.trim(),
  if (details != null) '```\n${details.text(most: most)}\n```',
].join('\n\n');

/// The page of GitHub where the report is ready to be sent, or null if it is too long for
/// that. What matters least goes first.
Uri? reportLink(String story, Details? details) {
  final title = story.trim().split('\n').first;
  for (var most = details?.troubles.length ?? 0; most >= 0; most--) {
    final link = Uri.https(_issues, _newIssue, {
      'title': title.length > 80
          ? '${title.runes.take(79).map(String.fromCharCode).join()}…'
          : title,
      'body': reportText(story, details, most: most),
    });
    if ('$link'.length <= _longest) return link;
  }
  return null;
}
