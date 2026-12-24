package io.github.artcraftandroid.tooncraft.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.drag
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.PointerType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.unit.dp
import io.github.artcraftandroid.tooncraft.core.CardSizes
import io.github.artcraftandroid.tooncraft.core.cardSizes
import io.github.artcraftandroid.tooncraft.core.chevronPoints
import io.github.artcraftandroid.tooncraft.core.sliderKnobX
import io.github.artcraftandroid.tooncraft.core.SliderDrag
import io.github.artcraftandroid.tooncraft.core.SliderGrip
import io.github.artcraftandroid.tooncraft.core.sliderFollow
import io.github.artcraftandroid.tooncraft.core.sliderGrip
import io.github.artcraftandroid.tooncraft.core.sliderKnobSize
import io.github.artcraftandroid.tooncraft.core.sliderLift
import io.github.artcraftandroid.tooncraft.core.sliderDrag
import io.github.artcraftandroid.tooncraft.core.sliderPress
import io.github.artcraftandroid.tooncraft.core.sliderValueAt
import io.github.artcraftandroid.tooncraft.core.sliderValueHeld
import io.github.artcraftandroid.tooncraft.core.ValueUnit
import io.github.artcraftandroid.tooncraft.core.sliderTyped
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.font.FontWeight
import io.github.artcraftandroid.tooncraft.core.rowRoom

/** The Properties panel's cards' sizes, the core's. */
val cardMetrics: CardSizes by lazy { cardSizes() }

/** The height of the box a line of text is centred in. */
private const val LINE = 24f

/** A card at [x], [y], [w] × [h]: the card's ground, round corners, its [title] in its header (none when empty). */
@Composable
fun CardBack(x: Float, y: Float, w: Float, h: Float, title: String) {
    val t = Look.theme
    val k = cardMetrics
    Box(Modifier.offset(x.dp, y.dp).size(w.dp, h.dp).background(rgb(t.card), RoundedCornerShape(k.radius.dp)))
    if (title.isNotEmpty()) {
        At(x + k.titleX, y + k.titleMiddle - LINE / 2f, w - 2f * k.titleX, LINE) {
            Box(Modifier.fillMaxSize(), contentAlignment = Alignment.CenterStart) { Label(title, k.title, rgb(t.cardTitle), semibold = true) }
        }
    }
}

/** A row's label at the left of a card at [x], [w] wide, its middle [middle] down from [y], whole beside what the row holds at its right, [beside] wide. */
@Composable
fun RowLabel(x: Float, y: Float, w: Float, middle: Float, label: String, beside: Float) {
    val k = cardMetrics
    // (a slider's stays over its knob)
    val height = if (middle < k.middle) nameSizes.slider else 2f * middle
    At(x + k.pad, y + middle - LINE / 2f, (w - 2f * k.pad - beside).coerceAtLeast(0f), LINE) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.CenterStart) {
            FitName(label, k.label, rgb(Look.theme.cardTitle), FontWeight.Normal, height)
        }
    }
}

/** What the chevron at a row's end takes of its room. */
val chevronRoom: Float get() = cardMetrics.choiceValueRight - cardMetrics.pad

/** A text ending at [right] (its right edge), its middle at [middle]. */
@Composable
private fun RightText(right: Float, middle: Float, width: Float, text: String, size: Float, colour: Color) {
    At(right - width, middle - LINE / 2f, width, LINE) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.CenterEnd) {
            FitName(text, size, colour, FontWeight.Normal, 2f * cardMetrics.middle, TextAlign.End)
        }
    }
}

/** How far in from the row's right padding a slider's value field reaches. */
private const val VALUE_FIELD = 132f

/**
 * A slider's value [text] ending at [right] round [middle]; a tap on it opens the keyboard on it,
 * all of it chosen, and the number typed goes to [onTyped] when Done is pressed or the field loses
 * the keyboard.
 */
