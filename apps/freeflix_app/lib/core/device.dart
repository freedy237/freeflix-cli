import 'dart:io';

import 'package:flutter/services.dart';

/// Held in the hand: the system does a part of the work, see MainActivity.kt and
/// Phone.swift.
final bool isPhone = Platform.isAndroid || Platform.isIOS;

/// A television: seen from the sofa, and driven with a remote.
bool isTv = const bool.fromEnvironment('TV');

Future<void> readDevice() async {
  if (!Platform.isAndroid || isTv) return;
  try {
    isTv = await _channel.invokeMethod<bool>('tv') ?? false;
  } catch (_) {
    // A phone then.
  }
}

const _channel = MethodChannel('app.freeflix/platform');

/// How mpv draws on a television when the video chip does not do it by itself,
/// see TvVideo. The graphics chip is a small one, and the picture goes to a
/// surface of its own size: finer ways to resize it cost a lot and change
/// nothing to it.
const tvPicture = {
  'scale': 'bilinear',
  'dscale': 'bilinear',
  'cscale': 'bilinear',
  'dither': 'no',
  'correct-downscaling': 'no',
  'linear-downscaling': 'no',
  'sigmoid-upscaling': 'no',
  'hdr-compute-peak': 'no',
  // When the chip does not know the format: a little less fine, but on time.
  'vd-lavc-fast': 'yes',
  'vd-lavc-skiploopfilter': 'nonref',
  // A busy processor must not cut the sound.
  'audio-buffer': '0.4',
};

/// Choose the rhythm of the television for a video of [rate] pictures a second,
/// or go back to the usual one with 0. With [exact], a film may get a screen of
/// 24 pictures a second: the buttons are then a little less smooth.
Future<void> matchScreen(double rate, {bool exact = false}) async {
  try {
    await _channel.invokeMethod<void>('matchScreen', {
      'rate': rate,
      'exact': exact,
    });
  } catch (_) {
    // The video plays at the usual rhythm.
  }
}

/// Pictures a second shown by the screen, when the system tells.
Future<double?> screenRate() async {
  try {
    return await _channel.invokeMethod<double>('screenRate');
  } catch (_) {
    return null;
  }
}
