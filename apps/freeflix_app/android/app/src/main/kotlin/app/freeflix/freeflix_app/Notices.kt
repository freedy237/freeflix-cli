package app.freeflix.freeflix_app

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.media.AudioAttributes
import android.net.Uri
import android.os.Build
import android.os.SystemClock
import androidx.core.app.NotificationCompat
import java.util.Locale

/** What a reminder has more than a piece of news. */
class Call(
    /** When it begins, in milliseconds; 0 for now. */
    val start: Long,
    /** Names of its two buttons. */
    val watch: String,
    val later: String,
)

/** Notifications that stay until they are read. */
object Notices {
    // Android never changes the sound of a channel that exists: a new sound
    // needs a new name. "releases" was the silent one.
    private const val NEWS = "news_3"
    private const val CALLS = "calls_2"
    private const val DOWNLOADS = "finished_1"
    private val OLD = listOf("releases", "news_2", "calls_1")

    /** Follows the sound: three short, one long. */
    private val RING = longArrayOf(0, 180, 90, 180, 90, 180, 90, 900)
    private val SHORT = longArrayOf(0, 180, 90, 350)

    /** Several at once make one sound. */
    private const val TOGETHER = 60_000L
    private var newsAt = 0L
    private var callsAt = 0L

    /** Videos told in the notification of the downloads that is still there. */
    private val ready = ArrayDeque<Pair<String, String>>()
    private var toTell = false

    /** Page of the application that a notification opens. */
    const val PAGE = "page"

    /** By its name: its number changes with each version of the application. */
    private fun sound(context: Context): Uri = Uri.parse(
        "android.resource://${context.packageName}/raw/" +
            context.resources.getResourceEntryName(R.raw.rappel),
    )

    private fun channels(context: Context, manager: NotificationManager) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        OLD.forEach(manager::deleteNotificationChannel)
        val french = Locale.getDefault().language == "fr"
        val heard = AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_NOTIFICATION_EVENT)
            .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
            .build()
        for ((id, name, pattern) in listOf(
            Triple(CALLS, if (french) "Rappels de directs et de sorties" else "Reminders", RING),
            Triple(NEWS, if (french) "Nouveaux épisodes" else "New episodes", SHORT),
            Triple(DOWNLOADS, if (french) "Téléchargements terminés" else "Finished downloads", SHORT),
        )) {
            manager.createNotificationChannel(
                NotificationChannel(id, name, NotificationManager.IMPORTANCE_HIGH).apply {
                    setSound(sound(context), heard)
                    enableVibration(true)
                    vibrationPattern = pattern
                    enableLights(true)
                    lightColor = COLOR
                    lockscreenVisibility = NotificationCompat.VISIBILITY_PUBLIC
                },
            )
        }
    }

    /** One per [title]: the last replaces the others. */
    fun show(
        context: Context,
        title: String,
        text: String,
        page: String = "",
        call: Call? = null,
        /** One of [ready]: heard only when it is the [last]. */
        download: Boolean = false,
        last: Boolean = true,
        lines: List<String> = emptyList(),
    ) {
        val manager = context.getSystemService(NotificationManager::class.java)
        channels(context, manager)
        // The downloads share one, which is replaced.
        val number = if (download) DOWNLOADS.hashCode() else title.hashCode()
        val open = PendingIntent.getActivity(
            context,
            // One each: with the same number, they would all open the last page.
            number,
            Intent(context, MainActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
                .putExtra(PAGE, page),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val notice = NotificationCompat.Builder(
            context,
            if (call != null) CALLS else if (download) DOWNLOADS else NEWS,
        )
            .setSmallIcon(android.R.drawable.ic_media_play)
            .setColor(COLOR)
            .setContentTitle(title)
            .setContentText(text)
            .setStyle(NotificationCompat.BigTextStyle().bigText(text))
            .setAutoCancel(true)
            .setContentIntent(open)
            // Before Android 8, there are no channels to say it.
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .setSound(sound(context))
            .setVibrate(if (call == null) SHORT else RING)
        if (lines.size > 1) {
            val list = NotificationCompat.InboxStyle()
            lines.take(6).forEach(list::addLine)
            notice.setStyle(list)
        }
        if (if (download) !last else heard(call != null)) notice.setSilent(true)
        if (call != null) {
            notice.setCategory(NotificationCompat.CATEGORY_REMINDER)
                .setVisibility(NotificationCompat.VISIBILITY_PUBLIC)
            if (page.isNotEmpty() && call.watch.isNotEmpty()) {
                notice.addAction(android.R.drawable.ic_media_play, call.watch, open)
            }
            if (call.later.isNotEmpty()) {
                notice.addAction(
                    android.R.drawable.ic_popup_reminder,
                    call.later,
                    Reminders.later(context, number, title, text, page, call),
                )
            }
            // The time left, second by second.
            if (call.start > System.currentTimeMillis()) {
                notice.setWhen(call.start).setShowWhen(true).setUsesChronometer(true)
                    .setChronometerCountDown(true)
            }
        }
        manager.notify(number, notice.build())
    }

    /** Whether one of the same kind was heard a moment ago. */
    @Synchronized
    private fun heard(call: Boolean): Boolean {
        val now = SystemClock.elapsedRealtime()
        val last = if (call) callsAt else newsAt
        if (last != 0L && now - last < TOGETHER) return true
        if (call) callsAt = now else newsAt = now
        return false
    }

    /** A video is ready. Nothing is heard before the last one, see [allReady]. */
    @Synchronized
    fun videoReady(context: Context, title: String, text: String) {
        val manager = context.getSystemService(NotificationManager::class.java)
        if (!toTell && (Build.VERSION.SDK_INT < Build.VERSION_CODES.M ||
                manager.activeNotifications.none { it.id == DOWNLOADS.hashCode() })
        ) {
            ready.clear()
        }
        val video = title to text
        ready.remove(video)
        ready.addFirst(video)
        toTell = true
        tellReady(context, last = false)
    }

    /** No download is left: said aloud, once for all of them. */
    @Synchronized
    fun allReady(context: Context) {
        if (!toTell) return
        toTell = false
        tellReady(context, last = true)
    }

    private fun tellReady(context: Context, last: Boolean) {
        val (title, text) = ready.first()
        val french = Locale.getDefault().language == "fr"
        val several = ready.size > 1
        show(
            context,
            when {
                !several -> title
                french -> "${ready.size} téléchargements terminés"
                else -> "${ready.size} downloads finished"
            },
            if (several) "$title · $text" else text,
            "/downloads",
            download = true,
            last = last,
            lines = ready.map { (title, text) -> "$title · $text" },
        )
    }

    fun close(context: Context, number: Int) =
        context.getSystemService(NotificationManager::class.java).cancel(number)

    private const val COLOR = 0xFFE8B45A.toInt()
}
