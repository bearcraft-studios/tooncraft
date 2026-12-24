package io.github.artcraftandroid.tooncraft.canvas

import org.junit.Assert.assertEquals
import org.junit.Test

/** A window the canvas couldn't be attached to at first is tried again, as long as it is there. */
class WindowTriesTest {
    private val waiting = ArrayDeque<() -> Unit>()
    private var tries = 0

    private fun tries(attachedAt: Int) = WindowTries({ _, f -> waiting += f }) { ++tries >= attachedAt }

    private fun runAll() {
        while (waiting.isNotEmpty()) waiting.removeFirst()()
    }

    @Test
    fun triedAgainUntilAttached() {
        tries(attachedAt = 3).came()
        runAll()
        assertEquals(3, tries)
    }

    @Test
    fun notTriedForAWindowThatWentNorForEver() {
        val gone = tries(attachedAt = Int.MAX_VALUE)
        gone.came()
        gone.went()
        runAll()
        assertEquals(1, tries)
        tries = 0
        gone.came()
        runAll()
        assertEquals(WindowTries.MOST + 1, tries)
    }
}
