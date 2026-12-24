package io.github.artcraftandroid.tooncraft.audio

import io.github.artcraftandroid.tooncraft.video.VideoServices
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * A sound too long to decode within the memory the app may take (some twenty minutes of stereo and
 * up) threw an out-of-memory error out of the decoder the core calls: no exception, so nothing
 * caught it, the core was left with nothing to read where the sound should be, and the import
 * waiting for it never ended. It is none, as a sound that can't be read is.
 */
class DecodedOrNoneTest {
    @Test
    fun whatIsDecodedIsGiven() {
        val told = mutableListOf<OutOfMemoryError>()
        assertEquals("a sound", decodedOrNone({ told += it }) { "a sound" })
        assertTrue(told.isEmpty())
    }

    @Test
    fun aDecoderThatFailsGivesNone() {
        val told = mutableListOf<OutOfMemoryError>()
        assertNull(decodedOrNone<String>({ told += it }) { throw IllegalStateException("no sound in the file") })
        assertTrue(told.isEmpty())
    }

    @Test
    fun aSoundTooBigForTheAppsMemoryGivesNoneAndIsTold() {
        val told = mutableListOf<OutOfMemoryError>()
        assertNull(decodedOrNone<String>({ told += it }) { throw OutOfMemoryError("Failed to allocate a 268435472 byte allocation") })
        assertEquals(1, told.size)
    }

    /** The core's own call: nothing thrown back at it, whatever the decoder does. */
    @Test
    fun theSoundTheCoreAsksForIsNoneWhenItIsTooBigOrUnreadable() {
        assertNull(VideoServices { throw OutOfMemoryError("Failed to allocate a 268435472 byte allocation") }.sound("long.mp3"))
        assertNull(VideoServices { throw IllegalStateException("no sound in the file") }.sound("text.mp3"))
    }
}
