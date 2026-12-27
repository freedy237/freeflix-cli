package app.freeflix.freeflix_app

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import android.net.Uri
import android.util.Log
import java.io.File
import kotlin.concurrent.thread

/** Looks at the followed series a few times a day, the application closed. */
class ReleaseJob : JobService() {
    override fun onStartJob(parameters: JobParameters): Boolean {
        NativeBridge.start(this)
        thread {
            try {
                // A new version of the application: title and text.
                NativeBridge.update(File(filesDir, "AutoFlixCLI").path).split('\t').takeIf { it.size == 2 }
                    ?.let { (title, text) -> Notices.show(this, title, text, "/") }
                // One release per line: title, text, source, address, picture.
                NativeBridge.releases(File(filesDir, "AutoFlixCLI").path)
                    .lines()
                    .map { it.split('\t') }
                    .filter { it.size == 5 }
                    .forEach { (title, text, source, address, picture) ->
                        val page = Uri.Builder()
                            .path("/detail")
                            .appendQueryParameter("source", source)
                            .appendQueryParameter("url", address)
                            .appendQueryParameter("title", title)
                            .appendQueryParameter("image", picture)
                            .appendQueryParameter("kind", "")
                            .appendQueryParameter("keep", "1")
                        Notices.show(this, title, text, page.build().toString())
                    }
            } catch (error: UnsatisfiedLinkError) {
                Log.w("FreeFlix", "Releases not checked", error)
            }
            jobFinished(parameters, false)
        }
        return true
    }

    /** The phone needs its connection back: asked again next time. */
    override fun onStopJob(parameters: JobParameters) = false

    companion object {
        private const val ID = 11
        private const val EVERY = 6 * 60 * 60 * 1000L

        fun plan(context: Context) {
            val scheduler = context.getSystemService(JobScheduler::class.java)
            if (scheduler.allPendingJobs.any { it.id == ID }) return
            scheduler.schedule(
                JobInfo.Builder(ID, ComponentName(context, ReleaseJob::class.java))
                    .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
                    .setPeriodic(EVERY)
                    .setPersisted(true)
                    .build(),
            )
        }
    }
}
