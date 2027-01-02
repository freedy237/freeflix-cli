package app.freeflix.freeflix_app

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.os.Build
import android.util.Log
import java.io.File
import java.io.IOException
import kotlin.concurrent.thread

/**
 * The application replaces itself, without the screens of the installer.
 * Android allows it from version 12 on, and may still ask once.
 */
class Updates : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action == Intent.ACTION_MY_PACKAGE_REPLACED) return reopen(context)
        when (intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)) {
            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                @Suppress("DEPRECATION")
                val question = intent.getParcelableExtra<Intent>(Intent.EXTRA_INTENT) ?: return
                try {
                    context.startActivity(question.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                } catch (error: RuntimeException) {
                    Log.w("FreeFlix", "Update question refused", error)
                    usual?.invoke()
                }
            }
            PackageInstaller.STATUS_SUCCESS -> {}
            // The viewer said no.
            PackageInstaller.STATUS_FAILURE_ABORTED -> mark(context).delete()
            else -> {
                Log.w("FreeFlix", "Update: " + intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE))
                mark(context).delete()
                usual?.invoke()
            }
        }
    }

    /** Android closed the application to replace it, and does not open it again. */
    private fun reopen(context: Context) {
        if (!mark(context).delete()) return
        val french = context.resources.configuration.locales[0].language == "fr"
        Notices.show(
            context,
            if (french) "FreeFlix est à jour" else "FreeFlix is up to date",
            if (french) "Touche pour le rouvrir." else "Touch to open it again.",
            "/",
        )
    }

    companion object {
        /** The installer of the system, for a phone that refuses this way. */
        private var usual: (() -> Unit)? = null

        private fun mark(context: Context) = File(context.filesDir, "updating")

        fun install(context: Context, file: File, otherwise: () -> Unit) {
            usual = otherwise
            thread {
                val installer = context.packageManager.packageInstaller
                var number = -1
                try {
                    // Those that a closed application left behind.
                    installer.mySessions.forEach { installer.abandonSession(it.sessionId) }
                    val order = PackageInstaller.SessionParams(
                        PackageInstaller.SessionParams.MODE_FULL_INSTALL,
                    ).apply {
                        setAppPackageName(context.packageName)
                        setSize(file.length())
                        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                            setRequireUserAction(
                                PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED,
                            )
                        }
                    }
                    number = installer.createSession(order)
                    installer.openSession(number).use { session ->
                        session.openWrite("update", 0, file.length()).use { output ->
                            file.inputStream().use { it.copyTo(output, 1 shl 16) }
                            session.fsync(output)
                        }
                        mark(context).writeText("")
                        session.commit(
                            PendingIntent.getBroadcast(
                                context,
                                number,
                                Intent(context, Updates::class.java),
                                // Android writes its answer in it.
                                PendingIntent.FLAG_UPDATE_CURRENT or
                                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                                        PendingIntent.FLAG_MUTABLE
                                    } else {
                                        0
                                    },
                            ).intentSender,
                        )
                    }
                } catch (error: IOException) {
                    failed(context, installer, number, error)
                } catch (error: RuntimeException) {
                    failed(context, installer, number, error)
                }
            }
        }

        private fun failed(
            context: Context,
            installer: PackageInstaller,
            number: Int,
            error: Exception,
        ) {
            Log.w("FreeFlix", "Update not possible from here", error)
            mark(context).delete()
            try {
                if (number >= 0) installer.abandonSession(number)
            } catch (_: RuntimeException) {
                // Gone already.
            }
            usual?.invoke()
        }
    }
}
