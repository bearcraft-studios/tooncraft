package io.github.artcraftandroid.tooncraft.canvas

import java.util.concurrent.ExecutorService
import java.util.concurrent.TimeUnit

/**
 * The screen's thread for all that is handed back to it and then asks the model's session something
 * ([put]: the work, and after how many ms). What still waits when the model is closed is dropped: the
 * session is gone by the time its turn comes, and asking one that is gone takes the app down (a plugin
 * told that the app closes may still change something and wake the interface once more).
 */
internal class UntilClosed(private val put: (Runnable, Long) -> Boolean) {
    @Volatile
    var closed = false
        private set

    /** [work] on the screen's thread; false (it is never done) once the model is closed. */
    fun post(work: Runnable): Boolean = postDelayed(work, 0)

    fun postDelayed(work: Runnable, ms: Long): Boolean =
        !closed && put(Runnable { whileOpen { work.run() } }, ms)

    /**
     * [work] unless the model is closed. On a thread of its own the model may close in the middle of it
     * (a picked file takes a while to read): it ends where it asks the closed session, and nothing comes
     * of it. What goes wrong while the model is open is thrown on as ever.
     */
    fun whileOpen(work: () -> Unit) {
        if (closed) return
        try {
            work()
        } catch (e: IllegalStateException) {
            if (!closed) throw e
        }
    }

    /** From now on nothing more is done. */
    fun close() {
        closed = true
    }
}

/**
 * [close]s what the threads' work uses once that work is done: on [last], after what was asked of it
 * before (a save among it, which a session closed first would have lost) and after what [others] still
 * do (a minute at most). None of them takes more work from here on.
 */
internal fun closeAfter(last: ExecutorService, others: List<ExecutorService>, close: () -> Unit) {
    others.forEach { it.shutdown() }
    last.execute {
        others.forEach { it.awaitTermination(1, TimeUnit.MINUTES) }
        close()
    }
    last.shutdown()
}
