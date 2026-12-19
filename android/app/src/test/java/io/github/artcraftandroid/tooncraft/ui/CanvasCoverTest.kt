package io.github.artcraftandroid.tooncraft.ui

import androidx.compose.runtime.MonotonicFrameClock
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class CanvasCoverTest {
    /** A 60 Hz display's frames, counted, one each time one is asked for. */
    private class Frames : MonotonicFrameClock {
        var count = 0
        override suspend fun <R> withFrameNanos(onFrame: (frameTimeNanos: Long) -> R): R {
            count++
            return onFrame(count * 16_666_667L)
        }
    }

    /**
     * #106: a project opened with the timeline expanded showed none of its layers. The editor's first
     * frame put the cover up (no window yet); the window came, and with the GPU device kept from the
     * window before it showed its first frame before the overlay looked (the expanded timeline made
     * the editor's first frames slow). The core said no cover was due at the first look, and the
     * page stayed over the canvas for good.
     */
    @Test
    fun aWindowThatShowedItsFrameBeforeTheFirstLookHasItsCoverTakenOff() = runBlocking {
        var shown: String? = "the page"
        val frames = Frames()
        withContext(frames) { followCover({ null as String? }) { shown = it } }
        assertNull("the page left over the canvas", shown)
        assertEquals("taken off a frame after the look", 1, frames.count)
    }

    /** While the window has shown nothing the cover follows the view, each frame; a frame after its first one, it comes off. */
    @Test
    fun theCoverFollowsTheViewUntilTheWindowShowsAFrameThenComesOffAFrameLater() = runBlocking {
        val due = listOf("fitted", "bars moved", "turned").iterator()
        val seen = mutableListOf<String?>()
        val frames = Frames()
        withContext(frames) { followCover({ if (due.hasNext()) due.next() else null }) { seen += it } }
        assertEquals(listOf("fitted", "bars moved", "turned", null), seen)
        assertEquals(4, frames.count)
    }
}
