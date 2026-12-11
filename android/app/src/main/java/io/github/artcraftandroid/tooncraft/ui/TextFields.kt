package io.github.artcraftandroid.tooncraft.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusManager
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.boundsInWindow
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.input.VisualTransformation

/**
 * What a field holds as editing begins on [text]: the caret after the last character, as the
 * system's own fields put it when they are opened for typing, or all of it chosen ([chooseAll]) for
 * a value typed over (a slider's number).
 */
fun editingStart(text: String, chooseAll: Boolean = false): TextFieldValue =
    TextFieldValue(text, if (chooseAll) TextRange(0, text.length) else TextRange(text.length))

/**
 * What a field holding [v] holds once it gets the keyboard, by a tap or by code: a one-line field
 * ([singleLine]) all of it chosen, so what is typed replaces it, wherever the tap landed; a field
 * of many lines as it was (its caret at the end when opened by code, where a tap puts it).
 */
fun openedForTyping(v: TextFieldValue, singleLine: Boolean): TextFieldValue =
    if (singleLine) v.copy(selection = TextRange(0, v.text.length)) else v

/**
 * The change [next] to a field holding [text] while it is [opening] (it has just got the keyboard
 * and chosen all of its text): the caret the opening tap puts where it lands, the text unchanged,
 * is dropped, so the text stays all chosen; anything typed is taken.
 */
fun changeWhileOpening(text: String, next: TextFieldValue, opening: Boolean): TextFieldValue =
    if (opening && next.text == text) next.copy(selection = TextRange(0, text.length)) else next

/**
 * A field's getting the keyboard, so a one-line field opens all chosen ([openedForTyping]) and the
 * tap that opened it, which puts its caret in the same moment, leaves the choice
 * ([changeWhileOpening]). The opening lasts until the next change, the keyboard leaving, or two
 * frames ([rememberFieldOpening]).
 */
class FieldOpening {
    /** Changes now are the opening tap's. */
    var opening = false
        private set

    /** How many times it has opened choosing all (the frames' wait starts again on each). */
    var opened = 0
        private set
    private var focused = false

    /**
     * The field's focus is now [isFocused]: whether the keyboard has just come to it (it should
     * hold [openedForTyping] then). [chooses]: it opens all chosen (one line).
     */
    fun focus(isFocused: Boolean, chooses: Boolean = true): Boolean {
        val came = isFocused && !focused
        focused = isFocused
        if (came && chooses) {
            opening = true
            opened++
        }
        if (!isFocused) opening = false
        return came
    }

    /** The change [next] to a field holding [text], as [changeWhileOpening]; it ends the opening. */
    fun change(text: String, next: TextFieldValue): TextFieldValue {
        val taken = changeWhileOpening(text, next, opening)
        opening = false
        return taken
    }

    /** The opening is over (its frames have passed). */
    fun over() {
        opening = false
    }
}

/**
 * The one-line field whose typing is kept when it ends ([EndCaretField]'s onEnd) that holds the
 * keyboard, and where it is in the window: a press anywhere else ends its typing
 * ([endsTypingOnPressOutside]), as the system's fields end on a tap outside them.
 */
class TypingWatch {
    private var holder: Any? = null
    private var area: Rect? = null

    /** Where the presses watched are laid out (the editor), to put them in the window. */
    var watched: LayoutCoordinates? = null

    /** Field [key] holds the keyboard, laid out over [area] (window pixels). */
    fun holds(key: Any, area: Rect) {
        holder = key
        this.area = area
    }

    /** Field [key] let the keyboard go (a field that took it since keeps it). */
    fun letGo(key: Any) {
        if (holder !== key) return
        holder = null
        area = null
    }

    /** Whether a press at [at] (window pixels) ends the typing: it lands outside the field holding the keyboard. */
    fun pressEnds(at: Offset): Boolean = area?.contains(at) == false
}

/** The editor's [TypingWatch] (none: presses end no typing). */
val LocalTypingWatch = staticCompositionLocalOf<TypingWatch?> { null }

/**
 * A one-line field whose typing is kept when it ends, however it ends: the keyboard's Done, a press
 * outside it, the panel holding it closing. It tells [watch] where it is while it has the keyboard;
 * what was typed is kept once each time it had it (Done and the focus it then loses are one end).
 */
