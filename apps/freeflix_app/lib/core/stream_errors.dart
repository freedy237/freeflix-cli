/// Whether mpv only reports a piece of sound or picture it could not decode.
/// It skips the piece and goes on: common where a downloaded stream starts,
/// or when playback resumes in the middle. This never says a video is dead.
bool isSkippedPiece(String message) {
  final lower = message.toLowerCase();
  return lower.contains('error decoding audio') ||
      lower.contains('error decoding video') ||
      lower.contains('error while decoding frame');
}

/// Whether a decoder did not open. mpv then tries another one by itself: only
/// a picture that never comes tells that the video cannot be shown.
bool isDecoderTrouble(String message) {
  final lower = message.toLowerCase();
  return lower.contains('could not open codec') ||
      lower.contains('failed to initialize a decoder') ||
      lower.contains('hardware decoding');
}
