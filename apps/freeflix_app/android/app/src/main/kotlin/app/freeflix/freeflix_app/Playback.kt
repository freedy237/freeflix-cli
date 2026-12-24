package app.freeflix.freeflix_app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.graphics.drawable.Icon
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.media.MediaMetadata
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.os.Build
import android.os.IBinder
import android.util.Log
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat

/** What is being watched, as the player says it. */
data class Watching(
    val playing: Boolean,
    val title: String,
    val subtitle: String,
    val position: Long,
    /** Zero for a live stream. */
    val duration: Long,
    val next: Boolean,
    val previous: Boolean,
    /** On a television: the sounds of this telephone do not matter. */
    val elsewhere: Boolean,
)

/**
 * The place of the video among the sounds of the phone: it stops for a call,
 * for other music and when the headset is unplugged, and the buttons of the
 * headset or of the lock screen drive it.
 */
class Playback(
    private val context: Context,
    private val command: (name: String, position: Long) -> Unit,
) {
    private val audio = context.getSystemService(Context.AUDIO_SERVICE) as AudioManager
    private var session: MediaSession? = null
    private var focused = false

    /** Stopped by the phone, which will say when to go on. */
    private var resumeLater = false
    private var unplugged: BroadcastReceiver? = null

    private val focusListener = AudioManager.OnAudioFocusChangeListener { change ->
        when (change) {
            AudioManager.AUDIOFOCUS_LOSS -> {
                focused = false
                resumeLater = false
                if (now?.elsewhere != true) command("pause", 0)
            }
            AudioManager.AUDIOFOCUS_LOSS_TRANSIENT -> if (now?.playing == true && now?.elsewhere != true) {
                resumeLater = true
                command("pause", 0)
            }
            AudioManager.AUDIOFOCUS_GAIN -> if (resumeLater) {
                resumeLater = false
                command("play", 0)
            }
        }
    }

    private val focusRequest by lazy {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) {
            null
        } else {
            AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
                .setAudioAttributes(
                    AudioAttributes.Builder()
                        .setUsage(AudioAttributes.USAGE_MEDIA)
                        .setContentType(AudioAttributes.CONTENT_TYPE_MOVIE)
                        .build(),
                )
                .setOnAudioFocusChangeListener(focusListener)
                .build()
        }
    }

    fun update(watching: Watching) {
        now = watching
        val session = session ?: open()
        session.setMetadata(
            MediaMetadata.Builder()
                .putString(MediaMetadata.METADATA_KEY_TITLE, watching.title)
                .putString(MediaMetadata.METADATA_KEY_ARTIST, watching.subtitle)
                .putLong(
                    MediaMetadata.METADATA_KEY_DURATION,
                    if (watching.duration > 0) watching.duration else -1,
                )
                .build(),
        )
        var actions = PlaybackState.ACTION_PLAY or PlaybackState.ACTION_PAUSE or
            PlaybackState.ACTION_PLAY_PAUSE
        if (watching.next) actions = actions or PlaybackState.ACTION_SKIP_TO_NEXT
        if (watching.previous) actions = actions or PlaybackState.ACTION_SKIP_TO_PREVIOUS
        if (watching.duration > 0) actions = actions or PlaybackState.ACTION_SEEK_TO
        session.setPlaybackState(
            PlaybackState.Builder()
                .setActions(actions)
                .setState(
                    if (watching.playing) PlaybackState.STATE_PLAYING else PlaybackState.STATE_PAUSED,
                    watching.position,
                    if (watching.playing) 1f else 0f,
                )
                .build(),
        )
        if (watching.playing && !watching.elsewhere) {
            resumeLater = false
            takeFocus()
            watchHeadset()
        }
        PlaybackService.show(context, watching.playing)
    }

    fun close() {
        now = null
        resumeLater = false
        unplugged?.let(context::unregisterReceiver)
        unplugged = null
        if (focused) {
            focused = false
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                focusRequest?.let(audio::abandonAudioFocusRequest)
            } else {
                @Suppress("DEPRECATION")
                audio.abandonAudioFocus(focusListener)
            }
        }
        session?.release()
        session = null
        token = null
        obey = null
        PlaybackService.stop()
    }

    private fun open() = MediaSession(context, "FreeFlix").also {
        it.setCallback(
            object : MediaSession.Callback() {
                override fun onPlay() = command("play", 0)
                override fun onPause() = command("pause", 0)
                override fun onStop() = command("pause", 0)
                override fun onSkipToNext() = command("next", 0)
                override fun onSkipToPrevious() = command("previous", 0)
                override fun onSeekTo(position: Long) = command("seek", position)
            },
        )
        it.isActive = true
        session = it
        token = it.sessionToken
        obey = command
    }

    private fun takeFocus() {
        if (focused) return
        val answer = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            focusRequest?.let(audio::requestAudioFocus)
        } else {
            @Suppress("DEPRECATION")
            audio.requestAudioFocus(
                focusListener,
                AudioManager.STREAM_MUSIC,
                AudioManager.AUDIOFOCUS_GAIN,
            )
        }
        focused = answer == AudioManager.AUDIOFOCUS_REQUEST_GRANTED
    }

    /** The sound must not suddenly come out of the phone. */
    private fun watchHeadset() {
        if (unplugged != null) return
        unplugged = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) {
                if (now?.playing == true && now?.elsewhere != true) command("pause", 0)
            }
        }
        ContextCompat.registerReceiver(
            context,
            unplugged,
            IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY),
            ContextCompat.RECEIVER_NOT_EXPORTED,
        )
    }

    companion object {
        @Volatile
        internal var now: Watching? = null
            private set

        @Volatile
        internal var token: MediaSession.Token? = null
            private set

        /** Where the buttons of the notification go. */
        @Volatile
        internal var obey: ((String, Long) -> Unit)? = null
            private set
    }
}

