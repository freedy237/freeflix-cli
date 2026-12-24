import 'package:material_ui/material_ui.dart';

import '../core/folders.dart';
import '../core/i18n.dart';
import 'tokens.dart';

/// Choose a folder by going through them, without typing an address. The same
/// on a computer, a phone and a television. Null when nothing is chosen.
Future<String?> pickFolder(BuildContext context, {String start = ''}) =>
    showDialog<String>(
      context: context,
      builder: (context) => _FolderPicker(start: start),
    );

class _FolderPicker extends StatefulWidget {
  const _FolderPicker({required this.start});

  final String start;

  @override
  State<_FolderPicker> createState() => _FolderPickerState();
}

class _FolderPickerState extends State<_FolderPicker> {
  List<Place> _places = const [];

  /// Empty: the usual places are shown.
  String _path = '';
  List<String> _inside = const [];
  bool _loading = true;
  bool _writable = false;
  String _notice = '';

  @override
  void initState() {
    super.initState();
    _begin();
  }

  Future<void> _begin() async {
    final places = await usualPlaces();
    if (!mounted) return;
    setState(() {
      _places = places;
      _loading = false;
    });
    if (widget.start.isNotEmpty) await _open(widget.start, first: true);
  }

  Future<void> _open(String path, {bool first = false}) async {
    if (path.isEmpty) {
      setState(() {
        _path = '';
        _notice = '';
      });
      return;
    }
    setState(() => _loading = true);
    final (inside, writable) = await (foldersIn(path), canWriteIn(path)).wait;
    if (!mounted) return;
    setState(() {
      _loading = false;
      // The folder of the settings may be gone, or not made yet.
      if (first && !writable && inside.isEmpty) return;
      _path = path;
      _inside = inside;
      _writable = writable;
      _notice = '';
    });
  }

  /// Back to the places once above the one that was entered.
  void _up() {
    final parent = parentOf(_path);
    final top = _places.any((place) => place.path == _path);
    _open(top || parent == null ? '' : parent);
  }

  Future<void> _create() async {
    final name = await showDialog<String>(
      context: context,
      builder: (context) => const _NameDialog(),
    );
    if (name == null || name.isEmpty || !mounted) return;
    final path = joined(_path, name);
    try {
      await makeFolder(path);
      await _open(path);
    } catch (_) {
      if (mounted)
        setState(() => _notice = tr('Ce dossier n’a pas pu être créé.'));
    }
  }

  @override
  Widget build(BuildContext context) {
    final atHome = _path.isEmpty;
    final rows = atHome
        ? [
            for (final place in _places)
              _row(Icons.folder_special_rounded, place.name, place.path),
          ]
        : [
            for (final folder in _inside)
              _row(Icons.folder_rounded, nameOf(folder), folder),
          ];
    return AlertDialog(
      backgroundColor: AppColors.surface,
      title: Text(tr('Où ranger les vidéos ?')),
      contentPadding: const EdgeInsets.fromLTRB(12, 14, 12, 0),
      content: SizedBox(
        width: 520,
        height: MediaQuery.sizeOf(context).height * 0.55,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            if (!atHome)
              Row(
                children: [
                  IconButton(
                    tooltip: tr('Dossier précédent'),
                    onPressed: _loading ? null : _up,
                    icon: const Icon(Icons.arrow_upward_rounded),
                  ),
                  Expanded(
                    child: Text(
                      _path,
                      maxLines: 2,
                      overflow: TextOverflow.ellipsis,
                      style: const TextStyle(color: AppColors.muted),
                    ),
                  ),
                  IconButton(
                    tooltip: tr('Nouveau dossier'),
                    onPressed: _writable && !_loading ? _create : null,
                    icon: const Icon(Icons.create_new_folder_outlined),
                  ),
                ],
              ),
            SizedBox(
              height: 2,
              child: _loading ? const LinearProgressIndicator() : null,
            ),
            const SizedBox(height: 4),
            Expanded(
              child: rows.isEmpty && !_loading
                  ? Center(
                      child: Text(
                        tr('Pas d’autre dossier ici.'),
                        style: const TextStyle(color: AppColors.muted),
                      ),
                    )
                  : Material(
                      type: MaterialType.transparency,
                      child: ListView.builder(
                        itemCount: rows.length,
                        itemBuilder: (context, index) => rows[index],
                      ),
                    ),
            ),
            if (_notice.isNotEmpty || (!atHome && !_loading && !_writable))
              Padding(
                padding: const EdgeInsets.all(10),
                child: Text(
                  _notice.isNotEmpty
                      ? _notice
                      : tr(
                          'FreeFlix CLI App ne peut pas écrire dans ce dossier.',
                        ),
                  style: const TextStyle(color: AppColors.warning),
                ),
              ),
          ],
        ),
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.pop(context),
          child: Text(tr('Annuler')),
        ),
        FilledButton(
          onPressed: atHome || _loading || !_writable
              ? null
              : () => Navigator.pop(context, _path),
          child: Text(tr('Choisir ce dossier')),
        ),
      ],
    );
  }

  Widget _row(IconData icon, String name, String path) => ListTile(
    leading: Icon(icon, color: AppColors.accent),
    title: Text(name, maxLines: 1, overflow: TextOverflow.ellipsis),
    trailing: const Icon(Icons.chevron_right_rounded, color: AppColors.muted),
    onTap: _loading ? null : () => _open(path),
  );
}

class _NameDialog extends StatefulWidget {
  const _NameDialog();

  @override
  State<_NameDialog> createState() => _NameDialogState();
}

class _NameDialogState extends State<_NameDialog> {
  final _name = TextEditingController(text: 'FreeFlix');

  @override
  void dispose() {
    _name.dispose();
    super.dispose();
  }

  void _done() => Navigator.pop(
    context,
    // What no system accepts in a name.
    _name.text.replaceAll(RegExp(r'[\\/:*?"<>|]'), ' ').trim(),
  );

  @override
  Widget build(BuildContext context) => AlertDialog(
    backgroundColor: AppColors.surface,
    title: Text(tr('Nouveau dossier')),
    content: TextField(
      controller: _name,
      autofocus: true,
      onSubmitted: (_) => _done(),
    ),
    actions: [
      TextButton(
        onPressed: () => Navigator.pop(context),
        child: Text(tr('Annuler')),
      ),
      FilledButton(onPressed: _done, child: Text(tr('Créer'))),
    ],
  );
}
