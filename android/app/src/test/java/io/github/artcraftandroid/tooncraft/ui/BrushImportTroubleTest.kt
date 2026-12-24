package io.github.artcraftandroid.tooncraft.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/**
 * The Brushes popover's Import reads the picked file whole, on the app's own thread: a brush file
 * bigger than about half the memory the app may take (some packs are hundreds of megabytes) threw
 * an out-of-memory error there, which is no exception, so nothing caught it and the app ended.
 */
class BrushImportTroubleTest {
    @Test
    fun aBrushFileTooBigToReadIsToldNotThrownOn() {
        assertEquals(
            "The brushes couldn't be imported: the file is too big for the memory the app may take.",
            brushImportTrouble { throw OutOfMemoryError("Failed to allocate a 536870928 byte allocation") },
        )
    }

    @Test
    fun aFileThatIsNoBrushIsToldAsBefore() {
        assertEquals("The brushes couldn't be imported: no data", brushImportTrouble { error("no data") })
    }

    @Test
    fun brushesTakenInTellNothing() {
        assertNull(brushImportTrouble {})
    }
}
