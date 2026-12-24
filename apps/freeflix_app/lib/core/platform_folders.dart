import 'dart:io';

import 'package:flutter/services.dart';

import '../src/rust/api/simple.dart';
import 'device.dart';

const _channel = MethodChannel('app.freeflix/platform');

/// A phone has no home directory of its own: tell the Rust core where to keep the history
/// and the downloads. Does nothing on the other systems.
Future<void> preparePlatformFolders() async {
  if (!isPhone) return;
  final folders = await _channel.invokeMapMethod<String, String>('folders');
  final state = folders?['state'];
  final downloads = folders?['downloads'];
  if (state == null || downloads == null) return;
  setPlatformFolders(state: state, downloads: downloads);
}

/// Folder of the videos on a phone, in reach of its other applications.
Future<String> publicDownloads() async {
  final folders = await _channel.invokeMapMethod<String, String>('folders');
  return folders!['downloads']!;
}

/// Ask for the right to write in the Download folder, on the Android versions
/// that need it.
Future<bool> ensureDownloadAccess() async {
  if (!Platform.isAndroid) return true;
  return await _channel.invokeMethod<bool>('requestStorage') ?? false;
}