class KeptTyping(private val watch: TypingWatch?) {
    private var had = false

    /** Where the field is in the window (it moves as its panel scrolls). */
    var area: Rect? = null
        set(v) {
            field = v
            if (had && v != null) watch?.holds(this, v)
        }

    /** The field's focus is now [isFocused]: whether its typing has just ended (keep what was typed). */
    fun focus(isFocused: Boolean): Boolean {
        if (isFocused) {
            had = true
            area?.let { watch?.holds(this, it) }
            return false
        }
        if (!had) return false
        had = false
        watch?.letGo(this)
        return true
    }

    /** The field is gone: presses no longer end its typing (the focus it loses as it goes still ends it). */
    fun gone() {
        watch?.letGo(this)
    }
}

/**
 * The keyboard's actions for a field whose typing ends on Done ([endsOnDone]): Done runs the
 * caller's own Done, if it gives one, then lets the keyboard go ([letGo]; left to itself the field
 * only hid the keyboard and kept the focus, so typing went on into it); else [given] as it is.
 */
fun doneEnds(given: KeyboardActions, endsOnDone: Boolean, letGo: () -> Unit): KeyboardActions {
    if (!endsOnDone) return given
    return KeyboardActions(
        onDone = {
            given.onDone?.invoke(this)
            letGo()
        },
        onGo = given.onGo,
        onNext = given.onNext,
        onPrevious = given.onPrevious,
        onSearch = given.onSearch,
        onSend = given.onSend,
    )
}

/**
 * A press anywhere in this (the editor) outside the field holding the keyboard ends its typing, as
 * [watch] tells; the press goes on to what is under it.
 */
fun Modifier.endsTypingOnPressOutside(watch: TypingWatch, focusManager: FocusManager): Modifier =
    onGloballyPositioned { watch.watched = it }.pointerInput(watch, focusManager) {
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
            val here = watch.watched?.takeIf { it.isAttached } ?: return@awaitEachGesture
            if (watch.pressEnds(here.localToWindow(down.position))) focusManager.clearFocus()
        }
    }

/**
 * A number typed into a field, read as the fields read one: spaces round it and an angle's degree
 * sign dropped, a comma taken for the decimal point; none for anything else ("--", "", "1.2.3") or
 * a number that isn't finite.
 */
fun typedNumber(text: String): Float? =
    text.trim().removeSuffix("°").trim().replace(',', '.').toFloatOrNull()?.takeIf { it.isFinite() }

/**
 * A number field's typing ended holding [typed] while the app holds [held] (its value as the field
 * shows it): a number ([typedNumber]) other than what the field opened with goes to [set]. What the
 * field shows then: [held], so text that is no number ("--") gives way to the last value, and a
 * number taken shows as the app took it (held to its range, in its own form) once its value comes
 * back changed.
 */
fun endNumberTyping(typed: String, held: String, set: (Float) -> Unit): String {
    if (typed != held) typedNumber(typed)?.let(set)
    return held
}

/** A [FieldOpening] that ends two frames after it began, if nothing ended it before. */
@Composable
fun rememberFieldOpening(): FieldOpening {
    val o = remember { FieldOpening() }
    LaunchedEffect(o.opened) {
        if (o.opening) {
            withFrameNanos {}
            withFrameNanos {}
            o.over()
        }
    }
    return o
}

/**
 * A slider's value that types, as every inspector slider's does: [label] (showing [text]) until a
 * tap, then a field holding [text] all chosen with a number keyboard, in [style]; what was typed
 * goes to [onTyped] when typing ends ([KeptTyping]): Done, a press outside the field, the field
 * losing the keyboard.
 */