@Composable
private fun ValueField(right: Float, middle: Float, text: String, size: Float, colour: Color, onTyped: (String) -> Unit) {
    var typing by remember { mutableStateOf(false) }
    At(right - VALUE_FIELD, middle - LINE / 2f, VALUE_FIELD, LINE) {
        if (!typing) {
            Box(
                Modifier.fillMaxSize().clickable(interactionSource = null, indication = null) { typing = true },
                contentAlignment = Alignment.CenterEnd,
            ) { Label(text, size, colour) }
            return@At
        }
        val focus = remember { FocusRequester() }
        val focusManager = LocalFocusManager.current
        var field by remember { mutableStateOf(TextFieldValue(text, TextRange(0, text.length))) }
        var had by remember { mutableStateOf(false) }
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.CenterEnd) {
            BasicTextField(
                field,
                { field = it },
                Modifier.fillMaxWidth().focusRequester(focus).onFocusChanged {
                    if (it.isFocused) {
                        had = true
                    } else if (had) {
                        had = false
                        typing = false
                        onTyped(field.text)
                    }
                },
                singleLine = true,
                textStyle = TextStyle(color = colour, fontSize = units(size), fontFamily = Look.family, textAlign = TextAlign.End),
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal, imeAction = ImeAction.Done),
                keyboardActions = KeyboardActions(onDone = { focusManager.clearFocus() }),
                cursorBrush = SolidColor(colour),
            )
        }
        LaunchedEffect(Unit) { focus.requestFocus() }
    }
}

/**
 * A slider row of a card at [x], [y], [w] wide: [label] and the value's [text] over the track, the
 * knob at [value] (0..1), the track filled from [from] (0..1) to it; a touch or drag gives [onValue]
 * where it set it. A press on the knob takes it at once; one elsewhere goes as the core's
 * `sliderDrag` says: across moves the knob (jumping to the finger), up or down scrolls the window
 * round it (when it has more than it shows), a tap sets it there. With a [unit], a tap on the value
 * types into it: the number kept (Done or the keyboard let go) is read by the core in [unit] over
 * [min] … [max] and given to [onValue] as where it puts the slider.
 */
