package io.github.artcraftandroid.tooncraft.ui

import java.io.File
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * In fullscreen (the button's, or a window too small for the bars) the editor's fullscreen branch
 * returns before the bars and all that is composed with them. The box that takes the touches while
 * leaving waits on the save was among them, so the system's Back left the editor taking strokes
 * while its project was saved and let go of (they were lost); so was the alert of a save that
 * failed, which went unsaid for as long as fullscreen lasted. (The tests run in the app's module
 * folder.)
 */
class FullscreenLeavingTest {
    private val editor = File("src/main/java/io/github/artcraftandroid/tooncraft/ui/EditorScreen.kt").readText()

    /** The editor's fullscreen branch: from where it begins to where it leaves the bars out. */
    private fun fullscreenBranch(): String {
        val begins = editor.indexOf("if (full) {")
        val leaves = editor.indexOf("return@BoxWithConstraints")
        assertTrue("the editor's fullscreen branch is found", begins > 0 && leaves > begins)
        return editor.substring(begins, leaves)
    }

    @Test
    fun leavingTakesTheTouchesInFullscreenToo() {
        assertTrue("the leaving box is composed in the fullscreen branch", fullscreenBranch().contains("if (vm.leaving) LeavingBox("))
    }

    @Test
    fun aSaveThatFailedIsToldInFullscreenToo() {
        assertTrue("the failed save's alert is composed in the fullscreen branch", fullscreenBranch().contains("SaveTroubleAlert("))
    }
}
