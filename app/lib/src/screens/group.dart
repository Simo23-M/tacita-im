import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../badge.dart';
import '../layout.dart';
import '../model.dart';
import '../problem.dart';
import '../rust/api.dart';
import '../theme.dart';
import 'chats.dart';
import 'name_editor.dart';
import 'new_chat.dart';

/// Only people that there is already a chat with.
bool canBeInvited(ChatSummary chat) =>
    !chat.group && chat.company == null && chat.state == ChatState.ready;

class NewGroupScreen extends StatefulWidget {
  const NewGroupScreen({super.key});

  @override
  State<NewGroupScreen> createState() => _NewGroupScreenState();
}

class _NewGroupScreenState extends State<NewGroupScreen> with Submitting {
  final _group = TextEditingController();
  final _name = TextEditingController();
  final _chosen = <String>{};
  bool _proposed = false;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (_proposed) return;
    _proposed = true;
    unawaited(propose(ModelScope.of(context).tacita.lastName, _name));
  }

  @override
  void dispose() {
    _group.dispose();
    _name.dispose();
    super.dispose();
  }

  Future<void> _create() => submit((model) async {
    final group = await model.tacita.createGroup(
      name: _group.text,
      yourName: _name.text,
      chats: _chosen.toList(),
    );
    await model.reload();
    showChat(group);
  });

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final chats = ModelScope.of(context).chats ?? const [];
    return Scaffold(
      appBar: AppBar(title: Text(strings.newGroup)),
      body: SafeArea(
        child: PageList(
          children: [
            NameField(
              _group,
              label: strings.groupNameLabel,
              help: strings.groupNameHelp,
              autofocus: true,
            ),
            const SizedBox(height: 24),
            NameField.yours(_name, strings, help: strings.groupYourNameHelp),
            const SizedBox(height: 24),
            Label(strings.groupPeopleLabel),
            Text(
              strings.groupPeopleHelp,
              style: TextStyle(color: Palette.of(context).muted),
            ),
            const SizedBox(height: 8),
            for (final chat in chats.where(canBeInvited))
              CheckboxListTile(
                contentPadding: EdgeInsets.zero,
                title: Text(chatName(chat, strings)),
                value: _chosen.contains(chat.id),
                onChanged: (chosen) => setState(
                  () =>
                      chosen! ? _chosen.add(chat.id) : _chosen.remove(chat.id),
                ),
              ),
            const SizedBox(height: 32),
            ListenableBuilder(
              listenable: _group,
              builder: (context, _) => FilledButton(
                onPressed: busy || _chosen.isEmpty || _group.text.trim().isEmpty
                    ? null
                    : _create,
                child: Text(busy ? strings.connecting : strings.createGroup),
              ),
            ),
            problemText,
          ],
        ),
      ),
    );
  }
}

/// Asks what name to use in the group, then opens it.
Future<void> joinGroup(BuildContext context, GroupInvite invite) async {
  final joined = await showDialog<String>(
    context: context,
    builder: (_) => _JoinDialog(invite),
  );
  if (joined != null && context.mounted) Navigator.of(context).openChat(joined);
}

class _JoinDialog extends StatefulWidget {
  const _JoinDialog(this.invite);

  final GroupInvite invite;

  @override
  State<_JoinDialog> createState() => _JoinDialogState();
}

class _JoinDialogState extends State<_JoinDialog> with Submitting {
  final _name = TextEditingController();
  bool _proposed = false;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (_proposed) return;
    _proposed = true;
    unawaited(propose(ModelScope.of(context).tacita.lastName, _name));
  }

  @override
  void dispose() {
    _name.dispose();
    super.dispose();
  }

  Future<void> _join() => submit((model) async {
    final chat = await model.tacita.joinGroup(
      group: widget.invite.group,
      yourName: _name.text,
    );
    await model.reload();
    if (mounted) Navigator.of(context).pop(chat);
  });

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    return AlertDialog(
      title: Text(widget.invite.name),
      scrollable: true,
      content: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        mainAxisSize: MainAxisSize.min,
        children: [
          Text(strings.joinBody),
          const SizedBox(height: 24),
          NameField.yours(_name, strings, help: strings.groupYourNameHelp),
          problemText,
        ],
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.of(context).pop(),
          child: Text(strings.cancel),
        ),
        TextButton(onPressed: busy ? null : _join, child: Text(strings.join)),
      ],
    );
  }
}

