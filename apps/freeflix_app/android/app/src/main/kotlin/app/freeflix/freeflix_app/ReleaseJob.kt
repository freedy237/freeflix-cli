package app.freeflix.freeflix_app

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import android.util.Log
import java.io.File
import kotlin.concurrent.thread

/** Looks at the followed series a few times a day, the application closed. */
class ReleaseJob : JobService() {
    override fun onStartJob(parameters: JobParameters): Boolean {
        NativeBridge.start(this)
        thread {
            try {
                // One release per line: title, tab, text.
                NativeBridge.releases(File(filesDir, "AutoFlixCLI").path)
                    .lines()
                    .map { it.split('\t') }
                    .filter { it.size == 2 }
                    .forEach { (title, text) -> Notices.show(this, title, text) }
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
