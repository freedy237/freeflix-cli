/// Where the viewer really is in a film.
///
/// mpv says "zero" each time a link opens, and keeps saying it when the link
/// fails: believing it starts the film again from its beginning as soon as the
/// connection goes wrong. Only what really plays counts here, and nobody but
/// the viewer goes back.
class ViewerPlace {
  static const _near = Duration(seconds: 20);

  /// How long a video may take to go where it was sent.
  static const _patience = Duration(seconds: 12);

  Duration _reached = Duration.zero;

  /// Where an opening or a jump must lead. Until then, what mpv says is not
  /// the place of the viewer.
  Duration? _goal = Duration.zero;
  bool _ready = false;
  bool _asked = false;
  int _turn = 0;
  Duration? _first;
  DateTime? _sent;
  Duration? _returned;

  /// The video plays where the viewer is.
  bool get sure => _goal == null;

  /// The place of the viewer, when mpv says [told].
  Duration at(Duration told) =>
      _goal ?? (told > Duration.zero ? told : _reached);

  /// Another video: nothing is known of it, and the one before may still
  /// speak for a moment.
  void forget() {
    _reached = Duration.zero;
    _returned = null;
    opening(Duration.zero);
  }

  /// A link is given to mpv, to be read from [start].
  int opening(Duration start) {
    _goal = start;
    _ready = _asked = false;
    _first = null;
    _sent = null;
    return ++_turn;
  }

  /// From now on, mpv speaks of that link.
  void opened(int turn) {
    if (turn == _turn) _ready = true;
  }

  /// The viewer goes to [target].
  void moved(Duration target, DateTime now) {
    final pending = _goal != null && !_ready;
    _goal = target;
    _first = null;
    // A link that is not open yet will have to be sent there.
    _sent = pending ? null : now;
    _asked = true;
    _returned = null;
  }

  /// mpv says [told]. Returns the place to send it back to, if it plays
  /// somewhere else.
  Duration? tell(Duration told, DateTime now) {
    if (told <= Duration.zero) return null;
    final goal = _goal;
    if (goal == null && told >= _reached - _near) {
      _reached = told;
      _first = null;
      return null;
    }
    if (goal != null && !_ready) return null;
    // Two places that follow each other: it really plays there.
    final first = _first;
    if (first == null || told < first) _first = told;
    if (first == null || told <= first) return null;
    final target = goal ?? _reached;
    final anywhere = goal == Duration.zero && !_asked;
    if (anywhere || (told - target).abs() <= _near) return _settle(told);
    final sent = _sent;
    if (sent != null) {
      // Some videos cannot be read from their middle.
      return now.difference(sent) < _patience ? null : _settle(told);
    }
    final returned = _returned;
    if (goal == null &&
        returned != null &&
        (returned - target).abs() < const Duration(minutes: 1)) {
      // Its clock goes back there by itself: it is made like that.
      return _settle(told);
    }
    if (goal == null) _returned = target;
    _goal = target;
    _ready = true;
    _first = null;
    _sent = now;
    return target;
  }

  Duration? _settle(Duration told) {
    _reached = told;
    _goal = _first = _sent = null;
    _asked = false;
    return null;
  }
}
