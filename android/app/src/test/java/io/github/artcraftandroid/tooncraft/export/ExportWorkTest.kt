package io.github.artcraftandroid.tooncraft.export

import io.github.artcraftandroid.tooncraft.core.ExportResult
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ExportWorkTest {
    /** Runnables kept to run when the test says, as the job's thread's and the screen's queues. */
    private class Queue {
        val jobs = ArrayDeque<Runnable>()
        fun add(r: Runnable) {
            jobs.addLast(r)
        }
        fun runAll() {
            while (jobs.isNotEmpty()) jobs.removeFirst().run()
        }
    }

    private val movie = ExportResult("export/Walk.mp4", "Walk.mp4", "video/mp4", false)

    /**
     * The page gone (the window too small for it) and back while a job runs: the job is still the one
     * under way, no second starts beside it, and what it made waits to be handed out.
     */
    @Test
    fun aJobOutlivesThePageAndNoSecondStartsBesideIt() {
        val (thread, screen) = Queue() to Queue()
        val work = ExportWork(thread::add, screen::add)
        assertTrue(work.start(3, { movie }, { throw AssertionError("not let go") }, { throw it }))
        // the page is back (or another export is asked for): the job is there, and the only one
        assertEquals(3, work.job?.steps)
        assertTrue(work.underWay)
        assertFalse(work.start(1, { throw AssertionError("not run") }, {}, {}))
        thread.runAll()
        assertFalse(work.toShare)
        screen.runAll()
        assertNull(work.job)
        assertTrue(work.toShare)
        assertEquals(movie, work.made)
        // not handed out yet: its folder is still wanted
        assertFalse(work.free)
        work.toShare = false
        assertTrue(work.free)
    }

    /** Called off: the sheet goes at once, the next job waits for its thread, and nothing is made or told. */
    @Test
    fun aJobCalledOffIsLetGoOfAndTheNextWaitsForItsThread() {
        val (thread, screen) = Queue() to Queue()
        val work = ExportWork(thread::add, screen::add)
        var let = 0
        assertFalse(work.cancel())
        work.start(3, { running -> assertTrue(running.cancelled); movie }, { let++ }, { throw it })
        assertTrue(work.cancel())
        assertNull(work.job)
        assertFalse(work.free)
        thread.runAll()
        screen.runAll()
        assertEquals(1, let)
        assertNull(work.made)
        assertFalse(work.toShare)
        assertTrue(work.free)
    }

    @Test
    fun aJobThatFailsIsLetGoOfAndTold() {
        val (thread, screen) = Queue() to Queue()
        val work = ExportWork(thread::add, screen::add)
        val fault = IllegalStateException("no room")
        var told: Throwable? = null
        var let = 0
        work.start(3, { throw fault }, { let++ }, { told = it })
        thread.runAll()
        screen.runAll()
        assertEquals(fault, told)
        assertEquals(1, let)
        assertFalse(work.underWay)
    }
}
