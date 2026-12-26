package io.github.artcraftandroid.tooncraft.canvas

import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

/** What waits for the screen's thread, and the threads' own work, as the app closes. */
class UntilClosedTest {
    /** The screen's thread: what waits for its turn, and after how long. */
    private val waiting = ArrayDeque<Pair<Runnable, Long>>()
    private val main = UntilClosed { work, ms -> waiting.add(work to ms) }

    private fun runAll() {
        while (waiting.isNotEmpty()) waiting.removeFirst().first.run()
    }

    /** A session as the bindings make it: asked once it is closed, it throws. */
    private class Asked {
        var closed = false
        var times = 0

        fun appearance() {
            check(!closed) { "Session object has already been destroyed" }
            times++
        }
    }

    @Test
    fun aWakeThatWaitsAsTheAppClosesNeverAsksTheClosedSession() {
        val session = Asked()
        assertTrue(main.post { session.appearance() })
        runAll()
        assertEquals("open: done as it comes", 1, session.times)
        // the app closes: its plugins stop, and that wakes the interface once more
        main.post { session.appearance() }
        main.postDelayed({ session.appearance() }, 200)
        assertEquals(listOf(0L, 200L), waiting.map { it.second })
        main.close()
        assertFalse("told that nothing comes of it", main.post { session.appearance() })
        session.closed = true
        runAll()
        assertEquals("closed: dropped", 1, session.times)
    }

    @Test
    fun workOnItsOwnThreadEndsQuietlyWhenTheAppClosesInTheMiddleOfIt() {
        val session = Asked()
        val done = mutableListOf<String>()
        main.whileOpen {
            done += "the file read"
            main.close()
            session.closed = true
            session.appearance()
            done += "taken in"
        }
        main.whileOpen { done += "begun after" }
        assertEquals(listOf("the file read"), done)
    }

    @Test
    fun whatGoesWrongWhileTheAppIsOpenIsNotHidden() {
        assertThrows(IllegalStateException::class.java) { main.whileOpen { error("a real fault") } }
        main.post { error("a real fault") }
        assertThrows(IllegalStateException::class.java) { runAll() }
    }

    @Test
    fun theSessionIsClosedOnlyOnceTheSavesAskedForAndTheOpenUnderWayAreDone() {
        val saver = Executors.newSingleThreadExecutor()
        val opener = Executors.newSingleThreadExecutor()
        val go = CountDownLatch(1)
        val session = Asked()
        val happened = java.util.Collections.synchronizedList(mutableListOf<String>())
        val ask = { what: String ->
            session.appearance()
            happened += what
        }
        saver.execute {
            go.await()
            ask("saved")
        }
        saver.execute { ask("saved again") }
        opener.execute {
            go.await()
            Thread.sleep(100)
            ask("opened")
        }
        closeAfter(saver, listOf(opener)) {
            session.closed = true
            happened += "closed"
        }
        go.countDown()
        assertTrue(saver.awaitTermination(20, TimeUnit.SECONDS))
        assertEquals(setOf("saved", "saved again", "opened"), happened.take(3).toSet())
        assertEquals(4, happened.size)
        assertEquals("closed", happened.last())
        assertTrue(opener.isTerminated)
    }
}
