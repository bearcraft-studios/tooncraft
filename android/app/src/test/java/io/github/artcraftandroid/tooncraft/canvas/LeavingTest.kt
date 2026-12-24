package io.github.artcraftandroid.tooncraft.canvas

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * A file opened with the app while a project was open let go of that project and only then copied
 * the file in, the editor still on the screen and taking strokes all the while: with no file to be
 * saved to, they went without a word. From before its project is closed until the projects screen
 * shows, the editor takes no input.
 */
class LeavingTest {
    private val saver = ArrayDeque<Runnable>()
    private val screen = ArrayDeque<Runnable>()
    private val notices = ArrayDeque<Runnable>()
    private var blocked = false
    private var shown = false
    private val happened = mutableListOf<String>()
    private val leave = Leaving(saver::addLast, screen::addLast, notices::addLast) { underWay, says ->
        blocked = underWay
        shown = says
    }

    private fun ArrayDeque<Runnable>.runAll() {
        while (isNotEmpty()) removeFirst().run()
    }

    /** What happens, with whether the editor took input as it did. */
    private fun note(what: String) {
        happened += if (blocked) what else "$what, the editor taking strokes"
    }

    private fun leaveFor(file: String, saved: Boolean = true) = leave.start(
        close = {
            note("closed")
            saved
        },
        then = {
            note("copied $file")
            file
        },
    ) { note("shown $it") }

    @Test
    fun theEditorTakesNoInputFromBeforeItsProjectIsClosedUntilTheProjectsScreenShows() {
        leaveFor("Walk")
        assertTrue("before the saver has begun", blocked)
        saver.runAll()
        assertTrue("closed and copied, the projects screen not shown yet", blocked)
        assertEquals(listOf("closed", "copied Walk"), happened)
        screen.runAll()
        assertEquals(listOf("closed", "copied Walk", "shown Walk"), happened)
        assertFalse(blocked)
    }

    @Test
    fun aProjectThatCouldNotBeSavedKeepsTheEditorWhichTakesInputAgain() {
        leaveFor("Walk", saved = false)
        saver.runAll()
        screen.runAll()
        assertEquals(listOf("closed"), happened)
        assertFalse(blocked)
    }

    @Test
    fun aLongSaveIsToldWhileItLastsOnly() {
        leaveFor("Walk")
        assertFalse(shown)
        notices.removeFirst().run()
        assertTrue(blocked && shown)
        saver.runAll()
        screen.runAll()
        assertFalse(blocked || shown)
        // a quick one's time comes once it is over
        leaveFor("Run")
        saver.runAll()
        screen.runAll()
        notices.runAll()
        assertFalse(blocked || shown)
    }

    @Test
    fun aFileOpenedWhileTheEditorIsLeftAlreadyHoldsItUntilBothAreDone() {
        leaveFor("Walk")
        leaveFor("Run")
        saver.removeFirst().run()
        screen.runAll()
        assertTrue("the second still to come", blocked)
        saver.runAll()
        screen.runAll()
        assertFalse(blocked)
        assertEquals(listOf("closed", "copied Walk", "shown Walk", "closed", "copied Run", "shown Run"), happened)
    }
}
