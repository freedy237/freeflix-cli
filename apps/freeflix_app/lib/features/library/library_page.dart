import 'package:material_ui/material_ui.dart';

import '../../design/widgets.dart';

class LibraryPage extends StatelessWidget {
  const LibraryPage({super.key});

  @override
  Widget build(BuildContext context) {
    return SafeArea(
      child: SingleChildScrollView(
        padding: const EdgeInsets.fromLTRB(32, 34, 32, 48),
        child: Center(
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 1100),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                const PageHeader(title: 'Ma liste', subtitle: 'Vos favoris'),
                EmptyState(
                  icon: Icons.bookmark_add_outlined,
                  title: 'Votre liste est encore vide',
                  message:
                      'Les favoris et les reprises seront enregistrés localement, sans compte. Cette page sera branchée après la recherche.',
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}
