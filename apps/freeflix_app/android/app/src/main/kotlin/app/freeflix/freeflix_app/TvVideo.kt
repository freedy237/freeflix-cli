package app.freeflix.freeflix_app

import android.app.Activity
import android.graphics.Color
import android.os.Handler
import android.os.Looper
import android.view.Choreographer
import android.view.Gravity
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel

/**
 * The picture of a television, on a surface of its own under the buttons.
 *
 * Drawn with the buttons, every picture went through the small graphics chip
 * twice, and some of them came too late. Here the video chip gives them to the
 * screen by itself, like in the applications made for televisions.
 */
class TvVideo(private val activity: Activity, private val channel: MethodChannel) :
    SurfaceHolder.Callback, View.OnLayoutChangeListener {
    private val main = Handler(Looper.getMainLooper())
    private var frame: FrameLayout? = null
    private var surface: SurfaceView? = null
    private var held = 0L

    /** Size of the video as it must be seen, and whether mpv draws it itself. */
    private var width = 0
    private var height = 0
    private var drawn = false

    fun answer(call: MethodCall, result: MethodChannel.Result) {
        when (call.method) {
            "open" -> {
                open()
                result.success(null)
            }
            "size" -> {
                measure(call)
                fit()
                result.success(null)
            }
            "renew" -> {
                measure(call)
                renew()
                result.success(null)
            }
            "close" -> {
                close()
                result.success(null)
            }
            else -> result.notImplemented()
        }
    }

    private fun open() {
        close()
        val root = activity.findViewById<ViewGroup>(android.R.id.content) ?: return
        val around = FrameLayout(activity).apply {
            setBackgroundColor(Color.BLACK)
            isFocusable = false
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
            addOnLayoutChangeListener(this@TvVideo)
        }
        frame = around
        renew()
        root.addView(around, 0, ViewGroup.LayoutParams(MATCH, MATCH))
    }

    private fun measure(call: MethodCall) {
        width = call.argument<Int>("width") ?: 0
        height = call.argument<Int>("height") ?: 0
        drawn = call.argument<Boolean>("drawn") == true
    }

    /**
     * Another surface in the place of the first: one that the video chip has
     * used is refused to mpv, and the other way round.
     */
    private fun renew() {
        val around = frame ?: return
        surface?.holder?.removeCallback(this)
        around.removeAllViews()
        letGo()
        val view = SurfaceView(activity)
        view.isFocusable = false
        view.holder.addCallback(this)
        surface = view
        around.addView(view, FrameLayout.LayoutParams(MATCH, MATCH, Gravity.CENTER))
        fit()
    }

    fun close() {
        val around = frame ?: return
        surface?.holder?.removeCallback(this)
        around.removeOnLayoutChangeListener(this)
        (around.parent as? ViewGroup)?.removeView(around)
        letGo()
        frame = null
        surface = null
        width = 0
        height = 0
        drawn = false
    }

    /** The whole video in the middle of the screen, black around it. */
    private fun fit() {
        val view = surface ?: return
        val around = frame ?: return
        if (width <= 0 || height <= 0 || around.width <= 0 || around.height <= 0) return
        val scale = minOf(
            around.width.toDouble() / width,
            around.height.toDouble() / height,
        )
        // A line of difference is only a rounding: fill the screen.
        fun near(value: Double, whole: Int) =
            Math.round(value).toInt().let { if (whole - it <= 2) whole else it }
        val wide = near(width * scale, around.width)
        val high = near(height * scale, around.height)
        val now = view.layoutParams
        if (now.width != wide || now.height != high) {
            view.layoutParams = FrameLayout.LayoutParams(wide, high, Gravity.CENTER)
        }
        // Drawn by mpv, a small video stays small until the screen enlarges it.
        if (drawn && width < wide) {
            view.holder.setFixedSize(width, height)
        } else {
            view.holder.setSizeFromLayout()
        }
    }

    private fun size(): Map<String, Int> {
        val shown = surface?.holder?.surfaceFrame
        return mapOf("width" to (shown?.width() ?: 0), "height" to (shown?.height() ?: 0))
    }

    override fun onLayoutChange(
        view: View, left: Int, top: Int, right: Int, bottom: Int,
        oldLeft: Int, oldTop: Int, oldRight: Int, oldBottom: Int,
    ) {
        if (right - left != oldRight - oldLeft || bottom - top != oldBottom - oldTop) {
            main.post { fit() }
        }
    }

    override fun surfaceCreated(holder: SurfaceHolder) {
        letGo()
        val fresh = hold(holder.surface)
        held = fresh
        // Not before the screen has it as well. The chip waits for the screen,
        // which waits for this thread; and this thread would wait for mpv,
        // which waits for the chip: everything would stand still.
        afterFrames(2) {
            if (held == fresh) channel.invokeMethod("surface", size() + ("wid" to fresh))
        }
    }

    private fun afterFrames(count: Int, then: () -> Unit) {
        Choreographer.getInstance().postFrameCallback {
            if (count > 1) afterFrames(count - 1, then) else main.post(then)
        }
    }

    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
        channel.invokeMethod("resized", mapOf("width" to width, "height" to height))
    }

    override fun surfaceDestroyed(holder: SurfaceHolder) {
        channel.invokeMethod("surface", mapOf("wid" to 0L, "width" to 0, "height" to 0))
        letGo()
    }

    /** mpv may still be using it: it lets go of it a moment later. */
    private fun letGo() {
        val old = held
        held = 0L
        if (old != 0L) main.postDelayed({ release(old) }, 5000)
    }

    private companion object {
        const val MATCH = ViewGroup.LayoutParams.MATCH_PARENT

        // The same way in as media_kit: mpv wants a reference it can keep.
        fun hold(surface: Any): Long = runCatching {
            Class.forName("com.alexmercerind.mediakitandroidhelper.MediaKitAndroidHelper")
                .getDeclaredMethod("newGlobalObjectRef", Any::class.java)
                .apply { isAccessible = true }
                .invoke(null, surface) as Long
        }.getOrDefault(0L)

        fun release(ref: Long) {
            runCatching {
                Class.forName("com.alexmercerind.mediakitandroidhelper.MediaKitAndroidHelper")
                    .getDeclaredMethod("deleteGlobalObjectRef", Long::class.javaPrimitiveType)
                    .apply { isAccessible = true }
                    .invoke(null, ref)
            }
        }
    }
}
