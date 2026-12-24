package io.github.artcraftandroid.tooncraft.canvas

import java.io.File
import java.nio.file.Files
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Earlier runs' undo pictures go once as a run starts; this run's stay, the screen made again or not. */
class UndoFolderTest {
    @Test
    fun onlyEarlierRunsFilesGo() {
        val own = Files.createTempDirectory("undo-folder").toFile()
        try {
            val left = File(own, "undo/run-1/1.dvtx").apply { parentFile!!.mkdirs(); writeText("left") }
            val run = UndoFolder()
            val folder = run.inside(own)
            assertFalse("an earlier run's", left.exists())
            val mine = File(folder, "run-2/1.dvtx").apply { parentFile!!.mkdirs(); writeText("mine") }
            run.inside(own)
            assertTrue("this run's", mine.exists())
        } finally {
            own.deleteRecursively()
        }
    }
}
