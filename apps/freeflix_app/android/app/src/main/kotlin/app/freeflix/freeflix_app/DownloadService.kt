package app.freeflix.freeflix_app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.wifi.WifiManager
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import java.util.Locale

/**
 * Does nothing itself: as long as it runs, the system keeps the app and its
 * connection awake, screen off or in another application.
 */
class DownloadService : Service() {
    private var awake: PowerManager.WakeLock? = null
    private var wifi: WifiManager.WifiLock? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            getSystemService(NotificationManager::class.java).createNotificationChannel(
                NotificationChannel(CHANNEL, "FreeFlix CLI App", NotificationManager.IMPORTANCE_LOW),
            )
        }
        ServiceCompat.startForeground(
            this,
            ID,
            notification(),
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC
            } else {
                0
            },
        )
        if (awake == null) {
            val power = getSystemService(Context.POWER_SERVICE) as PowerManager
            awake = power.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "FreeFlix:downloads")
                .apply { acquire(LONGEST) }
            val network = applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager
            @Suppress("DEPRECATION")
            wifi = network.createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "FreeFlix:downloads")
                .apply { acquire() }
        }
        running = this
        return START_NOT_STICKY
    }

    /** Android 15 limits this kind of work to six hours a day. */
    override fun onTimeout(startId: Int, fgsType: Int) {
        val french = Locale.getDefault().language == "fr"
        Notices.show(
            this,
            if (french) "Téléchargements arrêtés par Android" else "Downloads stopped by Android",
            if (french) {
                "Android les limite à 6 h par jour en arrière-plan. Ouvre FreeFlix CLI App pour continuer."
            } else {
                "Android limits them to 6 hours a day in the background. Open FreeFlix CLI App to go on."
            },
        )
        stopSelf()
    }

    override fun onDestroy() {
        running = null
        awake?.takeIf { it.isHeld }?.release()
        wifi?.takeIf { it.isHeld }?.release()
        super.onDestroy()
    }

    private fun notification(): Notification {
        val open = PendingIntent.getActivity(
            this,
            1,
            Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        return NotificationCompat.Builder(this, CHANNEL)
            .setSmallIcon(android.R.drawable.stat_sys_download)
            .setContentTitle(title.ifEmpty { "FreeFlix CLI App" })
            .setContentText(if (waiting > 1) "$percent %  ·  +${waiting - 1}" else "$percent %")
            .setProgress(100, percent, percent == 0)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setContentIntent(open)
            .build()
    }

    companion object {
        private const val CHANNEL = "downloads"
        private const val ID = 7
        private const val LONGEST = 6 * 60 * 60 * 1000L

        @Volatile
        private var running: DownloadService? = null

        @Volatile
        private var waiting = 0

        @Volatile
        private var title = ""

        @Volatile
        private var percent = 0

        /** False when the service still has to be started. */
        fun show(waiting: Int, title: String, percent: Int): Boolean {
            this.waiting = waiting
            this.title = title
            this.percent = percent
            val service = running ?: return false
            service.getSystemService(NotificationManager::class.java)
                .notify(ID, service.notification())
            return true
        }
    }
}
