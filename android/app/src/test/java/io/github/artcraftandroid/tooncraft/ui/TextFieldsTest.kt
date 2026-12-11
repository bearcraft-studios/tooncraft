package io.github.artcraftandroid.tooncraft.ui

import androidx.compose.foundation.text.KeyboardActionScope
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.TextFieldValue
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertSame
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

    /** A keyboard action run as the field runs it. */
    private fun KeyboardActions.press(done: Boolean = true) {
        val scope = object : KeyboardActionScope {
            override fun defaultKeyboardAction(imeAction: ImeAction) {}
        }
        (if (done) onDone else onSearch)?.invoke(scope)
    }

    @Test
    fun aKeptTypingEndsOnDoneTheKeyboardLetGo() {
        // the bone card's name (and an effect's number or fields, the Transform card's): Done only
        // kept what was typed and the field kept the focus, so typing went on into it ("Forez")
        var letGo = 0
        doneEnds(KeyboardActions.Default, endsOnDone = true) { letGo++ }.press()
        assertEquals(1, letGo)
        // a caller's own Done runs first, then the keyboard is let go; its other actions are kept
        val order = mutableListOf<String>()
        val own = KeyboardActions(onDone = { order += "own" }, onSearch = { order += "search" })
        val ends = doneEnds(own, endsOnDone = true) { order += "let go" }
        ends.press()
        assertEquals(listOf("own", "let go"), order)
        ends.press(done = false)
        assertEquals(listOf("own", "let go", "search"), order)
        // a field that doesn't keep its typing keeps the caller's actions as they are
        assertSame(own, doneEnds(own, endsOnDone = false) { letGo++ })
    }

    @Test
    fun aPressOutsideTheFieldHoldingTheKeyboardEndsItsTyping() {
        val watch = TypingWatch()
        // no field holds the keyboard: a press ends nothing
        assertFalse(watch.pressEnds(Offset(10f, 10f)))
        val name = Any()
        watch.holds(name, Rect(100f, 40f, 300f, 71f))
        // in the field: the caret moves, the typing goes on
        assertFalse(watch.pressEnds(Offset(150f, 50f)))
        assertFalse(watch.pressEnds(Offset(100f, 40f)))
        // on the panel round it (it once kept the keyboard and took what was typed next: "Forezq")
        assertTrue(watch.pressEnds(Offset(150f, 200f)))
        assertTrue(watch.pressEnds(Offset(99f, 50f)))
        assertTrue(watch.pressEnds(Offset(300f, 50f)))
        // scrolled with its panel: where it is now
        watch.holds(name, Rect(100f, 140f, 300f, 171f))
        assertTrue(watch.pressEnds(Offset(150f, 50f)))
        assertFalse(watch.pressEnds(Offset(150f, 150f)))
        // another field took the keyboard: the first one letting go after doesn't free it
        val number = Any()
        watch.holds(number, Rect(400f, 300f, 510f, 332f))
        watch.letGo(name)
        assertTrue(watch.pressEnds(Offset(150f, 150f)))
        assertFalse(watch.pressEnds(Offset(450f, 310f)))
        watch.letGo(number)
        assertFalse(watch.pressEnds(Offset(150f, 150f)))
    }

    @Test
    fun aKeptTypingIsKeptOnceEachTimeItEndsHoweverItEnds() {
        val watch = TypingWatch()
        val field = KeptTyping(watch)
        field.area = Rect(0f, 0f, 100f, 30f)
        // laid out, not typed into: presses end nothing, a focus never had ends nothing
        assertFalse(watch.pressEnds(Offset(50f, 100f)))
        assertFalse(field.focus(false))
        // the keyboard comes: a press below it would end the typing
        assertFalse(field.focus(true))
        assertTrue(watch.pressEnds(Offset(50f, 100f)))
        // moved while typing (the panel scrolled): the watch follows it
        field.area = Rect(0f, 100f, 100f, 130f)
        assertFalse(watch.pressEnds(Offset(50f, 110f)))
        // Done (or that press) lets the focus go: kept once; the focus lost again keeps nothing more
        // (Done kept it and the focus lost kept it again: two edits for one)
        assertTrue(field.focus(false))
        assertFalse(field.focus(false))
        assertFalse(watch.pressEnds(Offset(50f, 300f)))
        // typed into again and ended again: kept again
        assertFalse(field.focus(true))
        assertTrue(field.focus(false))
        // gone with the keyboard (its panel closed): presses end nothing, and the focus it loses
        // as it goes still keeps the typing
        assertFalse(field.focus(true))
        field.gone()
        assertFalse(watch.pressEnds(Offset(50f, 300f)))
        assertTrue(field.focus(false))
        // without a watch (outside the editor) the typing is still kept once
        val alone = KeptTyping(null)
        assertFalse(alone.focus(true))
        assertTrue(alone.focus(false))
        assertFalse(alone.focus(false))
    }

    @Test
    fun aNumberFieldEndingOnTextThatIsNoNumberShowsItsLastValue() {
        // Noise's Min typed "--" then Done: "--" stayed in the field, the value unchanged
        val set = mutableListOf<Float>()
        for (junk in listOf("--", "-", "", " ", "1.2.3", "abc", "NaN", "Infinity", "-Infinity")) {
            assertEquals(junk, "20", endNumberTyping(junk, "20") { set += it })
        }
        assertEquals(emptyList<Float>(), set)
        // a number is set; the field shows the value as the app holds it until it comes back changed
        assertEquals("20", endNumberTyping(" 35,5 ", "20") { set += it })
        assertEquals("10°", endNumberTyping("45°", "10°") { set += it })
        assertEquals("0", endNumberTyping("-20", "0") { set += it })
        assertEquals(listOf(35.5f, 45f, -20f), set)
        // the text it opened with sets nothing (a tap in and out makes no edit)
        assertEquals("20", endNumberTyping("20", "20") { set += it })
        assertEquals(3, set.size)
        assertEquals(null, typedNumber("--"))
        assertEquals(12.5f, typedNumber(" 12.5° "))
    }

    /**
     * Every rename field keeps its typing however it ends (EndCaretField's onEnd: Done, a press
     * outside it, the field going), as the effect, Transform and marker fields do: the layer, the
     * timeline row, the scene, the symbol, the palette and the brush renames ended only on Done
     * (or on their own focus handling) and kept typing on a press outside. Read from the sources:
     * each one-line field typed into near a rename.
     */
    @Test
    fun everyRenameFieldKeepsItsTypingHoweverItEnds() {
        val renames = renameFields()
        val notKept = renames.filter { "onEnd" !in it.args }.map { it.where }
        assertTrue("the renames found: ${renames.map { it.where }}", renames.size >= 9)
        assertEquals("rename fields whose typing isn't kept when it ends", emptyList<String>(), notKept)
    }

    /**
     * Every rename field takes the keyboard as it opens: the brush editor's Name row opened a field
     * without it (a second tap brought it), so what was typed went to the editor's key shortcuts ("m"
     * picked the selection tool) and a press outside ended nothing. Read from the sources: a focus
     * requester on the field, asked for just before or after it.
     */
    @Test
    fun everyRenameFieldTakesTheKeyboardAsItOpens() {
        val renames = renameFields()
        val noKeyboard = renames.filter { f ->
            "focusRequester(" !in f.args || "requestFocus()" !in f.before.takeLast(400) + f.after.take(400)
        }.map { it.where }
        assertTrue("the renames found: ${renames.map { it.where }}", renames.size >= 9)
        assertEquals("rename fields that open without the keyboard", emptyList<String>(), noKeyboard)
    }

    /**
     * A slider's typed value (the brush editor's, the easing card's) ends on a press outside it, as
     * the renames and the effect fields do: on the device a press on the editor beside it left the
     * keyboard up and the value untaken ("12" stayed typed in Fall-Off). Read from the source: it
     * keeps its typing through [KeptTyping] on the editor's [TypingWatch], telling it where it is
     * and letting it go when it goes.
     */
    @Test
    fun aSlidersTypedValueEndsOnAPressOutsideIt() {
        val src = java.io.File("src/main/java/io/github/artcraftandroid/tooncraft/ui/TextFields.kt").readText()
        val start = src.indexOf("fun TypedValue(")
        assertTrue(start >= 0)
        val body = src.substring(start, src.indexOf("\n}\n", start))
        for (part in listOf("LocalTypingWatch.current", "KeptTyping(watch)", "kept.area = it.boundsInWindow()", "kept.focus(it.isFocused)", "kept.gone()")) {
            assertTrue("TypedValue lacks $part", part in body)
        }
        // the typed value ends once: Done (which lets the focus go) and the press outside are one end
        val watch = TypingWatch()
        val value = KeptTyping(watch)
        value.area = Rect(400f, 300f, 532f, 330f)
        assertFalse(value.focus(true))
        assertTrue(watch.pressEnds(Offset(200f, 320f)))
        assertTrue(value.focus(false))
        assertFalse(value.focus(false))
        // both sliders' values type through it
        val ui = java.io.File("src/main/java/io/github/artcraftandroid/tooncraft/ui")
        val callers = ui.listFiles().orEmpty().filter { it.name.endsWith(".kt") && "TypedValue(" in it.readText() && it.name != "TextFields.kt" }.map { it.name }.sorted()
        assertEquals(listOf("Brushes.kt", "Popovers.kt"), callers)
    }

    private class Field(val where: String, val args: String, val before: String, val after: String)

    /** Each one-line field typed into near a rename in the ui sources. */
    private fun renameFields(): List<Field> {
        val ui = java.io.File("src/main/java/io/github/artcraftandroid/tooncraft/ui")
        val renames = mutableListOf<Field>()
        for (file in ui.listFiles().orEmpty().filter { it.name.endsWith(".kt") && it.name != "TextFields.kt" }.sortedBy { it.name }) {
            val src = file.readText()
            var at = src.indexOf("EndCaretField(")
            while (at >= 0) {
                val args = callArguments(src, at + "EndCaretField".length)
                val before = src.substring(maxOf(0, at - 700), at)
                if ("singleLine = true" in args && Regex("renam", RegexOption.IGNORE_CASE).containsMatchIn(before + args)) {
                    val where = "${file.name}:${src.substring(0, at).count { it == '\n' } + 1}"
                    val end = at + "EndCaretField".length + args.length
                    renames += Field(where, args, before, src.substring(end, minOf(src.length, end + 700)))
                }
                at = src.indexOf("EndCaretField(", at + 1)
            }
        }
        return renames
    }

    /** The arguments of the call whose opening parenthesis is at [open] in [src], with their parentheses. */
    private fun callArguments(src: String, open: Int): String {
        var depth = 0
        for (i in open until src.length) {
            when (src[i]) {
                '(' -> depth++
                ')' -> if (--depth == 0) return src.substring(open, i + 1)
            }
        }
        return src.substring(open)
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
