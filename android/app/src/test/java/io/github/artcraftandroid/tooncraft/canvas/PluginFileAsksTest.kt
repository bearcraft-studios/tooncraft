package io.github.artcraftandroid.tooncraft.canvas

import org.junit.Assert.assertEquals
import org.junit.Test

class PluginFileAsksTest {
    private val opened = mutableListOf<List<String>>()
    private val answered = mutableListOf<String>()
    private var opens = true
    private val asks = PluginFileAsks(
        open = {
            opened += it
            opens
        },
        answer = { plugin, request, name, bytes -> answered += "$plugin $request '$name' ${bytes?.size}" },
    )

    @Test
    fun aFilePickedOrACancelledPickerComesBackToThePluginThatAskedOnce() {
        asks.ask("jane.pens", 3uL, listOf("image/png", "image/jpeg"))
        assertEquals(listOf(listOf("image/png", "image/jpeg")), opened)
        assertEquals(emptyList<String>(), answered)
        asks.picked("tip.png", ByteArray(5))
        asks.picked("tip.png", ByteArray(5))
        asks.ask("jane.pens", 4uL, emptyList())
        assertEquals(listOf("*/*"), opened.last())
        asks.picked("", null)
        assertEquals(listOf("jane.pens 3 'tip.png' 5", "jane.pens 4 '' null"), answered)
    }

    @Test
    fun anAskWhileThePickerShowsAndOneItCantShowForAreAnsweredAsCancelled() {
        asks.ask("jane.pens", 1uL, emptyList())
        asks.ask("joe.pens", 2uL, emptyList())
        assertEquals(1, opened.size)
        asks.picked("a.png", ByteArray(1))
        opens = false
        asks.ask("jane.pens", 5uL, emptyList())
        opens = true
        asks.ask("jane.pens", 6uL, emptyList())
        asks.picked("b.png", ByteArray(2))
        assertEquals(
            listOf("joe.pens 2 '' null", "jane.pens 1 'a.png' 1", "jane.pens 5 '' null", "jane.pens 6 'b.png' 2"),
            answered,
        )
    }
}
