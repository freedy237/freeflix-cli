import 'package:material_ui/material_ui.dart';

/// The poster that was just tapped goes on to the page it opens. Each card has
/// a tag of its own: the same title is often in several rows.
class PosterFlight {
  PosterFlight._();

  static Object? _tag;
  static DateTime _at = DateTime(0);

  static void leave(Object tag) {
    _tag = tag;
    _at = DateTime.now();
  }

  /// For the page being opened; null when no poster led to it.
  static Object? land() {
    final tag = _tag;
    _tag = null;
    final late = DateTime.now().difference(_at) > const Duration(seconds: 1);
    return late ? null : tag;
  }

  /// The picture of the card flies both ways: it is already on screen, when
  /// the large one is still to be decoded.
  static Widget shuttle(
    BuildContext context,
    Animation<double> animation,
    HeroFlightDirection direction,
    BuildContext from,
    BuildContext to,
  ) => ((direction == HeroFlightDirection.push ? from : to).widget as Hero)
      .child;
}
