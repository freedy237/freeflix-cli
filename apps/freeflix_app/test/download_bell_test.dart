import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/core/downloads_awake.dart';
import 'package:freeflix_app/src/rust/api/downloads.dart';

DownloadJob _job(String id, String status) => DownloadJob(
  id: id,
  title: 'Video $id',
  folder: '',
  status: status,
  percent: 0,
  speed: '',
  eta: '',
  received: 0,
  total: 0,
  path: '',
  error: '',
  quality: '',
  image: '',
  source: '',
  watched: false,
  createdAt: 0,
);

void main() {
  test('downloads are told once, after the last one', () {
    final bell = DownloadBell();
    // Finished another day.
    expect(bell.look([_job('old', 'completed')]), isEmpty);
    final old = _job('old', 'completed');
    expect(
      bell.look([old, _job('a', 'running'), _job('b', 'queued')]),
      isEmpty,
    );
    expect(
      bell.look([old, _job('a', 'completed'), _job('b', 'running')]),
      isEmpty,
    );
    final all = [old, _job('a', 'completed'), _job('b', 'completed')];
    // A film is playing: said after it.
    expect(bell.look(all, quiet: true), isEmpty);
    expect(bell.look(all), ['Video a', 'Video b']);
    expect(bell.look(all), isEmpty);
  });
}