@Composable
fun TypedValue(text: String, style: TextStyle, onTyped: (String) -> Unit, modifier: Modifier = Modifier, label: @Composable () -> Unit) {
    var typing by remember { mutableStateOf(false) }
    if (!typing) {
        Box(modifier.clickable(interactionSource = null, indication = null) { typing = true }, contentAlignment = Alignment.CenterEnd) { label() }
        return
    }
    val focus = remember { FocusRequester() }
    val focusManager = LocalFocusManager.current
    var field by remember { mutableStateOf(editingStart(text, chooseAll = true)) }
    // a press outside ends it, as it ends the rename fields (it kept the keyboard and what was typed)
    val watch = LocalTypingWatch.current
    val kept = remember(watch) { KeptTyping(watch) }
    DisposableEffect(kept) { onDispose { kept.gone() } }
    Box(modifier, contentAlignment = Alignment.CenterEnd) {
        BasicTextField(
            value = field,
            onValueChange = { field = it },
            modifier = Modifier.fillMaxWidth().onGloballyPositioned { kept.area = it.boundsInWindow() }.focusRequester(focus).onFocusChanged {
                if (kept.focus(it.isFocused)) {
                    typing = false
                    onTyped(field.text)
                }
            },
            singleLine = true,
            textStyle = style,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal, imeAction = ImeAction.Done),
            keyboardActions = KeyboardActions(onDone = { focusManager.clearFocus() }),
            cursorBrush = SolidColor(style.color),
        )
    }
    LaunchedEffect(Unit) { focus.requestFocus() }
}

/**
 * A [BasicTextField] over a plain string that opens for typing as [openedForTyping] says: one line
 * all chosen whenever it gets the keyboard, a tap's caret dropped (the plain string form put the
 * caret before the first character or where the tap landed, so a name was typed in front of or
 * into); many lines with the caret at the end. Once open, a tap puts the caret where it lands;
 * text the caller changes keeps the caret where it was, within the new text.
 *
 * With [onEnd], a one-line field's typing is kept there when it ends ([KeptTyping]): it ends on
 * the keyboard's Done and on a press outside the field, as the system's fields do.
 */
@Composable
fun EndCaretField(
    value: String,
    onValueChange: (String) -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    readOnly: Boolean = false,
    textStyle: TextStyle = TextStyle.Default,
    keyboardOptions: KeyboardOptions = KeyboardOptions.Default,
    keyboardActions: KeyboardActions = KeyboardActions.Default,
    singleLine: Boolean = false,
    maxLines: Int = if (singleLine) 1 else Int.MAX_VALUE,
    minLines: Int = 1,
    visualTransformation: VisualTransformation = VisualTransformation.None,
    onTextLayout: (TextLayoutResult) -> Unit = {},
    interactionSource: MutableInteractionSource? = null,
    cursorBrush: Brush = SolidColor(Color.Black),
    onEnd: (() -> Unit)? = null,
    decorationBox: @Composable (innerTextField: @Composable () -> Unit) -> Unit = { it() },
) {
    var held by remember { mutableStateOf(editingStart(value)) }
    // the caller's text, with the caret and composing span the field last had (kept within it)
    val shown = held.copy(text = value)
    SideEffect {
        if (shown.selection != held.selection || shown.composition != held.composition) held = shown
    }
    var lastText by remember(value) { mutableStateOf(value) }
    val opening = rememberFieldOpening()
    // a typing kept when it ends: ended by Done and by a press outside the field
    val keeps = onEnd != null && singleLine
    val watch = LocalTypingWatch.current
    val kept = remember(watch) { KeptTyping(watch) }
    DisposableEffect(kept) { onDispose { kept.gone() } }
    val latestEnd by rememberUpdatedState(onEnd)
    val focusManager = LocalFocusManager.current
    val placed = if (keeps) Modifier.onGloballyPositioned { kept.area = it.boundsInWindow() } else Modifier
    BasicTextField(
        value = shown,
        onValueChange = { next ->
            val taken = opening.change(value, next)
            held = taken
            val changed = lastText != taken.text
            lastText = taken.text
            if (changed) onValueChange(taken.text)
        },
        modifier = modifier.then(placed).onFocusChanged {
            if (opening.focus(it.isFocused, chooses = singleLine)) held = openedForTyping(held.copy(text = value), singleLine)
            if (keeps && kept.focus(it.isFocused)) latestEnd?.invoke()
        },
        enabled = enabled,
        readOnly = readOnly,
        textStyle = textStyle,
        keyboardOptions = keyboardOptions,
        keyboardActions = doneEnds(keyboardActions, keeps) { focusManager.clearFocus() },
        singleLine = singleLine,
        maxLines = maxLines,
        minLines = minLines,
        visualTransformation = visualTransformation,
        onTextLayout = onTextLayout,
        interactionSource = interactionSource,
        cursorBrush = cursorBrush,
        decorationBox = decorationBox,
    )
}
