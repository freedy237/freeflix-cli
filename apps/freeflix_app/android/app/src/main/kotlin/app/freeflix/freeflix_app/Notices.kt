package app.freeflix.freeflix_app

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.media.AudioAttributes
import android.net.Uri
import android.os.Build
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
    private const val NEWS = "news_2"
    private const val CALLS = "calls_1"
    private val OLD = listOf("releases")

    /** Two calls that answer each other, like the sound. */
    private val RING = longArrayOf(
        0, 180, 90, 180, 90, 500, 700, 180, 90, 180, 90, 180, 90, 900,
    )
    private val SHORT = longArrayOf(0, 180, 90, 350)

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
    ) {
        val manager = context.getSystemService(NotificationManager::class.java)
        channels(context, manager)
        val number = title.hashCode()
        val open = PendingIntent.getActivity(
            context,
            // One each: with the same number, they would all open the last page.
            number,
            Intent(context, MainActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
                .putExtra(PAGE, page),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val notice = NotificationCompat.Builder(context, if (call == null) NEWS else CALLS)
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

    fun close(context: Context, number: Int) =
        context.getSystemService(NotificationManager::class.java).cancel(number)

    private const val COLOR = 0xFFE8B45A.toInt()
}