/// The members of a group and what can be changed.
class GroupScreen extends StatefulWidget {
  const GroupScreen({required this.id, super.key});

  final String id;

  @override
  State<GroupScreen> createState() => _GroupScreenState();
}

class _GroupScreenState extends State<GroupScreen> {
  GroupInfo? _group;
  Object? _problem;

  /// Only the latest reading counts, if two overlap.
  int _reading = 0;

  /// Runs at first and whenever the model reports a change.
  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final model = ModelScope.of(context);
    // Just deleted: this screen is on its way out.
    if (_group != null && model.chat(widget.id) == null) return;
    unawaited(_load(model));
  }

  Future<void> _load(AppModel model) async {
    final reading = ++_reading;
    try {
      final group = await model.tacita.group(group: widget.id);
      if (mounted && reading == _reading) setState(() => _group = group);
    } catch (error) {
      if (mounted) setState(() => _problem = error);
    }
  }

  Future<void> _change(Future<void> Function(Tacita tacita) change) async {
    final model = ModelScope.of(context);
    setState(() => _problem = null);
    try {
      await change(model.tacita);
      await model.reload();
    } catch (error) {
      if (mounted) setState(() => _problem = error);
    }
  }

  Future<void> _remove(GroupMember member) async {
    final strings = Strings.of(context);
    final confirmed = await _confirm(
      title: strings.removeMember,
      body: strings.removeMemberBody(member.name),
      action: strings.removeMember,
    );
    if (!confirmed || !mounted) return;
    await _change(
      (tacita) => tacita.removeFromGroup(group: widget.id, member: member.id),
    );
  }

  Future<void> _leave({required bool closed}) async {
    final model = ModelScope.of(context);
    final strings = Strings.of(context);
    final navigator = Navigator.of(context);
    final confirmed = await _confirm(
      title: closed ? strings.deleteGroup : strings.leaveGroup,
      body: closed ? strings.deleteClosedBody : strings.leaveGroupBody,
      action: closed ? strings.delete : strings.leave,
    );
    if (!confirmed || !mounted) return;
    try {
      await model.delete(widget.id);
      navigator.popUntil((route) => route.isFirst);
    } catch (error) {
      if (mounted) setState(() => _problem = error);
    }
  }

  Future<bool> _confirm({
    required String title,
    required String body,
    required String action,
  }) async {
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        title: Text(title),
        content: Text(body),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(context).pop(false),
            child: Text(Strings.of(context).cancel),
          ),
          TextButton(
            onPressed: () => Navigator.of(context).pop(true),
            style: TextButton.styleFrom(
              foregroundColor: Theme.of(context).colorScheme.error,
            ),
            child: Text(action),
          ),
        ],
      ),
    );
    return confirmed ?? false;
  }

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final model = ModelScope.of(context);
    final chat = model.chat(widget.id);
    final closed = chat?.state == ChatState.closed;
    final group = _group;
    final muted = TextStyle(color: Palette.of(context).muted);
    final error = Theme.of(context).colorScheme.error;
    final heading = Theme.of(context).textTheme.titleMedium;
    return Scaffold(
      appBar: AppBar(title: Text(chatName(chat, strings))),
      body: SafeArea(
        child: Column(
          children: [
            Expanded(
              child: PageList(
                children: [
                  if (group != null && group.members.isNotEmpty && !closed) ...[
                    if (group.changing)
                      Padding(
                        padding: const EdgeInsets.only(bottom: 16),
                        child: Text(strings.groupChanging, style: muted),
                      ),
                    Text(
                      '${strings.members} (${group.members.length})',
                      style: heading,
                    ),
                    const SizedBox(height: 8),
                    for (final member in group.members)
                      _MemberRow(
                        member,
                        actions: group.youAdmin && !member.you
                            ? {
                                member.admin
                                    ? strings.dismissAdmin
                                    : strings.makeAdmin: () => _change(
                                  (tacita) => tacita.setGroupAdmin(
                                    group: widget.id,
                                    member: member.id,
                                    admin: !member.admin,
                                  ),
                                ),
                                strings.removeMember: () => _remove(member),
                              }
                            : const {},
                      ),
                    const SizedBox(height: 32),
                    if (group.youCanAdd) ...[
                      Text(strings.addPeople, style: heading),
                      const SizedBox(height: 8),
                      if (group.contacts.isEmpty)
                        Text(strings.noContacts, style: muted),
                      for (final contact in group.contacts)
                        ListTile(
                          contentPadding: EdgeInsets.zero,
                          title: Text(_guestName(contact, strings)),
                          trailing: const Icon(Icons.add),
                          onTap: () => unawaited(
                            _change(
                              (tacita) => tacita.inviteToGroup(
                                group: widget.id,
                                chat: contact.chat,
                              ),
                            ),
                          ),
                        ),
                      const SizedBox(height: 32),
                    ],
                    if (group.invited.isNotEmpty) ...[
                      Text(strings.invitedPeople, style: heading),
                      const SizedBox(height: 8),
                      for (final guest in group.invited)
                        ListTile(
                          contentPadding: EdgeInsets.zero,
                          title: Text(_guestName(guest, strings)),
                          trailing: IconButton(
                            tooltip: strings.cancelInvite(
                              _guestName(guest, strings),
                            ),
                            icon: const Icon(Icons.close),
                            onPressed: () => unawaited(
                              _change(
                                (tacita) => tacita.cancelGroupInvite(
                                  group: widget.id,
                                  chat: guest.chat,
                                ),
                              ),
                            ),
                          ),
                        ),
                      const SizedBox(height: 32),
                    ],
                    if (group.youAdmin) ...[
                      SwitchListTile(
                        contentPadding: EdgeInsets.zero,
                        title: Text(strings.everyoneAdds),
                        subtitle: Text(strings.everyoneAddsHelp, style: muted),
                        value: group.open,
                        // The relay decides whose change comes first.
                        onChanged: group.changing
                            ? null
                            : (open) => unawaited(
                                _change(
                                  (tacita) => tacita.openGroup(
                                    group: widget.id,
                                    open: open,
                                  ),
                                ),
                              ),
                      ),
                      const SizedBox(height: 32),
                      NameEditor(
                        label: strings.groupNameLabel,
                        help: strings.groupNameHelp,
                        initial: chat?.name ?? '',
                        save: (name) => model.tacita.renameGroup(
                          group: widget.id,
                          name: name,
                        ),
                      ),
                      const SizedBox(height: 32),
                    ],
                    NameEditor(
                      label: strings.yourNameLabel,
                      help: strings.groupYourNameHelp,
                      initial: chat?.yourName ?? '',
                      save: (name) => model.tacita.introduce(
                        chat: widget.id,
                        yourName: name,
                      ),
                    ),
                    const SizedBox(height: 40),
                  ],
                  OutlinedButton(
                    onPressed: () => unawaited(_leave(closed: closed)),
                    style: OutlinedButton.styleFrom(foregroundColor: error),
                    child: Text(
                      closed ? strings.deleteGroup : strings.leaveGroup,
                    ),
                  ),
                ],
              ),
            ),
            // Not in the page: it must be seen from any point of it.
            if (_problem case final problem?)
              Padding(
                padding: const EdgeInsets.all(24),
                child: Semantics(
                  liveRegion: true,
                  child: Text(
                    explain(problem, strings),
                    style: TextStyle(color: error),
                  ),
                ),
              ),
          ],
        ),
      ),
    );
  }
}