/** Shows the buttons outside of the application while a video is open. */
class PlaybackService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val shown = notification()
        // Always answered first: Android closes an application that forgets.
        ServiceCompat.startForeground(
            this,
            ID,
            shown,
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK
            } else {
                0
            },
        )
        running = this
        val name = intent?.action
        when {
            Playback.now == null -> stopSelf()
            name != null -> Playback.obey?.invoke(name, 0)
        }
        return START_NOT_STICKY
    }

    /** Swiped away from the recent applications. */
    override fun onTaskRemoved(rootIntent: Intent?) = stopSelf()

    override fun onDestroy() {
        running = null
        super.onDestroy()
    }

    private fun notification(): Notification {
        val manager = getSystemService(NotificationManager::class.java)
        val builder = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            manager.createNotificationChannel(
                NotificationChannel(CHANNEL, "FreeFlix CLI App", NotificationManager.IMPORTANCE_LOW),
            )
            Notification.Builder(this, CHANNEL)
        } else {
            @Suppress("DEPRECATION")
            Notification.Builder(this)
        }
        val now = Playback.now
        val buttons = buildList {
            if (now?.previous == true) {
                add(button("previous", android.R.drawable.ic_media_previous))
            }
            add(
                if (now?.playing == true) {
                    button("pause", android.R.drawable.ic_media_pause)
                } else {
                    button("play", android.R.drawable.ic_media_play)
                },
            )
            if (now?.next == true) add(button("next", android.R.drawable.ic_media_next))
        }
        buttons.forEach(builder::addAction)
        val style = Notification.MediaStyle()
            .setShowActionsInCompactView(*buttons.indices.toList().toIntArray())
        Playback.token?.let(style::setMediaSession)
        return builder
            .setSmallIcon(android.R.drawable.ic_media_play)
            .setContentTitle(now?.title?.ifEmpty { "FreeFlix CLI App" } ?: "FreeFlix CLI App")
            .setContentText(now?.subtitle ?: "")
            .setStyle(style)
            .setVisibility(Notification.VISIBILITY_PUBLIC)
            .setOngoing(now?.playing == true)
            .setContentIntent(
                PendingIntent.getActivity(
                    this,
                    3,
                    Intent(this, MainActivity::class.java)
                        .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
                    PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
                ),
            )
            .build()
    }

    private fun button(name: String, icon: Int): Notification.Action = Notification.Action.Builder(
        Icon.createWithResource(this, icon),
        name,
        PendingIntent.getService(
            this,
            0,
            Intent(this, PlaybackService::class.java).setAction(name),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        ),
    ).build()

    companion object {
        private const val CHANNEL = "playback"
        private const val ID = 8

        @Volatile
        private var running: PlaybackService? = null

        /** One still starting stops by itself: Android wants it shown first. */
        fun stop() {
            running?.stopSelf()
        }

        fun show(context: Context, playing: Boolean) {
            val service = running
            if (service != null) {
                service.getSystemService(NotificationManager::class.java)
                    .notify(ID, service.notification())
            } else if (playing) {
                try {
                    ContextCompat.startForegroundService(
                        context,
                        Intent(context, PlaybackService::class.java),
                    )
                } catch (error: RuntimeException) {
                    // Forbidden from the background: the video plays without it.
                    Log.w("FreeFlix", "Playback service refused", error)
                }
            }
        }
    }
}
