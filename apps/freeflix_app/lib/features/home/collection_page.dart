import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../design/smooth_scroll.dart';
import '../../core/i18n.dart';
import '../../design/rail.dart';
import '../../design/tokens.dart';
import '../../design/touches.dart';
import '../../design/widgets.dart';
import '../../src/rust/api/media.dart';

/// Every title of a rail of the home, on a page.
class CollectionPage extends StatelessWidget {
  const CollectionPage({super.key, required this.section});

  final HomeSection section;

  @override
  Widget build(BuildContext context) {
    final gutter = pagePadding(context).left;
    return Scaffold(
      backgroundColor: Look.bg,
      appBar: AppBar(
        backgroundColor: Look.bg,
        title: Text(tr(section.title)),
        leading: IconButton(
          tooltip: tr('Retour'),
          onPressed: () => context.canPop() ? context.pop() : context.go('/'),
          icon: const Icon(Icons.arrow_back_rounded),
        ),
      ),
      body: LayoutBuilder(
        builder: (context, constraints) {
          final room = constraints.maxWidth - gutter * 2;
          final columns = (room / (Rail.posterWidth(context) + 16))
              .floor()
              .clamp(2, 12);
          final width = (room - (columns - 1) * 16) / columns;
          return BackToTop(
            child: SmoothScroll(
              builder: (context, controller) => GridView.builder(
                controller: controller,
                padding: EdgeInsets.fromLTRB(gutter, 12, gutter, 40),
                gridDelegate: SliverGridDelegateWithFixedCrossAxisCount(
                  crossAxisCount: columns,
                  crossAxisSpacing: 16,
                  mainAxisSpacing: 14,
                  mainAxisExtent: width * 1.5 + PosterCard.textHeight(context),
                ),
                itemCount: section.items.length,
                itemBuilder: (context, index) {
                  final card = section.items[index];
                  return PosterCard(
                    card: card,
                    image: card.image,
                    title: card.title,
                    icon: card.kind == 'movie'
                        ? Icons.movie_rounded
                        : Icons.tv_rounded,
                    onTap: () => context.push(
                      Uri(
                        path: '/detail',
                        queryParameters: {
                          'source': card.source,
                          'url': card.url,
                          'kind': card.kind,
                          'title': card.title,
                          'image': card.image,
                        },
                      ).toString(),
                    ),
                  );
                },
              ),
            ),
          );
        },
      ),
    );
  }
}