String _guestName(GroupGuest guest, Strings strings) =>
    guest.name.isEmpty ? strings.unnamed : guest.name;

class _MemberRow extends StatelessWidget {
  const _MemberRow(this.member, {required this.actions});

  final GroupMember member;
  final Map<String, Future<void> Function()> actions;

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final muted = TextStyle(color: Palette.of(context).muted);
    // Anyone can call themselves anything, so say when nobody here knows them.
    final about = [
      if (member.admin) strings.admin,
      if (member.theirName case final name?) strings.callsThemselves(name),
      if (!member.known && !member.you) strings.stranger,
    ];
    return ListTile(
      contentPadding: EdgeInsets.zero,
      title: Row(
        children: [
          Flexible(child: Text(member.you ? strings.you : member.name)),
          if (member.verified) const VerifiedBadge(),
        ],
      ),
      subtitle: about.isEmpty ? null : Text(about.join(' · '), style: muted),
      trailing: actions.isEmpty
          ? null
          : PopupMenuButton<Future<void> Function()>(
              tooltip: strings.memberActions(member.name),
              onSelected: (action) => unawaited(action()),
              itemBuilder: (_) => [
                for (final MapEntry(:key, :value) in actions.entries)
                  PopupMenuItem(value: value, child: Text(key)),
              ],
            ),
    );
  }
}
