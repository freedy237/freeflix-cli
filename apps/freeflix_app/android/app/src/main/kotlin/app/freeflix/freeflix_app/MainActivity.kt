package app.freeflix.freeflix_app

import android.Manifest
import android.app.PendingIntent
import android.app.PictureInPictureParams
import android.app.RemoteAction
import android.app.UiModeManager
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.Icon
import android.media.AudioManager
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.Uri
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.os.PowerManager
import android.provider.Settings
import android.util.Log
import android.util.Rational
import androidx.annotation.RequiresApi
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.android.TransparencyMode
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import java.io.File

class MainActivity : FlutterActivity() {
    private var pendingPermission: MethodChannel.Result? = null
    private var pictureInPicture: MethodChannel? = null
    private var playing = false
    private var toggleReceiver: BroadcastReceiver? = null
    private var playback: Playback? = null
    private var network: ConnectivityManager.NetworkCallback? = null
    private var pages: MethodChannel? = null
    private var page = ""
    private var tvVideo: TvVideo? = null
    private var allowanceAsked = false

    /** Boxes and sticks do not all name themselves in the same way. */
    private fun television(): Boolean {
        val modes = getSystemService(Context.UI_MODE_SERVICE) as? UiModeManager
        return modes?.currentModeType == Configuration.UI_MODE_TYPE_TELEVISION ||
            packageManager.hasSystemFeature(PackageManager.FEATURE_LEANBACK) ||
            packageManager.hasSystemFeature("amazon.hardware.fire_tv")
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // Seen through the interface until the first page is drawn.
        if (television()) window.setBackgroundDrawable(ColorDrawable(Color.BLACK))
    }

