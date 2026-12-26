import AVFoundation
import Flutter
import MediaPlayer
import Network
import UIKit
import UserNotifications

/// What only the iPhone can do for the application. Same names and same answers
/// as on Android, see MainActivity.kt.
final class Phone: NSObject, UNUserNotificationCenterDelegate {
  static let shared = Phone()

  private var pages: FlutterMethodChannel?
  private var player: FlutterMethodChannel?
  private var network: FlutterMethodChannel?
  private var cast: FlutterMethodChannel?
  private var asked = ""
  private var ownBrightness: CGFloat?
  private var monitor: NWPathMonitor?
  private var commandsReady = false
  private var rest: UIBackgroundTaskIdentifier = .invalid
  private let televisions = Televisions()

  func attach(_ messenger: FlutterBinaryMessenger) {
    FlutterMethodChannel(name: "app.freeflix/platform", binaryMessenger: messenger)
      .setMethodCallHandler { [weak self] call, result in self?.answer(call, result) }

    let pages = FlutterMethodChannel(name: "app.freeflix/pages", binaryMessenger: messenger)
    pages.setMethodCallHandler { [weak self] call, result in
      guard let self, call.method == "asked" else { return result(FlutterMethodNotImplemented) }
      result(self.asked)
      self.asked = ""
    }
    self.pages = pages

    let network = FlutterMethodChannel(name: "app.freeflix/network", binaryMessenger: messenger)
    network.setMethodCallHandler { [weak self] call, result in
      guard let self, call.method == "watch" else { return result(FlutterMethodNotImplemented) }
      self.watchNetwork()
      result(self.monitor?.currentPath.isExpensive ?? false)
    }
    self.network = network

    let player = FlutterMethodChannel(
      name: "app.freeflix/picture_in_picture", binaryMessenger: messenger)
    player.setMethodCallHandler { [weak self] call, result in
      switch call.method {
      case "enter": result(false)
      case "update":
        self?.show(call.arguments as? [String: Any] ?? [:])
        result(nil)
      default: result(FlutterMethodNotImplemented)
      }
    }
    self.player = player

    let cast = FlutterMethodChannel(name: "app.freeflix/cast", binaryMessenger: messenger)
    televisions.onFound = { [weak cast] found in cast?.invokeMethod("found", arguments: found) }
    cast.setMethodCallHandler { [weak self] call, result in
      switch call.method {
      case "search":
        self?.televisions.start()
        result(nil)
      case "stop":
        self?.televisions.stop()
        result(nil)
      default: result(FlutterMethodNotImplemented)
      }
    }
    self.cast = cast

    let center = NotificationCenter.default
    center.addObserver(
      self, selector: #selector(left), name: UIApplication.didEnterBackgroundNotification,
      object: nil)
    center.addObserver(
      self, selector: #selector(back), name: UIApplication.willEnterForegroundNotification,
      object: nil)
    center.addObserver(
      self, selector: #selector(interrupted(_:)),
      name: AVAudioSession.interruptionNotification, object: nil)
    center.addObserver(
      self, selector: #selector(soundMoved(_:)),
      name: AVAudioSession.routeChangeNotification, object: nil)
  }

  private func answer(_ call: FlutterMethodCall, _ result: @escaping FlutterResult) {
    switch call.method {
    case "folders": result(folders())
    case "requestStorage": result(true)
    case "tv": result(false)
    case "castNetwork": result(nil)
    case "castScreen": result(false)
    case "memory": result(Double(ProcessInfo.processInfo.physicalMemory))
    case "freeSpace": result(freeSpace())
    case "brightness": result(Double(UIScreen.main.brightness))
    case "setBrightness":
      setBrightness(call.arguments as? Double ?? -1)
      result(nil)
    case "keepAwake":
      UIApplication.shared.isIdleTimerDisabled = call.arguments as? Bool ?? false
      result(nil)
    case "openLink": openAddress(call.arguments as? String ?? "", result)
    case "openFolder":
      let folder = URL(fileURLWithPath: call.arguments as? String ?? "")
      // The Files application, on this very folder.
      openAddress(folder.absoluteString.replacingOccurrences(of: "file://", with: "shareddocuments://"), result)
    case "share": result(share(call.arguments as? [String: String] ?? [:]))
    case "allowNotifications":
      UNUserNotificationCenter.current()
        .requestAuthorization(options: [.alert, .sound]) { _, _ in }
      result(nil)
    case "notify":
      let about = call.arguments as? [String: String] ?? [:]
      let request = UNNotificationRequest(
        identifier: "now|" + (about["title"] ?? ""), content: news(about), trigger: nil)
      UNUserNotificationCenter.current().add(request)
      result(nil)
    case "reminders":
      plan(call.arguments as? String ?? "[]")
      result(nil)
    // The buttons of the phone keep the sound to themselves.
    default: result(FlutterMethodNotImplemented)
    }
  }

