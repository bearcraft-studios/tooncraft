package io.github.artcraftandroid.tooncraft.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class FrameLineTest {
    // the core's two answers, as its tests pin them: frames a frame's width apart from 1 in, a cell
    // a point short of the next
    private var asked = 0
    private fun line(fw: Float, scroll: Float) = FrameLine(
        fw,
        scroll,
        firstX = { frame, w, by ->
            asked++
            1f + w * (frame - 1u).toFloat() - by
        },
        widthOf = { length, w ->
            asked++
            maxOf(w * length.toFloat() - 1f, 1f)
        },
    )

    /**
     * The timeline drawn over ten rows of 120 drawings: the core asked once for the first frame and once for each length
     * of cell, where each drawing of the scene was asked for twice (2,400 crossings into the core a frame played).
     */
    @Test
    fun aScenesCellsAreLaidWithoutAskingTheCoreForEach() {
        val (fw, scroll, shown) = Triple(20f, 800f, 900f)
        val line = line(fw, scroll)
        var drawn = 0
        for (row in 0 until 10) {
            for (k in 0 until 120) {
                val start = (2 * k + 1).toUInt()
                val length = if (k % 7 == 0) 1u else 2u
                if (!line.shows(start, length, shown)) continue
                drawn++
                assertEquals(1f + fw * (2 * k) - scroll, line.x(start), 1e-3f)
                assertEquals(fw * length.toFloat() - 1f, line.width(length), 1e-3f)
            }
        }
        assertTrue("asked $asked times for $drawn cells", asked <= 3)
        // two frames a cell, 45 frames in view: some 23 cells a row and those cut at its ends
        assertTrue("$drawn cells drawn of 1200", drawn in 220..260)
    }

    @Test
    fun aCellShowsWhileAnyOfItOrItsMarksDo() {
        val line = line(80f, 1000f)
        // frame 1 lies 999 units left of the view
        assertFalse(line.shows(1u, 12u, 900f))
        assertTrue(line.shows(1u, 13u, 900f))
        assertTrue(line.shows(13u, 1u, 900f))
        assertTrue(line.shows(24u, 1u, 900f))
        assertFalse(line.shows(25u, 4u, 900f))
    }

    @Test
    fun whatEqualsTheLastIsTheLastItself() {
        data class Tools(val tool: String, val size: Float)
        val kept = KeptValue<Tools>()
        val first = kept.of(Tools("brush", 0.5f))
        assertSame(first, kept.of(Tools("brush", 0.5f)))
        val bigger = kept.of(Tools("brush", 0.6f))
        assertEquals(0.6f, bigger.size, 0f)
        assertSame(bigger, kept.of(Tools("brush", 0.6f)))
        assertEquals(first, kept.of(Tools("brush", 0.5f)))
    }
}