@Composable
fun SliderRow(
    x: Float,
    y: Float,
    w: Float,
    label: String,
    text: String,
    value: Float,
    from: Float = 0f,
    unit: ValueUnit? = null,
    min: Float = 0f,
    max: Float = 1f,
    onValue: (Float) -> Unit,
) {
    val t = Look.theme
    val k = cardMetrics
    val change by rememberUpdatedState(onValue)
    val now by rememberUpdatedState(value)
    val panel by rememberUpdatedState(LocalPanelScroll.current)
    // the knob grows while a press holds it and shrinks back after (frames kept coming meanwhile)
    var knobHeld by remember { mutableStateOf(false) }
    var knobSince by remember { mutableDoubleStateOf(Double.NEGATIVE_INFINITY) }
    var knobClock by remember { mutableDoubleStateOf(nowSeconds()) }
    LaunchedEffect(knobHeld, knobSince) {
        if (knobSince.isFinite()) {
            do {
                withFrameNanos { knobClock = it / 1e9 }
            } while (knobClock - knobSince < k.sliderKnobSeconds)
        }
    }
    RowLabel(x, y, w, k.sliderLabelMiddle, label, labelWidth(text, k.sliderValue))
    if (unit == null) {
        RightText(x + w - k.pad, y + k.sliderValueMiddle, w * 0.4f, text, k.sliderValue, rgb(t.cardTitle))
    } else {
        ValueField(x + w - k.pad, y + k.sliderValueMiddle, text, k.sliderValue, rgb(t.cardTitle)) { typed ->
            sliderTyped(unit, min, max, typed)?.let { change(it) }
        }
    }
    // the touch area: the card's width and 24 round the track's middle (grown with the knob's reach
    // on a screen where small targets grow, within the row)
    val growth by rememberUpdatedState(LocalTouchGrowth.current)
    val touch = (24f * growth).coerceAtMost(2f * (k.sliderRow - k.sliderTrackMiddle))
    At(x, y + k.sliderTrackMiddle - touch / 2f, w, touch) {
        Canvas(
            Modifier.fillMaxSize().pointerInput(w) {
                // a press holding the knob: the core's grip follows the finger (finer up or down from
                // the track); let go, the value of the lift's last moment dropped
                fun take(start: Float, at: Double) {
                    knobHeld = true
                    knobSince = at
                    change(start)
                }
                fun letGo(grip: SliderGrip, released: Boolean, pen: Boolean) {
                    val at = nowSeconds()
                    if (released) {
                        val kept = sliderLift(grip, at, pen)
                        if (kept != grip.t) change(kept)
                    }
                    knobHeld = false
                    knobSince = at
                }
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false)
                    val pen = down.type == PointerType.Stylus
                    val u = density
                    val middle = size.height / u / 2f
                    val held = sliderPress(w, now, down.position.x / u, down.position.y / u - middle, growth)
                    down.consume()
                    if (held != null) {
                        val start = sliderValueHeld(w, down.position.x / u, held)
                        var grip = sliderGrip(start, held, nowSeconds())
                        take(start, nowSeconds())
                        val released = drag(down.id) {
                            grip = sliderFollow(grip, w, it.position.x / u, it.position.y / u - middle, nowSeconds())
                            change(grip.t)
                            it.consume()
                        }
                        letGo(grip, released, pen)
                        return@awaitEachGesture
                    }
                    // away from the knob: the way the drag goes decides (every change taken here,
                    // so the window only scrolls when this says)
                    var way = SliderDrag.UNDECIDED
                    var grip: SliderGrip? = null
                    while (true) {
                        val event = awaitPointerEvent()
                        val c = event.changes.firstOrNull { it.id == down.id } ?: break
                        if (!c.pressed) {
                            if (way == SliderDrag.UNDECIDED) change(sliderValueAt(w, c.position.x / u))
                            grip?.let { letGo(it, true, pen) }
                            c.consume()
                            break
                        }
                        if (way == SliderDrag.UNDECIDED) {
                            way = sliderDrag((c.position.x - down.position.x) / u, (c.position.y - down.position.y) / u, panel?.canScroll == true)
                        }
                        when (way) {
                            // the knob jumps to the finger, then the grip follows it
                            SliderDrag.SLIDER -> {
                                val g = grip
                                if (g == null) {
                                    val start = sliderValueAt(w, c.position.x / u)
                                    grip = sliderGrip(start, 0f, nowSeconds())
                                    take(start, nowSeconds())
                                } else {
                                    val next = sliderFollow(g, w, c.position.x / u, c.position.y / u - middle, nowSeconds())
                                    grip = next
                                    change(next.t)
                                }
                            }
                            // the finger's own move (the row moves with what it scrolls: the change
                            // from the last event, both measured where the row is now)
                            SliderDrag.SCROLL -> panel?.scroll?.invoke(-(c.position.y - c.previousPosition.y) / u)
                            SliderDrag.UNDECIDED -> {}
                        }
                        c.consume()
                    }
                }
            },
        ) {
            val u = density
            val cy = size.height / 2
            val half = k.sliderTrack / 2f * u
            val left = k.pad * u
            val right = size.width - k.pad * u
            val knob = sliderKnobX(w, value) * u
            val start = if (from <= 0f) left else sliderKnobX(w, from) * u
            val diameter = sliderKnobSize(knobHeld, knobSince, knobClock)
            drawRoundRect(rgb(t.cardTrack), Offset(left, cy - half), Size(right - left, 2 * half), CornerRadius(half))
            drawRoundRect(rgb(t.sliderFill), Offset(minOf(start, knob), cy - half), Size(kotlin.math.abs(knob - start), 2 * half), CornerRadius(half))
            drawCircle(rgb(t.sliderFill), diameter / 2f * u, Offset(knob, cy))
        }
    }
}

