package io.github.artcraftandroid.tooncraft.ui

import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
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

    @Test
    fun aOneLineFieldTappedLeftOfItsTextOpensAllChosenAndWhatIsTypedReplacesIt() {
        // the bone card's name, right-aligned, tapped on its empty left part: the tap's caret (at
        // 0) once stayed, so "x" gave "xB1"
        val o = FieldOpening()
        assertFalse(o.focus(false))
        val held = editingStart("B1")
        assertTrue("the keyboard came", o.focus(true))
        val opened = openedForTyping(held, singleLine = true)
        assertEquals(TextRange(0, 2), opened.selection)
        // the tap's own caret, in the same moment, leaves the choice
        val tapped = o.change("B1", opened.copy(selection = TextRange(0)))
        assertEquals(TextRange(0, 2), tapped.selection)
        assertEquals("B1", tapped.text)
        // what is typed over the choice replaces it
        val typed = TextFieldValue("x", TextRange(1))
        assertEquals(typed, o.change("B1", typed))
        // once open, a tap puts the caret where it lands
        assertEquals(TextRange(1), o.change("x", typed.copy(selection = TextRange(1))).selection)
        assertEquals(TextRange(0), o.change("x", typed.copy(selection = TextRange(0))).selection)
        // still focused: no second opening
        assertFalse(o.focus(true))
        // the keyboard gone and back: all chosen again, the tap's caret dropped again
        assertFalse(o.focus(false))
        assertTrue(o.focus(true))
        assertEquals(TextRange(0, 1), o.change("x", typed.copy(selection = TextRange(1))).selection)
    }

    @Test
    fun anOpeningEndsWithItsFramesOrTheKeyboardLeaving() {
        val o = FieldOpening()
        assertTrue(o.focus(true))
        assertTrue(o.opening)
        assertEquals(1, o.opened)
        // two frames on (no tap's caret came: the tap landed where the caret was)
        o.over()
        assertEquals(TextRange(3), o.change("abc", TextFieldValue("abc", TextRange(3))).selection)
        // the keyboard gone at once
        o.focus(false)
        assertTrue(o.focus(true))
        o.focus(false)
        assertFalse(o.opening)
        assertEquals(TextRange(1), o.change("abc", TextFieldValue("abc", TextRange(1))).selection)
    }

    @Test
    fun theSizePreviewsValueOpenedByCodeHasAllOfItChosen() {
        // "51px" opened for typing by code: "30" typed replaces it (it once gave "51px30", which
        // read as 5130)
        val label = openedForTyping(editingStart("51px"), singleLine = true)
        assertEquals("51px", label.text)
        assertEquals(TextRange(0, 4), label.selection)
    }

    @Test
    fun aFieldOfManyLinesKeepsItsCaretAndATapsCaret() {
        // a marker's comment: opened by code with the caret at the end, tapped where the tap lands
        val o = FieldOpening()
        assertTrue(o.focus(true, chooses = false))
        assertFalse(o.opening)
        val note = openedForTyping(editingStart("a note"), singleLine = false)
        assertEquals(TextRange(6), note.selection)
        assertEquals(TextRange(2), o.change("a note", note.copy(selection = TextRange(2))).selection)
    }
}
