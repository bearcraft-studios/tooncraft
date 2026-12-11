package io.github.artcraftandroid.tooncraft.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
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
 * A slider's value that types, as every inspector slider's does: [label] (showing [text]) until a
 * tap, then a field holding [text] all chosen with a number keyboard, in [style]; what was typed
 * goes to [onTyped] when Done is pressed or the field loses the keyboard.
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
    var had by remember { mutableStateOf(false) }
    Box(modifier, contentAlignment = Alignment.CenterEnd) {
        BasicTextField(
            value = field,
            onValueChange = { field = it },
            modifier = Modifier.fillMaxWidth().focusRequester(focus).onFocusChanged {
                if (it.isFocused) {
                    had = true
                } else if (had) {
                    had = false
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
 * A [BasicTextField] over a plain string whose caret starts at the end of the text (the plain
 * string form starts it before the first character, so a name opened for renaming was typed in
 * front of). A tap in the field still puts the caret where it lands; text the caller changes keeps
 * the caret where it was, within the new text.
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
    decorationBox: @Composable (innerTextField: @Composable () -> Unit) -> Unit = { it() },
) {
    var held by remember { mutableStateOf(editingStart(value)) }
    // the caller's text, with the caret and composing span the field last had (kept within it)
    val shown = held.copy(text = value)
    SideEffect {
        if (shown.selection != held.selection || shown.composition != held.composition) held = shown
    }
    var lastText by remember(value) { mutableStateOf(value) }
    BasicTextField(
        value = shown,
        onValueChange = { next ->
            held = next
            val changed = lastText != next.text
            lastText = next.text
            if (changed) onValueChange(next.text)
        },
        modifier = modifier,
        enabled = enabled,
        readOnly = readOnly,
        textStyle = textStyle,
        keyboardOptions = keyboardOptions,
        keyboardActions = keyboardActions,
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