  // MARK: Files

  /// The videos go where the Files application shows them, under "FreeFlix CLI App".
  private func folders() -> [String: String] {
    let files = FileManager.default
    var videos = files.urls(for: .documentDirectory, in: .userDomainMask)[0]
    let state = files.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
      .appendingPathComponent("AutoFlixCLI")
    try? files.createDirectory(at: state, withIntermediateDirectories: true)
    // Films would fill the iCloud of the viewer.
    var values = URLResourceValues()
    values.isExcludedFromBackup = true
    try? videos.setResourceValues(values)
    return ["state": state.path, "downloads": videos.path]
  }

  private func freeSpace() -> Double? {
    let home = URL(fileURLWithPath: NSHomeDirectory())
    let values = try? home.resourceValues(forKeys: [.volumeAvailableCapacityForImportantUsageKey])
    return values?.volumeAvailableCapacityForImportantUsage.map { Double($0) }
  }

  private func setBrightness(_ level: Double) {
    if level < 0 {
      if let own = ownBrightness { UIScreen.main.brightness = own }
      ownBrightness = nil
      return
    }
    if ownBrightness == nil { ownBrightness = UIScreen.main.brightness }
    UIScreen.main.brightness = CGFloat(level)
  }

  // MARK: Other applications

  private func openAddress(_ address: String, _ result: @escaping FlutterResult) {
    guard let url = URL(string: address) else { return result(false) }
    UIApplication.shared.open(url, options: [:]) { result($0) }
  }

  private func share(_ about: [String: String]) -> Bool {
    var items: [Any] = []
    if let text = about["text"] { items.append(text) }
    if let file = about["file"] { items.append(URL(fileURLWithPath: file)) }
    guard !items.isEmpty, let window = window(), var top = window.rootViewController else {
      return false
    }
    while let next = top.presentedViewController { top = next }
    let sheet = UIActivityViewController(activityItems: items, applicationActivities: nil)
    // An iPad wants to know where the window comes from.
    sheet.popoverPresentationController?.sourceView = top.view
    sheet.popoverPresentationController?.sourceRect = CGRect(
      x: top.view.bounds.midX, y: top.view.bounds.midY, width: 1, height: 1)
    sheet.popoverPresentationController?.permittedArrowDirections = []
    top.present(sheet, animated: true)
    return true
  }

  private func window() -> UIWindow? {
    let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
    let windows = scenes.flatMap { $0.windows }
    return windows.first { $0.isKeyWindow } ?? windows.first
  }

  // MARK: Notifications

  /// Several at once make one sound.
  private var heardAt = Date.distantPast

  private func news(_ about: [String: String]) -> UNMutableNotificationContent {
    let content = content(about)
    guard about["later"] == nil else { return content }
    if Date().timeIntervalSince(heardAt) < 60 {
      content.sound = nil
    } else {
      heardAt = Date()
    }
    return content
  }

  private var categories: [String: UNNotificationCategory] = [:]

  /// The phone looks for the sounds of an application in this folder of its.
  /// It vibrates with them, unless the settings of the phone say no.
  private static let sound: UNNotificationSound = {
    let name = "freeflix-rappel-2.wav"
    let files = FileManager.default
    let key = FlutterDartProject.lookupKey(forAsset: "assets/sounds/rappel.wav")
    guard let given = Bundle.main.path(forResource: key, ofType: nil),
      let library = files.urls(for: .libraryDirectory, in: .userDomainMask).first
    else { return .default }
    let folder = library.appendingPathComponent("Sounds")
    let copy = folder.appendingPathComponent(name)
    if !files.fileExists(atPath: copy.path) {
      try? files.createDirectory(at: folder, withIntermediateDirectories: true)
      try? files.copyItem(at: URL(fileURLWithPath: given), to: copy)
    }
    guard files.fileExists(atPath: copy.path) else { return .default }
    return UNNotificationSound(named: UNNotificationSoundName(name))
  }()

