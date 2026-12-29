import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../layout.dart';
import '../model.dart';
import '../system.dart';
import '../theme.dart';

/// Receiving messages while the app is closed: one switch, and what may hinder it or be
/// in the way.
class NotificationsScreen extends StatelessWidget {
  const NotificationsScreen({super.key});

  @override
  Widget build(BuildContext context) {
    final model = ModelScope.of(context);
    final strings = Strings.of(context);
    final muted = TextStyle(color: Palette.of(context).muted);
    final status = model.background;
    return Scaffold(
      appBar: AppBar(title: Text(strings.notifications)),
      body: SafeArea(
        child: status == null
            ? const SizedBox.shrink()
            : PageList(
                children: [
                  SwitchListTile(
                    contentPadding: EdgeInsets.zero,
                    title: Text(strings.backgroundTitle),
                    value: status.on,
                    onChanged: (on) => unawaited(model.setBackground(on)),
                  ),
                  Padding(
                    padding: const EdgeInsets.only(top: 8, bottom: 24),
                    child: Text(
                      isDesktop
                          ? strings.backgroundBodyDesktop
                          : strings.backgroundBody,
                      style: muted,
                    ),
                  ),
                  if (!status.allowed &&
                      (status.on || model.notificationsRefused))
                    _Obstacle(
                      text: strings.notAllowed,
                      action: strings.openSettings,
                      onPressed: model.system!.openSettings,
                    ),
                  if (status case BackgroundStatus(on: true, battery: false))
                    _Obstacle(
                      text: strings.batteryLimited,
                      action: strings.allow,
                      onPressed: model.system!.allowBattery,
                    ),
                  if (status case BackgroundStatus(
                    on: true,
                    allowed: true,
                    notice: true,
                  ))
                    _Obstacle(
                      text: strings.fixedNotice,
                      action: strings.hideNotice,
                      onPressed: model.system!.openNoticeSettings,
                    ),
                ],
              ),
      ),
    );
  }
}

/// Whether to receive messages while the app is closed. The system asks for its permission
/// only after a yes.
class BackgroundDialog extends StatelessWidget {
  const BackgroundDialog({super.key});

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    return AlertDialog(
      icon: const Icon(Icons.notifications_none),
      title: Text(strings.askBackground),
      scrollable: true,
      content: Text(strings.askBackgroundBody),
      actions: [
        TextButton(
          onPressed: () => Navigator.of(context).pop(false),
          child: Text(strings.notNow),
        ),
        TextButton(
          onPressed: () => Navigator.of(context).pop(true),
          child: Text(strings.turnOn),
        ),
      ],
    );
  }
}

/// Something that only the settings of the system can change.
class _Obstacle extends StatelessWidget {
  const _Obstacle({
    required this.text,
    required this.action,
    required this.onPressed,
  });

  final String text;
  final String action;
  final Future<void> Function() onPressed;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.only(bottom: 24),
    child: Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(text),
        const SizedBox(height: 12),
        OutlinedButton(
          onPressed: () => unawaited(onPressed()),
          child: Text(action),
        ),
      ],
    ),
  );
}
