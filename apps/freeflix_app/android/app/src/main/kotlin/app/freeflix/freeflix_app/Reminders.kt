package app.freeflix.freeflix_app

import android.app.AlarmManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Build
import org.json.JSONArray
import org.json.JSONException

/** Tells about a match or an episode, the application closed. */
class Reminders : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        // A restart of the phone forgets every alarm.
        if (intent.action == LATER) {
            Notices.close(context, intent.getIntExtra("number", 0))
            set(
                context.getSystemService(AlarmManager::class.java),
                System.currentTimeMillis() + 5 * 60_000,
                PendingIntent.getBroadcast(
                    context,
                    intent.getIntExtra("number", 0),
                    // Not one of the plan, which would forget it.
                    Intent(intent).setAction(AGAIN),
                    PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
                ),
            )
            return
        }
        if (intent.action != TELL && intent.action != AGAIN) {
            if (intent.action == Intent.ACTION_BOOT_COMPLETED ||
                intent.action == Intent.ACTION_MY_PACKAGE_REPLACED
            ) {
                schedule(context)
            }
            return
        }
        Notices.show(
            context,
            intent.getStringExtra("title") ?: return,
            intent.getStringExtra("text") ?: "",
            intent.getStringExtra("page") ?: "",
            Call(
                intent.getLongExtra("start", 0),
                intent.getStringExtra("watch") ?: "",
                intent.getStringExtra("later") ?: "",
            ),
        )
    }

    companion object {
        private const val TELL = "app.freeflix.REMIND"
        private const val LATER = "app.freeflix.LATER"
        private const val AGAIN = "app.freeflix.AGAIN"
        private const val STORE = "reminders"
        private const val LIST = "list"
        private const val COUNT = "count"

        /** [list]: every reminder to come, in JSON. */
        fun plan(context: Context, list: String) {
            val store = context.getSharedPreferences(STORE, Context.MODE_PRIVATE)
            if (store.getString(LIST, "[]") != list) {
                store.edit().putString(LIST, list).apply()
            }
            schedule(context, list)
        }

        /** The button that calls again in five minutes. */
        fun later(
            context: Context,
            number: Int,
            title: String,
            text: String,
            page: String,
            call: Call,
        ): PendingIntent = PendingIntent.getBroadcast(
            context,
            number,
            Intent(context, Reminders::class.java)
                .setAction(LATER)
                .putExtra("number", number)
                .putExtra("title", title)
                .putExtra("text", text)
                .putExtra("page", page)
                .putExtra("start", call.start)
                .putExtra("watch", call.watch)
                .putExtra("later", call.later),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )

        /** On time when the phone allows it, otherwise within ten minutes. */
        private fun set(alarms: AlarmManager, at: Long, alarm: PendingIntent) {
            val exact = Build.VERSION.SDK_INT < Build.VERSION_CODES.S ||
                alarms.canScheduleExactAlarms()
            if (exact) {
                alarms.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at, alarm)
            } else {
                alarms.setWindow(AlarmManager.RTC_WAKEUP, at, 600_000, alarm)
            }
        }

        private fun schedule(context: Context, given: String? = null) {
            val store = context.getSharedPreferences(STORE, Context.MODE_PRIVATE)
            val alarms = context.getSystemService(AlarmManager::class.java)
            val all = try {
                JSONArray(given ?: store.getString(LIST, "[]"))
            } catch (_: JSONException) {
                JSONArray()
            }
            for (place in 0 until maxOf(all.length(), store.getInt(COUNT, 0))) {
                val one = all.optJSONObject(place)
                val at = (one?.optLong("at") ?: 0) * 1000
                val intent = Intent(context, Reminders::class.java)
                    .setAction(TELL)
                    .putExtra("title", one?.optString("title"))
                    .putExtra("text", one?.optString("text"))
                    .putExtra("page", one?.optString("page"))
                    .putExtra("start", (one?.optLong("start") ?: 0) * 1000)
                    .putExtra("watch", one?.optString("watch"))
                    .putExtra("later", one?.optString("later"))
                val alarm = PendingIntent.getBroadcast(
                    context,
                    place,
                    intent,
                    PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
                )
                alarms.cancel(alarm)
                if (at > System.currentTimeMillis()) {
                    set(alarms, at, alarm)
                }
            }
            store.edit().putInt(COUNT, all.length()).apply()
        }
    }
}