  private func content(_ about: [String: String]) -> UNMutableNotificationContent {
    let content = UNMutableNotificationContent()
    content.title = about["title"] ?? ""
    content.body = about["text"] ?? ""
    content.sound = Phone.sound
    if let later = about["later"] {
      // The buttons under the notification, in the language of the application.
      var buttons = [UNNotificationAction(identifier: "later", title: later)]
      if let watch = about["watch"], !(about["page"] ?? "").isEmpty {
        buttons.insert(
          UNNotificationAction(identifier: "watch", title: watch, options: .foreground), at: 0)
      }
      let kind = buttons.count > 1 ? "call" : "call-short"
      content.categoryIdentifier = kind
      categories[kind] = UNNotificationCategory(
        identifier: kind, actions: buttons, intentIdentifiers: [])
      UNUserNotificationCenter.current().setNotificationCategories(Set(categories.values))
    }
    content.userInfo = ["page": about["page"] ?? ""]
    return content
  }

  /// The phone tells them by itself, the application closed.
  private func plan(_ text: String) {
    let all = (try? JSONSerialization.jsonObject(with: Data(text.utf8))) as? [[String: Any]] ?? []
    let center = UNUserNotificationCenter.current()
    center.getPendingNotificationRequests { waiting in
      DispatchQueue.main.async { self.replace(waiting, with: all) }
    }
  }

  private func replace(_ waiting: [UNNotificationRequest], with all: [[String: Any]]) {
    let center = UNUserNotificationCenter.current()
    center.removePendingNotificationRequests(
      withIdentifiers: waiting.map(\.identifier).filter { $0.hasPrefix("reminder|") })
    // A phone keeps 64 of them: the first to come.
    for one in all.prefix(60) {
      guard let at = (one["at"] as? NSNumber)?.doubleValue else { continue }
      let wait = at - Date().timeIntervalSince1970
      guard wait > 1 else { continue }
      let about = one.compactMapValues { $0 as? String }
      center.add(
        UNNotificationRequest(
          identifier: "reminder|\(about["title"] ?? "")|\(Int(at))",
          content: content(about),
          trigger: UNTimeIntervalNotificationTrigger(timeInterval: wait, repeats: false)))
    }
  }

  func userNotificationCenter(
    _ center: UNUserNotificationCenter, willPresent notification: UNNotification,
    withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void
  ) {
    completionHandler([.banner, .list, .sound])
  }

  func userNotificationCenter(
    _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
    withCompletionHandler completionHandler: @escaping () -> Void
  ) {
    if response.actionIdentifier == "later" {
      let request = response.notification.request
      center.add(
        UNNotificationRequest(
          identifier: "later|" + request.identifier, content: request.content,
          trigger: UNTimeIntervalNotificationTrigger(timeInterval: 300, repeats: false)))
      completionHandler()
      return
    }
    let page = response.notification.request.content.userInfo["page"] as? String ?? ""
    DispatchQueue.main.async {
      if !page.isEmpty {
        // Kept too: the interface may not be there yet.
        self.asked = page
        self.pages?.invokeMethod("open", arguments: page) { answer in
          if !(answer is FlutterError), !FlutterMethodNotImplemented.isEqual(answer) {
            self.asked = ""
          }
        }
      }
      completionHandler()
    }
  }

  // MARK: Network

  private func watchNetwork() {
    guard monitor == nil else { return }
    let monitor = NWPathMonitor()
    monitor.pathUpdateHandler = { [weak self] path in
      self?.network?.invokeMethod("metered", arguments: path.isExpensive || path.isConstrained)
    }
    monitor.start(queue: .main)
    self.monitor = monitor
  }

  // MARK: Player

  private func command(_ name: String, _ seconds: Double = 0) {
    player?.invokeMethod("command", arguments: ["name": name, "position": seconds * 1000])
  }

  /// The control centre and the lock screen.
  private func show(_ about: [String: Any]) {
    let info = MPNowPlayingInfoCenter.default()
    guard about["player"] as? Bool == true, about["elsewhere"] as? Bool != true else {
      info.nowPlayingInfo = nil
      return
    }
    prepareCommands()
    let playing = about["playing"] as? Bool ?? false
    let duration = (about["duration"] as? NSNumber)?.doubleValue ?? 0
    let position = (about["position"] as? NSNumber)?.doubleValue ?? 0
    var now: [String: Any] = [
      MPMediaItemPropertyTitle: about["title"] as? String ?? "FreeFlix CLI App",
      MPMediaItemPropertyArtist: about["subtitle"] as? String ?? "",
      MPNowPlayingInfoPropertyMediaType: MPNowPlayingInfoMediaType.video.rawValue,
      MPNowPlayingInfoPropertyPlaybackRate: playing ? 1.0 : 0.0,
      MPNowPlayingInfoPropertyIsLiveStream: duration <= 0,
    ]
    if duration > 0 {
      now[MPMediaItemPropertyPlaybackDuration] = duration / 1000
      now[MPNowPlayingInfoPropertyElapsedPlaybackTime] = position / 1000
    }
    info.nowPlayingInfo = now
    let center = MPRemoteCommandCenter.shared()
    center.nextTrackCommand.isEnabled = about["next"] as? Bool ?? false
    center.previousTrackCommand.isEnabled = about["previous"] as? Bool ?? false
    center.changePlaybackPositionCommand.isEnabled = duration > 0
    if playing {
      // Heard even when the button on the side is on silent.
      let session = AVAudioSession.sharedInstance()
      try? session.setCategory(.playback, mode: .moviePlayback)
      try? session.setActive(true)
    }
  }

