package app.freeflix.freeflix_app

import android.net.Uri
import android.Manifest
import android.app.PendingIntent
import android.app.PictureInPictureParams
import android.app.RemoteAction
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.graphics.drawable.Icon
import android.media.AudioManager
import android.os.Build
import android.os.Environment
import android.provider.Settings
import android.util.Rational
import androidx.annotation.RequiresApi
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel
import java.io.File

class MainActivity : FlutterActivity() {
    private var pendingPermission: MethodChannel.Result? = null
    private var pictureInPicture: MethodChannel? = null
    private var playing = false
    private var toggleReceiver: BroadcastReceiver? = null

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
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
                        Notices.show(this, call.argument("title") ?: "", call.argument("text") ?: "")
                        result.success(null)
                    }
                    "freeSpace" -> result.success(cacheDir.usableSpace.toDouble())
                    "openLink" -> result.success(openLink(call.arguments as String))
                    "memory" -> result.success(memory())
                    "reminders" -> {
                        Reminders.plan(this, call.arguments as String)
                        result.success(null)
                    }
                    "tv" -> result.success(
                        packageManager.hasSystemFeature(PackageManager.FEATURE_LEANBACK),
                    )
                    "updateFolder" -> result.success(File(cacheDir, "updates").path)
                    "install" -> result.success(install(File(call.arguments as String)))
                    "metered" -> result.success(metered())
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
        pictureInPicture =
            MethodChannel(flutterEngine.dartExecutor.binaryMessenger, PIP_CHANNEL).apply {
                setMethodCallHandler { call, result ->
                    when (call.method) {
                        "enter" -> result.success(enterSmallWindow())
                        "update" -> {
                            playing = call.argument<Boolean>("playing") == true &&
                                call.argument<Boolean>("player") == true
                            // The phone must not go to sleep during a film.
                            window.decorView.keepScreenOn = playing
                            if (hasSmallWindow()) setPictureInPictureParams(smallWindow())
                            result.success(null)
                        }
                        else -> result.notImplemented()
                    }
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
    private fun install(update: File): Boolean {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O &&
            !packageManager.canRequestPackageInstalls()
        ) {
            startActivity(
                Intent(
                    Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                    Uri.parse("package:$packageName"),
                ),
            )
            return false
        }
        val address = FileProvider.getUriForFile(this, "$packageName.files", update)
        startActivity(
            Intent(Intent.ACTION_VIEW)
                .setDataAndType(address, "application/vnd.android.package-archive")
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION),
        )
        return true
    }

    /** Memory of the phone in bytes, halved when Android calls it short of it. */
    private fun memory(): Double {
        val manager = getSystemService(ACTIVITY_SERVICE) as android.app.ActivityManager
        val info = android.app.ActivityManager.MemoryInfo()
        manager.getMemoryInfo(info)
        return if (manager.isLowRamDevice) info.totalMem / 2.0 else info.totalMem.toDouble()
    }

    /** Mobile data, or a Wi-Fi shared by another phone. */
    private fun metered(): Boolean =
        (getSystemService(CONNECTIVITY_SERVICE) as android.net.ConnectivityManager)
            .isActiveNetworkMetered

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
        const val PIP_CHANNEL = "app.freeflix/picture_in_picture"
        const val TOGGLE = "app.freeflix.TOGGLE_PLAYBACK"
        const val STORAGE_REQUEST = 41
    }
}
