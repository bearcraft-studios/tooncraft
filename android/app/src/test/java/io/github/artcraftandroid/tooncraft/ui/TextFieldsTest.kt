package io.github.artcraftandroid.tooncraft.ui

import androidx.compose.ui.text.TextRange
import org.junit.Assert.assertEquals
import org.junit.Test

class TextFieldsTest {
    @Test
    fun aFieldOpenedForTypingHasItsCaretAfterTheText() {
        // a layer's name opened for renaming: typing goes on after it (was before its first letter)
        val name = editingStart("Layer 2")
        assertEquals("Layer 2", name.text)
        assertEquals(TextRange(7), name.selection)
        assertEquals(TextRange(0), editingStart("").selection)
    }

    @Test
    fun aSlidersValueOpenedForTypingHasAllOfItChosen() {
        // the number typed replaces it
        assertEquals(TextRange(0, 4), editingStart("12px", chooseAll = true).selection)
        assertEquals(TextRange(0, 3), editingStart("70%", chooseAll = true).selection)
    }
}
