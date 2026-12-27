import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../model.dart';
import '../problem.dart';

/// A name that is saved on its own, with a button beside it.
class NameEditor extends StatefulWidget {
  const NameEditor({
    required this.label,
    required this.help,
    required this.initial,
    required this.save,
    this.hint,
    super.key,
  });

  final String label;
  final String help;
  final String? hint;
  final String initial;
  final Future<void> Function(String) save;

  @override
  State<NameEditor> createState() => _NameEditorState();
}

class _NameEditorState extends State<NameEditor> {
  late final _name = TextEditingController(text: widget.initial);

  /// How the last saving went.
  String? _outcome;

  @override
  void dispose() {
    _name.dispose();
    super.dispose();
  }

  Future<void> _save() async {
    final model = ModelScope.of(context);
    final strings = Strings.of(context);
    FocusScope.of(context).unfocus();
    String result;
    try {
      await widget.save(_name.text);
      await model.reload();
      result = strings.saved;
    } catch (error) {
      result = explain(error, strings);
    }
    if (mounted) setState(() => _outcome = result);
  }

  @override
  Widget build(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.start,
    children: [
      Text(widget.label, style: Theme.of(context).textTheme.titleMedium),
      const SizedBox(height: 8),
      TextField(
        controller: _name,
        maxLength: 60,
        enableIMEPersonalizedLearning: false,
        textCapitalization: TextCapitalization.words,
        textInputAction: TextInputAction.done,
        onChanged: (_) => setState(() => _outcome = null),
        onSubmitted: (_) => unawaited(_save()),
        decoration: InputDecoration(
          hintText: widget.hint,
          helperText: _outcome ?? widget.help,
          helperMaxLines: 3,
          counterText: '',
          suffixIcon: IconButton(
            tooltip: Strings.of(context).save,
            icon: const Icon(Icons.check),
            onPressed: () => unawaited(_save()),
          ),
        ),
      ),
    ],
  );
}