/** The chevron after a list's value on a card whose right edge is [right], at [middle]. */
@Composable
fun Chevron(right: Float, middle: Float) {
    val k = cardMetrics
    val p = chevronPoints(right, middle)
    val x0 = p[0] - k.chevronLine
    val y0 = p[1] - k.chevronLine
    At(x0, y0, p[2] - p[0] + 2f * k.chevronLine, p[5] - p[1] + 2f * k.chevronLine) {
        Canvas(Modifier.fillMaxSize()) {
            val u = density
            val path = Path().apply {
                moveTo((p[0] - x0) * u, (p[1] - y0) * u)
                lineTo((p[2] - x0) * u, (p[3] - y0) * u)
                lineTo((p[4] - x0) * u, (p[5] - y0) * u)
            }
            drawPath(path, rgb(Look.theme.cardGlyph), style = Stroke(k.chevronLine * u, cap = StrokeCap.Round, join = StrokeJoin.Round))
        }
    }
}

/** A list's row of a card at [x], [y], [w] wide: [label], the [value] and the chevron; [onTap] opens the list. */
@Composable
fun ChoiceRow(x: Float, y: Float, w: Float, label: String, value: String, onTap: (() -> Unit)? = null) {
    val k = cardMetrics
    if (onTap != null) Box(Modifier.offset(x.dp, y.dp).size(w.dp, k.row.dp).clickable(onClick = onTap))
    val inner = w - k.pad - k.choiceValueRight
    val wide = labelWidth(value, k.choiceValue)
    val room = rowRoom(inner, labelWidth(label, k.label), wide)
    RowLabel(x, y, w, k.middle, label, w - 2f * k.pad - room.label)
    // (the value's box is wider than it, ending at the same place)
    val box = if (room.value >= wide) maxOf(w * 0.6f, wide + 1f) else room.value
    RightText(x + w - k.choiceValueRight, y + k.middle, box, value, k.choiceValue, rgb(Look.theme.foreground))
    Chevron(x + w, y + k.middle)
}

/** A row of a card at [x], [y], [w] wide that opens a page: [label] and the list's chevron, its ground lit while pressed. */
@Composable
fun PickerRow(x: Float, y: Float, w: Float, label: String, onTap: () -> Unit) {
    val k = cardMetrics
    val source = remember { androidx.compose.foundation.interaction.MutableInteractionSource() }
    val pressed by source.collectIsPressedAsState()
    Box(
        Modifier.offset(x.dp, y.dp).size(w.dp, k.pickerRow.dp)
            .background(if (pressed) rgb(Look.theme.foreground).copy(alpha = k.pickerPressedAlpha) else Color.Transparent)
            .clickable(interactionSource = source, indication = null, onClick = onTap),
    )
    RowLabel(x, y, w, k.pickerRowMiddle, label, chevronRoom)
    Chevron(x + w, y + k.pickerRowMiddle)
}

/** The app's switch in a row of a card at [x], [y], [w] wide: off grey, on the accent, a white knob. */
@Composable
fun CardSwitch(x: Float, y: Float, w: Float, on: Boolean, onTap: () -> Unit) {
    val k = cardMetrics
    At(x + w - k.pad - k.switchWidth, y + k.middle - k.switchHeight / 2f, k.switchWidth, k.switchHeight) {
        Canvas(Modifier.fillMaxSize().clickable(onClick = onTap)) {
            val u = density
            val round = k.switchHeight / 2f * u
            drawRoundRect(if (on) rgb(Look.theme.accent1) else rgb(Look.theme.toggleOff), cornerRadius = CornerRadius(round))
            drawCircle(Color.White, round - 2f * u, Offset(if (on) size.width - round else round, size.height / 2))
        }
    }
}

/** A row of a card at [x], [y], [w] wide with its [label] and the app's switch. */
@Composable
fun ToggleRow(x: Float, y: Float, w: Float, label: String, on: Boolean, onTap: () -> Unit) {
    RowLabel(x, y, w, cardMetrics.middle, label, cardMetrics.switchWidth)
    CardSwitch(x, y, w, on, onTap)
}