  private func prepareCommands() {
    guard !commandsReady else { return }
    commandsReady = true
    let center = MPRemoteCommandCenter.shared()
    let buttons: [(MPRemoteCommand, String)] = [
      (center.playCommand, "play"), (center.pauseCommand, "pause"),
      (center.togglePlayPauseCommand, "toggle"), (center.nextTrackCommand, "next"),
      (center.previousTrackCommand, "previous"),
    ]
    for (button, name) in buttons {
      button.addTarget { [weak self] _ in
        self?.command(name)
        return .success
      }
    }
    center.changePlaybackPositionCommand.addTarget { [weak self] event in
      guard let event = event as? MPChangePlaybackPositionCommandEvent else {
        return .commandFailed
      }
      self?.command("seek", event.positionTime)
      return .success
    }
  }

  /// A call, an alarm.
  @objc private func interrupted(_ note: Notification) {
    let kind = note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt
    if kind == AVAudioSession.InterruptionType.began.rawValue {
      DispatchQueue.main.async { self.command("pause") }
    }
  }

  /// Earphones taken off: nobody wants the film out loud.
  @objc private func soundMoved(_ note: Notification) {
    let why = note.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt
    if why == AVAudioSession.RouteChangeReason.oldDeviceUnavailable.rawValue {
      DispatchQueue.main.async { self.command("pause") }
    }
  }

  // MARK: Leaving

  /// The system grants half a minute: a piece on its way is not lost.
  @objc private func left() {
    guard rest == .invalid else { return }
    rest = UIApplication.shared.beginBackgroundTask { [weak self] in self?.back() }
  }

  @objc private func back() {
    guard rest != .invalid else { return }
    UIApplication.shared.endBackgroundTask(rest)
    rest = .invalid
  }
}

/// The Chromecasts of the house. An application may not search by itself on an
/// iPhone: the system does it, and asks the viewer once.
final class Televisions: NSObject, NetServiceBrowserDelegate, NetServiceDelegate {
  var onFound: (([String: Any]) -> Void)?
  private var browser: NetServiceBrowser?
  private var known: [NetService] = []

  func start() {
    stop()
    let browser = NetServiceBrowser()
    browser.delegate = self
    browser.searchForServices(ofType: "_googlecast._tcp.", inDomain: "local.")
    self.browser = browser
  }

  func stop() {
    browser?.stop()
    browser = nil
    known.forEach { $0.stop() }
    known = []
  }

  func netServiceBrowser(
    _ browser: NetServiceBrowser, didFind service: NetService, moreComing: Bool
  ) {
    known.append(service)
    service.delegate = self
    service.resolve(withTimeout: 6)
  }

  func netServiceDidResolveAddress(_ sender: NetService) {
    guard let host = sender.addresses?.compactMap(Televisions.address).first else { return }
    let facts = NetService.dictionary(fromTXTRecord: sender.txtRecordData() ?? Data())
      .mapValues { String(decoding: $0, as: UTF8.self) }
    // The first ability is the picture: a speaker does not have it.
    if let abilities = Int(facts["ca"] ?? ""), abilities & 1 == 0 { return }
    onFound?([
      "name": facts["fn"] ?? "Chromecast", "model": facts["md"] ?? "",
      "host": host, "port": sender.port,
    ])
  }

  private static func address(_ data: Data) -> String? {
    var name = [CChar](repeating: 0, count: Int(NI_MAXHOST))
    let done = data.withUnsafeBytes { raw -> Bool in
      guard let place = raw.bindMemory(to: sockaddr.self).baseAddress,
        place.pointee.sa_family == sa_family_t(AF_INET)
      else { return false }
      return getnameinfo(
        place, socklen_t(data.count), &name, socklen_t(name.count), nil, 0, NI_NUMERICHOST) == 0
    }
    return done ? String(cString: name) : nil
  }
}