    /** On a television the video is under the interface, see [TvVideo]. */
    override fun getTransparencyMode(): TransparencyMode =
        if (television()) TransparencyMode.transparent else super.getTransparencyMode()

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        askForTheSmoothestScreen()
        NativeBridge.start(this)
        ReleaseJob.plan(this)
        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, CHANNEL)
            .setMethodCallHandler { call, result ->
                when (call.method) {
                    "folders" -> result.success(folders())
                    "requestStorage" -> requestStorage(result)
                    "allowNotifications" -> {
                        allowNotifications()
                        result.success(null)
                    }
                    "notify" -> {
                        Notices.show(
                            this,
                            call.argument("title") ?: "",
                            call.argument("text") ?: "",
                            call.argument("page") ?: "",
                            call.argument<String>("later")?.let {
                                Call(0, call.argument("watch") ?: "", it)
                            },
                        )
                        result.success(null)
                    }
                    "freeSpace" -> result.success(cacheDir.usableSpace.toDouble())
                    "castNetwork" -> {
                        holdNetwork(call.arguments == true)
                        result.success(null)
                    }
                    "castScreen" -> result.success(openScreenSharing())
                    "share" -> result.success(share(call))
                    "openFolder" -> result.success(openFolder(call.arguments as String))
                    "storages" -> result.success(storages())
                    "openLink" -> result.success(openLink(call.arguments as String))
                    "memory" -> result.success(memory())
                    "reminders" -> {
                        Reminders.plan(this, call.arguments as String)
                        result.success(null)
                    }
                    "tv" -> result.success(television())
                    "matchScreen" -> {
                        matchScreen(
                            call.argument<Double>("rate")?.toFloat() ?: 0f,
                            call.argument<Boolean>("exact") == true,
                        )
                        result.success(null)
                    }
                    "screenRate" -> result.success(shownOn()?.refreshRate?.toDouble())
                    "updateFolder" -> result.success(File(cacheDir, "updates").path)
                    "updatesItself" -> result.success(Build.VERSION.SDK_INT >= Build.VERSION_CODES.S)
                    "mayInstall" -> result.success(mayInstall())
                    "install" -> result.success(install(File(call.arguments as String)))
                    "volume" -> result.success(volume())
                    "setVolume" -> {
                        setVolume((call.arguments as Number).toDouble())
                        result.success(null)
                    }
                    "brightness" -> result.success(brightness())
                    "setBrightness" -> {
                        // Only this window; a negative value gives it back to the system.
                        window.attributes = window.attributes.apply {
                            screenBrightness = (call.arguments as Number).toFloat()
                        }
                        result.success(null)
                    }
                    else -> result.notImplemented()
                }
            }
        if (television()) {
            MethodChannel(flutterEngine.dartExecutor.binaryMessenger, VIDEO_CHANNEL).apply {
                val video = TvVideo(this@MainActivity, this)
                setMethodCallHandler(video::answer)
                tvVideo = video
            }
        }
        page = askedPage(intent)
        pages = MethodChannel(flutterEngine.dartExecutor.binaryMessenger, PAGE_CHANNEL).apply {
            setMethodCallHandler { call, result ->
                if (call.method == "asked") {
                    result.success(page)
                    page = ""
                } else {
                    result.notImplemented()
                }
            }
        }
        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, NETWORK_CHANNEL).apply {
            setMethodCallHandler { call, result ->
                if (call.method == "watch") {
                    result.success(watchNetwork(this))
                } else {
                    result.notImplemented()
                }
            }
        }
        pictureInPicture =
            MethodChannel(flutterEngine.dartExecutor.binaryMessenger, PIP_CHANNEL).apply {
                setMethodCallHandler { call, result ->
                    when (call.method) {
                        "enter" -> result.success(enterSmallWindow())
                        "update" -> {
                            playing = call.argument<Boolean>("playing") == true &&
                                call.argument<Boolean>("player") == true &&
                                call.argument<Boolean>("elsewhere") != true
                            // The phone must not go to sleep during a film.
                            window.decorView.keepScreenOn = playing
                            if (hasSmallWindow()) setPictureInPictureParams(smallWindow())
                            if (call.argument<Boolean>("player") == true) {
                                val playback = playback ?: Playback(applicationContext, ::command)
                                    .also { playback = it }
                                playback.update(watching(call))
                            } else {
                                playback?.close()
                                playback = null
                            }
                            result.success(null)
                        }
                        else -> result.notImplemented()
                    }
                }
            }
    }

    /** The page of the notification that was touched, once. */
    private fun askedPage(from: Intent?): String {
        val old = (from?.flags ?: 0) and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0
        val asked = from?.getStringExtra(Notices.PAGE) ?: ""
        from?.removeExtra(Notices.PAGE)
        return if (old) "" else asked
    }

    @Suppress("DEPRECATION")
    private fun shownOn() =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) display else windowManager.defaultDisplay

    private var usualMode = 0

    /**
     * A video of 25 pictures a second on a screen that shows 60 holds some of
     * them longer than others, and seems to stumble. At 50, each one stays as
     * long as the next. Only a whole number of times, twice at least: the
     * buttons drawn over the video follow the same rhythm. With [exact], once is
     * enough when the screen has nothing better: many only have 24 for a film.
     * 0 goes back.
     */
    private fun matchScreen(rate: Float, exact: Boolean) {
        val screen = shownOn() ?: return
        val now = screen.mode
        if (rate < 10f) {
            if (usualMode != 0) prefer(usualMode)
            usualMode = 0
            return
        }
        fun fits(shown: Float): Boolean {
            val times = Math.round(shown / rate)
            return shown >= 47f && times >= 1 && Math.abs(shown / times - rate) < rate * 0.002f
        }
        if (fits(now.refreshRate)) return
        val modes = screen.supportedModes
            .filter { it.physicalWidth == now.physicalWidth && it.physicalHeight == now.physicalHeight }
        val best = modes.filter { fits(it.refreshRate) }.minByOrNull { it.refreshRate }
            ?: modes.filter { exact && Math.abs(it.refreshRate - rate) < rate * 0.002f }
                .minByOrNull { Math.abs(it.refreshRate - rate) }
            ?: return
        if (best.modeId == now.modeId) return
        if (usualMode == 0) usualMode = now.modeId
        prefer(best.modeId)
    }

    private fun prefer(mode: Int) {
        window.attributes = window.attributes.apply { preferredDisplayModeId = mode }
    }

    /// Many phones keep an application at 60 pictures a second unless it asks.
    private fun askForTheSmoothestScreen() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return
        val screen = display ?: return
        val now = screen.mode
        val best = screen.supportedModes
            .filter { it.physicalWidth == now.physicalWidth && it.physicalHeight == now.physicalHeight }
            .maxByOrNull { it.refreshRate } ?: return
        if (best.refreshRate <= now.refreshRate) return
        window.attributes = window.attributes.apply { preferredDisplayModeId = best.modeId }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        val asked = askedPage(intent)
        if (asked.isNotEmpty()) pages?.invokeMethod("open", asked)
    }

    /** A text, or the video at [file]. */
    private fun share(call: MethodCall): Boolean {
        val file = call.argument<String>("file") ?: ""
        val intent = Intent(Intent.ACTION_SEND)
        try {
            if (file.isEmpty()) {
                intent.setType("text/plain").putExtra(Intent.EXTRA_TEXT, call.argument<String>("text"))
            } else {
                val address = FileProvider.getUriForFile(this, "$packageName.files", File(file))
                intent.setType("video/*")
                    .putExtra(Intent.EXTRA_STREAM, address)
                    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            startActivity(Intent.createChooser(intent, null))
            return true
        } catch (_: IllegalArgumentException) {
            // On a memory card, which this application may not give away.
            return false
        } catch (_: android.content.ActivityNotFoundException) {
            return false
        }
    }

    /** The files of the phone, at [folder] when it is in the main storage. */
    private fun openFolder(folder: String): Boolean {
        val root = Environment.getExternalStorageDirectory().path
        val inside = folder.removePrefix(root).trim('/')
        val address = android.provider.DocumentsContract.buildDocumentUri(
            "com.android.externalstorage.documents",
            "primary:$inside",
        )
        val asked = listOf(
            Intent(Intent.ACTION_VIEW)
                .setDataAndType(address, android.provider.DocumentsContract.Document.MIME_TYPE_DIR),
            Intent(android.app.DownloadManager.ACTION_VIEW_DOWNLOADS),
        )
        return asked.any { intent ->
            try {
                startActivity(intent)
                true
            } catch (_: android.content.ActivityNotFoundException) {
                false
            } catch (_: SecurityException) {
                false
            }
        }
    }

    /** Where videos may be kept: the phone, then its memory cards. */
    private fun storages(): List<String> {
        val main = Environment.getExternalStorageDirectory().path
        // The own folder of the application is the only one it may write to on
        // a card; it leaves with the application.
        val cards = getExternalFilesDirs(null)
            .filterNotNull()
            .map { it.path }
            .filterNot { it.startsWith(main) }
        return listOf(main) + cards
    }

    private fun watching(call: MethodCall) = Watching(
        playing = call.argument<Boolean>("playing") == true,
        title = call.argument<String>("title") ?: "",
        subtitle = call.argument<String>("subtitle") ?: "",
        position = call.argument<Number>("position")?.toLong() ?: 0,
        duration = call.argument<Number>("duration")?.toLong() ?: 0,
        next = call.argument<Boolean>("next") == true,
        previous = call.argument<Boolean>("previous") == true,
        elsewhere = call.argument<Boolean>("elsewhere") == true,
    )

    /** Something outside of the application drives the player. */
    private fun command(name: String, position: Long) = runOnUiThread {
        pictureInPicture?.invokeMethod("command", mapOf("name" to name, "position" to position))
    }

    /** Tell when the connection starts or stops being counted. */
    private fun watchNetwork(channel: MethodChannel): Boolean {
        val manager = getSystemService(CONNECTIVITY_SERVICE) as ConnectivityManager
        if (network != null) return manager.isActiveNetworkMetered
        var known = manager.isActiveNetworkMetered
        val callback = object : ConnectivityManager.NetworkCallback() {
            override fun onCapabilitiesChanged(on: Network, about: NetworkCapabilities) {
                val metered = !about.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED)
                runOnUiThread {
                    if (metered != known) {
                        known = metered
                        channel.invokeMethod("metered", metered)
                    }
                }
            }
        }
        try {
            manager.registerDefaultNetworkCallback(callback)
            network = callback
        } catch (_: RuntimeException) {
            // Too many already: the first answer has to do.
        }
        return known
    }

    private var multicast: WifiManager.MulticastLock? = null
    private var wifi: WifiManager.WifiLock? = null
    private var awake: PowerManager.WakeLock? = null

    /** While a television reads from this phone, neither may fall asleep. */
    private fun holdNetwork(hold: Boolean) {
        if (!hold) {
            multicast?.takeIf { it.isHeld }?.release()
            wifi?.takeIf { it.isHeld }?.release()
            awake?.takeIf { it.isHeld }?.release()
            multicast = null
            wifi = null
            awake = null
            return
        }
        if (multicast != null) return
        val network = applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager
        multicast = network.createMulticastLock("FreeFlix:cast").apply { acquire() }
        @Suppress("DEPRECATION")
        wifi = network.createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "FreeFlix:cast")
            .apply { acquire() }
        awake = (getSystemService(Context.POWER_SERVICE) as PowerManager)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "FreeFlix:cast")
            .apply { acquire(6 * 60 * 60 * 1000L) }
    }

    /** The page of the system that copies the whole screen to a television. */
    private fun openScreenSharing(): Boolean {
        val pages = listOf(
            Settings.ACTION_CAST_SETTINGS,
            "android.settings.WIFI_DISPLAY_SETTINGS",
            // Huawei and others keep theirs elsewhere.
            "com.huawei.android.airsharing.action.ACTION_DEVICE_SELECTOR",
            Settings.ACTION_WIRELESS_SETTINGS,
        )
        return pages.any { page ->
            try {
                startActivity(Intent(page))
                true
            } catch (_: android.content.ActivityNotFoundException) {
                false
            } catch (_: SecurityException) {
                false
            }
        }
    }

    private val audio get() = getSystemService(Context.AUDIO_SERVICE) as AudioManager

    /** Volume of the phone, from 0 to 1. */
    private fun volume(): Double {
        val max = audio.getStreamMaxVolume(AudioManager.STREAM_MUSIC).coerceAtLeast(1)
        return audio.getStreamVolume(AudioManager.STREAM_MUSIC).toDouble() / max
    }

    private fun setVolume(level: Double) {
        val max = audio.getStreamMaxVolume(AudioManager.STREAM_MUSIC)
        val step = Math.round(level.coerceIn(0.0, 1.0) * max).toInt()
        try {
            audio.setStreamVolume(AudioManager.STREAM_MUSIC, step, 0)
        } catch (_: SecurityException) {
            // "Do not disturb" can forbid it.
        }
    }

    /** Brightness of the screen, from 0 to 1. */
    private fun brightness(): Double {
        val own = window.attributes.screenBrightness
        if (own >= 0) return own.toDouble()
        val system = Settings.System.getInt(contentResolver, Settings.System.SCREEN_BRIGHTNESS, 128)
        return (system / 255.0).coerceIn(0.0, 1.0)
    }

    private fun hasSmallWindow() =
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.O &&
            packageManager.hasSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE)

    @RequiresApi(Build.VERSION_CODES.O)
    private fun smallWindow(): PictureInPictureParams {
        val toggle = PendingIntent.getBroadcast(
            this,
            0,
            Intent(TOGGLE).setPackage(packageName),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val icon = if (playing) {
            android.R.drawable.ic_media_pause
        } else {
            android.R.drawable.ic_media_play
        }
        val label = if (playing) "Pause" else "Play"
        val params = PictureInPictureParams.Builder()
            .setAspectRatio(Rational(16, 9))
            .setActions(
                listOf(RemoteAction(Icon.createWithResource(this, icon), label, label, toggle)),
            )
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) params.setAutoEnterEnabled(playing)
        return params.build()
    }

    /** False when the phone has none, or when the user turned it off. */
    private fun enterSmallWindow(): Boolean = try {
        hasSmallWindow() && enterPictureInPictureMode(smallWindow())
    } catch (_: IllegalStateException) {
        false
    }

    /** Before Android 12, the small window does not open by itself. */
    override fun onUserLeaveHint() {
        super.onUserLeaveHint()
        if (playing && Build.VERSION.SDK_INT < Build.VERSION_CODES.S) enterSmallWindow()
    }

    override fun onPictureInPictureModeChanged(active: Boolean, newConfig: Configuration) {
        super.onPictureInPictureModeChanged(active, newConfig)
        if (active && toggleReceiver == null) {
            toggleReceiver = object : BroadcastReceiver() {
                override fun onReceive(context: Context, intent: Intent) {
                    pictureInPicture?.invokeMethod("toggle", null)
                }
            }
            ContextCompat.registerReceiver(
                this,
                toggleReceiver,
                IntentFilter(TOGGLE),
                ContextCompat.RECEIVER_NOT_EXPORTED,
            )
        } else if (!active) {
            toggleReceiver?.let(::unregisterReceiver)
            toggleReceiver = null
        }
        pictureInPicture?.invokeMethod("changed", active)
    }

    override fun onDestroy() {
        toggleReceiver?.let(::unregisterReceiver)
        toggleReceiver = null
        playback?.close()
        playback = null
        tvVideo?.close()
        tvVideo = null
        holdNetwork(false)
        network?.let {
            (getSystemService(CONNECTIVITY_SERVICE) as ConnectivityManager)
                .unregisterNetworkCallback(it)
        }
        network = null
        super.onDestroy()
    }

    /** Private folder for the history, public Download folder for the videos. */
    private fun folders(): Map<String, String> {
        val downloads =
            Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS)
        return mapOf(
            "state" to File(filesDir, "AutoFlixCLI").path,
            "downloads" to File(downloads, "FreeFlix").path,
        )
    }

    /** False when the user must first allow it, in the page that opens. */
    private fun mayInstall() = Build.VERSION.SDK_INT < Build.VERSION_CODES.O ||
        packageManager.canRequestPackageInstalls()

    private fun install(update: File): Boolean {
        // Without any page to allow it, the installer of Android asks by itself.
        // Asked once: a second press goes on, whatever that page could do.
        if (!mayInstall() && !allowanceAsked && askToInstall()) {
            allowanceAsked = true
            return false
        }
        // Some televisions have no installer to open: the other way remains.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S || !openInstaller(update)) {
            Updates.install(applicationContext, update) { runOnUiThread { openInstaller(update) } }
        }
        return true
    }

    /**
     * The page where the viewer allows it. Many televisions do not have the one
     * of a single application, and some have none but their first page.
     */
    private fun askToInstall(): Boolean {
        val pages = mutableListOf(Intent(Settings.ACTION_SECURITY_SETTINGS), Intent(Settings.ACTION_SETTINGS))
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val sources = Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES
            pages.add(0, Intent(sources, Uri.parse("package:$packageName")))
            pages.add(1, Intent(sources))
        }
        return pages.any(::opens)
    }

    private fun opens(page: Intent): Boolean = try {
        startActivity(page)
        true
    } catch (error: RuntimeException) {
        // Not there, or kept for the system.
        Log.w("FreeFlix", "No page for " + page.action, error)
        false
    }

    /** The screens of Android, which end with a button that opens the new one. */
    private fun openInstaller(update: File): Boolean {
        val address = FileProvider.getUriForFile(this, "$packageName.files", update)
        @Suppress("DEPRECATION")
        return listOf(Intent.ACTION_VIEW, Intent.ACTION_INSTALL_PACKAGE).any { action ->
            opens(
                Intent(action)
                    .setDataAndType(address, "application/vnd.android.package-archive")
                    .addFlags(
                        // In a window of its own: Android closes this application to
                        // replace it, and would close the installer with it.
                        Intent.FLAG_GRANT_READ_URI_PERMISSION or
                            Intent.FLAG_ACTIVITY_NEW_TASK or
                            Intent.FLAG_ACTIVITY_CLEAR_TASK,
                    ),
            )
        }
    }

    /** Memory of the phone in bytes, halved when Android calls it short of it. */
    private fun memory(): Double {
        val manager = getSystemService(ACTIVITY_SERVICE) as android.app.ActivityManager
        val info = android.app.ActivityManager.MemoryInfo()
        manager.getMemoryInfo(info)
        return if (manager.isLowRamDevice) info.totalMem / 2.0 else info.totalMem.toDouble()
    }

    private fun openLink(address: String): Boolean = try {
        startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(address)))
        true
    } catch (_: android.content.ActivityNotFoundException) {
        false
    }

    /** Only for information: a refusal changes nothing else. */
    private fun allowNotifications() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) !=
            PackageManager.PERMISSION_GRANTED
        ) {
            requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 0)
        }
    }

    /** From Android 11 on, an app may write to Download without asking. */
    private fun requestStorage(result: MethodChannel.Result) {
        allowNotifications()
        val permission = Manifest.permission.WRITE_EXTERNAL_STORAGE
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R ||
            Build.VERSION.SDK_INT < Build.VERSION_CODES.M ||
            checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED
        ) {
            result.success(true)
            return
        }
        pendingPermission?.success(false)
        pendingPermission = result
        requestPermissions(arrayOf(permission), STORAGE_REQUEST)
    }

    override fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<out String>,
        grantResults: IntArray,
    ) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (requestCode != STORAGE_REQUEST) return
        pendingPermission?.success(
            grantResults.firstOrNull() == PackageManager.PERMISSION_GRANTED,
        )
        pendingPermission = null
    }

    private companion object {
        const val CHANNEL = "app.freeflix/platform"
        const val NETWORK_CHANNEL = "app.freeflix/network"
        const val PAGE_CHANNEL = "app.freeflix/pages"
        const val PIP_CHANNEL = "app.freeflix/picture_in_picture"
        const val VIDEO_CHANNEL = "app.freeflix/tv_video"
        const val TOGGLE = "app.freeflix.TOGGLE_PLAYBACK"
        const val STORAGE_REQUEST = 41
    }
}
