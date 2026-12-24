package io.github.artcraftandroid.tooncraft.ui

import java.io.ByteArrayInputStream
import java.io.FileNotFoundException
import java.io.IOException
import java.io.InputStream
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Add Layer › Image read the picked file on a thread of its own with nothing round it: a file that
 * couldn't be opened or read to its end (another app's, gone or out of reach) ended the app there.
 * It is none, and why is told.
 */
class ReadOrNoneTest {
    @Test
    fun aFileReadWholeGivesItsBytes() {
        val told = mutableListOf<Throwable>()
        assertArrayEquals(byteArrayOf(1, 2, 3), readOrNone({ ByteArrayInputStream(byteArrayOf(1, 2, 3)) }) { told += it })
        assertTrue(told.isEmpty())
    }

    @Test
    fun aFileThatGivesNoStreamIsNone() {
        assertNull(readOrNone({ null }))
    }

    @Test
    fun aFileThatCannotBeOpenedIsNoneAndWhyIsTold() {
        val told = mutableListOf<Throwable>()
        assertNull(readOrNone({ throw FileNotFoundException("gone") }) { told += it })
        assertNull(readOrNone({ throw SecurityException("its permission is over") }) { told += it })
        assertEquals(listOf("gone", "its permission is over"), told.map { it.message })
    }

    @Test
    fun aFileThatStopsPartwayIsNoneAndClosed() {
        var closed = false
        val stops = object : InputStream() {
            private var given = 0
            override fun read(): Int = if (given++ < 4) 7 else throw IOException("the other app went away")
            override fun close() {
                closed = true
            }
        }
        val told = mutableListOf<Throwable>()
        assertNull(readOrNone({ stops }) { told += it })
        assertTrue(closed)
        assertEquals(listOf("the other app went away"), told.map { it.message })
    }

    @Test
    fun aFileTooBigForTheAppsMemoryIsNone() {
        val told = mutableListOf<Throwable>()
        assertNull(readOrNone({ throw OutOfMemoryError("too big") }) { told += it })
        assertEquals(1, told.size)
    }
}
