package app.freeflix.freeflix_app

import android.content.Context
import android.content.Intent
import android.media.MediaCodec
import android.media.MediaExtractor
import android.media.MediaFormat
import android.media.MediaMuxer
import android.util.Log
import androidx.annotation.Keep
import androidx.core.content.ContextCompat
import java.nio.ByteBuffer

/** Called by the Rust core, from its own threads. */
@Keep
object NativeBridge {
    private var app: Context? = null

    fun start(context: Context) {
        if (app != null) return
        try {
            System.loadLibrary("rust_lib_freeflix_app")
            attach()
            app = context.applicationContext
        } catch (error: UnsatisfiedLinkError) {
            Log.w("FreeFlix", "Downloads stay tied to the open app", error)
        }
    }

    @JvmStatic
    external fun attach()

    /** New releases of the followed series, whose list is in [state]. */
    @JvmStatic
    external fun releases(state: String): String

    /** A version not announced yet: title, tab, text; or nothing. */
    @JvmStatic
    external fun update(state: String): String

    /** A video is ready to be watched. */
    @Keep
    @JvmStatic
    fun finished(title: String, text: String) {
        app?.let { Notices.videoReady(it, title, text) }
    }

    /** One that needs somebody. */
    @Keep
    @JvmStatic
    fun failed(title: String, text: String) {
        app?.let { Notices.show(it, title, text, "/downloads") }
    }

    /** [waiting] counts the downloads left; zero lets the phone rest. */
    @Keep
    @JvmStatic
    fun downloads(waiting: Int, title: String, percent: Int) {
        val context = app ?: return
        val intent = Intent(context, DownloadService::class.java)
        try {
            if (waiting == 0) {
                context.stopService(intent)
                Notices.allReady(context)
            } else if (!DownloadService.show(waiting, title, percent)) {
                ContextCompat.startForegroundService(context, intent)
            }
        } catch (error: RuntimeException) {
            // Forbidden from the background: the download goes on without it.
            Log.w("FreeFlix", "Download service refused", error)
        }
    }

    private class Track(val source: MediaExtractor, val index: Int, val target: Int, val sound: Boolean) {
        var last = -1L
    }

    /**
     * Copies the picture of [video] and the sound of [audio] (or of [video]
     * when empty) into one MP4. Returns its duration in microseconds, or 0.
     */
    @Keep
    @JvmStatic
    fun join(video: String, audio: String, output: String): Long {
        val sources = mutableListOf<MediaExtractor>()
        var muxer: MediaMuxer? = null
        try {
            muxer = MediaMuxer(output, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)
            var size = 4 shl 20
            val tracks = mutableListOf<Track>()
            fun add(path: String, kind: String) {
                val source = MediaExtractor().also { sources += it }
                source.setDataSource(path)
                val index = (0 until source.trackCount).firstOrNull {
                    source.getTrackFormat(it).getString(MediaFormat.KEY_MIME)
                        ?.startsWith(kind) == true
                } ?: throw IllegalStateException("no $kind in $path")
                val format = source.getTrackFormat(index)
                if (format.containsKey(MediaFormat.KEY_MAX_INPUT_SIZE)) {
                    size = maxOf(size, format.getInteger(MediaFormat.KEY_MAX_INPUT_SIZE))
                }
                source.selectTrack(index)
                tracks += Track(source, index, muxer.addTrack(format), kind == "audio/")
            }
            add(video, "video/")
            add(audio.ifEmpty { video }, "audio/")
            val origin = tracks.minOf { it.source.sampleTime }.coerceAtLeast(0)
            muxer.start()
            val buffer = ByteBuffer.allocateDirect(size)
            val info = MediaCodec.BufferInfo()
            var end = 0L
            while (true) {
                // Picture and sound stay side by side in the file.
                val track = tracks.filter { it.source.sampleTime >= 0 }
                    .minByOrNull { it.source.sampleTime } ?: break
                val length = track.source.readSampleData(buffer, 0)
                val time = track.source.sampleTime - origin
                // The sound may only go forward.
                if (length > 0 && time >= 0 && (!track.sound || time > track.last)) {
                    val key = track.source.sampleFlags and MediaExtractor.SAMPLE_FLAG_SYNC != 0
                    info.set(0, length, time, if (key) MediaCodec.BUFFER_FLAG_KEY_FRAME else 0)
                    muxer.writeSampleData(track.target, buffer, info)
                    track.last = time
                    if (!track.sound) end = maxOf(end, time)
                }
                track.source.advance()
            }
            muxer.stop()
            return end
        } catch (error: Exception) {
            Log.w("FreeFlix", "MP4 not possible", error)
            return 0
        } finally {
            sources.forEach { it.release() }
            try {
                muxer?.release()
            } catch (_: IllegalStateException) {
                // Nothing was written.
            }
        }
    }
}
