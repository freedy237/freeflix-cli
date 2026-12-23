import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';

/// The pages of the menu stay in memory, so that going from one to the other
/// is immediate. This tells such a page when it is on screen again.
///
/// Flutter stops the animations of what cannot be seen, behind another tab or
/// another page: that very signal is used here.
mixin ShownAware<T extends StatefulWidget> on State<T> {
  ValueListenable<bool>? _signal;
  bool _was = true;

  /// Nothing is on screen either when the application is in the background.
  bool get shown =>
      (_signal?.value ?? true) &&
      switch (WidgetsBinding.instance.lifecycleState) {
        AppLifecycleState.hidden ||
        AppLifecycleState.paused ||
        AppLifecycleState.detached => false,
        _ => true,
      };

  /// Back on screen; not called the first time.
  void onShown();

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final signal = TickerMode.getNotifier(context);
    if (identical(signal, _signal)) return;
    _signal?.removeListener(_check);
    _signal = signal..addListener(_check);
    _was = signal.value;
  }

  @override
  void dispose() {
    _signal?.removeListener(_check);
    super.dispose();
  }

  void _check() {
    final now = shown;
    if (now == _was) return;
    _was = now;
    // The signal comes while the tree is being built.
    if (now) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted && shown) onShown();
      });
    }
  }
}
