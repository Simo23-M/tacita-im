import 'dart:async';
import 'dart:typed_data';

import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../avatar.dart';
import '../browser/remote.dart';
import '../file_view.dart';
import '../layout.dart';
import '../media_image.dart';
import '../model.dart';
import '../rust/api.dart';
import '../system.dart';
import '../theme.dart';
import 'backup.dart';
import 'company.dart';
import 'devices.dart';
import 'lock.dart';
import 'name_editor.dart';
import 'nickname.dart';
import 'notifications.dart';
import 'public_id.dart';
import 'recovery.dart';
import 'relays.dart';

/// Who this device's owner is for the others, and what concerns every chat.
class ProfileScreen extends StatefulWidget {
  const ProfileScreen({super.key});

  @override
  State<ProfileScreen> createState() => _ProfileScreenState();
}

class _ProfileScreenState extends State<ProfileScreen> {
  Profile? _profile;
  NicknameInfo? _nickname;
  RecoveryState _recovery = RecoveryState.unavailable;
  bool _working = false;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    // Again at every change: it could come from a browser.
    unawaited(_load(ModelScope.of(context).tacita));
  }

  Future<void> _load(Tacita tacita) async {
    try {
      final profile = await tacita.profile();
      final nickname = await tacita.nickname();
      final recovery = await tacita.recovery();
      if (!mounted) return;
      setState(() {
        _profile = profile;
        _nickname = nickname;
        _recovery = recovery;
      });
    } on Problem {
      // The banner of the chats says that they cannot be read.
    }
  }

  Future<void> _change(Future<void> Function(Tacita) change) async {
    if (_working) return;
    final tacita = ModelScope.read(context).tacita;
    setState(() => _working = true);
    await attempt(context, () => change(tacita));
    if (!mounted) return;
    setState(() => _working = false);
    await _load(tacita);
  }

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final model = ModelScope.of(context);
    final system = model.system;
    final profile = _profile;
    final muted = TextStyle(color: Palette.of(context).muted);
    void open(Widget screen) => unawaited(
      Navigator.of(context)
          .push(MaterialPageRoute<void>(builder: (_) => screen)),
    );
    return Scaffold(
      appBar: AppBar(title: Text(strings.profile)),
      body: SafeArea(
        child: profile == null
            ? const SizedBox.shrink()
            : PageList(
                children: [
                  PictureChoice(
                    name: profile.name,
                    picture: profile.picture,
                    change: _working ? null : _change,
                  ),
                  const SizedBox(height: 24),
                  NameEditor(
                    label: strings.profileName,
                    help: profile.name.isEmpty && profile.picture.isNotEmpty
                        ? strings.profileNameNeeded
                        : strings.profileNameHelp,
                    initial: profile.name,
                    save: (name) => model.tacita.setProfileName(name: name),
                  ),
                  const SizedBox(height: 16),
                  ListTile(
                    contentPadding: EdgeInsets.zero,
                    title: Text(strings.nickname),
                    subtitle: Text(switch (_nickname) {
                      NicknameInfo(:final name?, :final host?, lost: false) =>
                        strings.nicknameOn(name, host),
                      NicknameInfo(:final name?, lost: true) =>
                        strings.nicknameLost(name),
                      _ => strings.nicknameNone,
                    }, style: muted),
                    trailing: const Icon(Icons.chevron_right),
                    onTap: () => open(const NicknameScreen()),
                  ),
                  if (_recovery != RecoveryState.unavailable)
                    ListTile(
                      contentPadding: EdgeInsets.zero,
                      title: Text(strings.recovery),
                      subtitle: Text(
                        _recovery == RecoveryState.ready
                            ? strings.recoveryReady
                            : strings.recoveryMissing,
                        style: muted,
                      ),
                      trailing: const Icon(Icons.chevron_right),
                      onTap: () => open(const RecoveryKeyScreen()),
                    ),
                  const SizedBox(height: 16),
                  FilledButton.icon(
                    onPressed: () => open(const PublicIdScreen()),
                    icon: const Icon(Icons.qr_code),
                    label: Text(strings.shareContact),
                  ),
                  const SizedBox(height: 24),
                  SwitchListTile(
                    contentPadding: EdgeInsets.zero,
                    title: Text(strings.receipts),
                    subtitle: Text(strings.receiptsHelp, style: muted),
                    value: profile.receipts,
                    onChanged: (on) => unawaited(
                      _change((tacita) => tacita.setReceipts(wanted: on)),
                    ),
                  ),
                  for (final (label, screen) in [
                    if (system?.canNotify ?? false)
                      (strings.notifications, const NotificationsScreen()),
                    // They are of the device, and not of a page.
                    if (model.tacita is! RemoteTacita) ...[
                      (strings.lockTitle, const AppLockScreen()),
                      (strings.devices, const DevicesScreen()),
                      if (system != null)
                        (strings.backup, const BackupScreen()),
                    ],
                    (strings.relays, const RelaysScreen()),
                    (strings.companyMode, const CompanyScreen()),
                  ])
                    ListTile(
                      contentPadding: EdgeInsets.zero,
                      title: Text(label),
                      trailing: const Icon(Icons.chevron_right),
                      onTap: () => open(screen),
                    ),
                ],
              ),
      ),
    );
  }
}

/// The picture of the profile, with what can be done with it.
class PictureChoice extends StatefulWidget {
  const PictureChoice({
    required this.name,
    required this.picture,
    required this.change,
    super.key,
  });

  final String name;

  /// Empty if there is none, and null until it is known.
  final Uint8List? picture;

  /// Runs what changes it, and reads it again. Null while it cannot.
  final Future<void> Function(Future<void> Function(Tacita))? change;

  @override
  State<PictureChoice> createState() => _PictureChoiceState();
}

class _PictureChoiceState extends State<PictureChoice> {
  /// The one on the screen, so that it is read again only when it changes.
  MediaImage? _picture;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _read();
  }

  @override
  void didUpdateWidget(PictureChoice old) {
    super.didUpdateWidget(old);
    if (widget.picture != old.picture) _read();
  }

  void _read() {
    final tacita = ModelScope.of(context).tacita;
    final data = widget.picture;
    _picture = data == null || data.isEmpty
        ? null
        : MediaImage.data(tacita, data, side: Avatar.side);
  }

  Future<void> _choose(System system) => widget.change!((tacita) async {
    final data = await system.pick();
    if (data == null) return;
    final made = await prepare(tacita, data, purpose: PictureUse.profile);
    await tacita.setProfilePicture(picture: made.data);
  });

  Future<void> _remove() => widget.change!(
    (tacita) => tacita.setProfilePicture(picture: Uint8List(0)),
  );

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final free = widget.change != null;
    return Column(
      children: [
        Avatar(name: widget.name, picture: _picture, size: 112),
        if (ModelScope.of(context).system case final system?) ...[
          const SizedBox(height: 8),
          Wrap(
            alignment: WrapAlignment.center,
            children: [
              TextButton(
                onPressed: free ? () => unawaited(_choose(system)) : null,
                child: Text(
                  _picture == null ? strings.pictureAdd : strings.pictureChange,
                ),
              ),
              if (_picture != null)
                TextButton(
                  onPressed: free ? () => unawaited(_remove()) : null,
                  child: Text(strings.pictureRemove),
                ),
            ],
          ),
        ],
      ],
    );
  }
}
