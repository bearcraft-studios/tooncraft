package io.github.artcraftandroid.tooncraft.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class GalleryNameTest {
    /** The media store numbers a name up to 32 files, then throws: the next goes in under its date. */
    @Test
    fun aNameTheGalleryHasTooManyOfIsDated() {
        val taken = mutableSetOf<String>()
        fun store(name: String): String {
            val (stem, ext) = name.substringBeforeLast('.') to name.substringAfterLast('.')
            val free = (0 until 32).map { if (it == 0) name else "$stem ($it).$ext" }.firstOrNull { it !in taken }
            return (free ?: throw IllegalStateException("Failed to build unique file")).also { taken += it }
        }
        val names = (1..70).map { underAFreeName("Untitled.png", "2026-01-31 09.05.%02d".format(it % 60), ::store) }
        assertEquals("Untitled.png", names[0])
        assertEquals("Untitled (31).png", names[31])
        assertEquals("Untitled 2026-01-31 09.05.33.png", names[32])
        assertEquals(70, names.toSet().size)
        assertEquals("notes 1", datedName("notes", "1"))
        assertTrue(nameStamp(), Regex("""\d{4}-\d\d-\d\d \d\d\.\d\d\.\d\d""").matches(nameStamp()))
    }
}
