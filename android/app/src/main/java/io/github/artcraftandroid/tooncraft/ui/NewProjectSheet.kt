package io.github.artcraftandroid.tooncraft.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.drag
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import io.github.artcraftandroid.tooncraft.canvas.CanvasViewModel
import io.github.artcraftandroid.tooncraft.core.ProjectConfig
import io.github.artcraftandroid.tooncraft.core.checkedProjectConfig
import io.github.artcraftandroid.tooncraft.core.configLabels
import io.github.artcraftandroid.tooncraft.core.defaultProjectConfig
import io.github.artcraftandroid.tooncraft.core.fpsAt
import io.github.artcraftandroid.tooncraft.core.fpsSlider
import io.github.artcraftandroid.tooncraft.core.numberFromText
import io.github.artcraftandroid.tooncraft.core.projectPresets
import io.github.artcraftandroid.tooncraft.core.SliderDrag
import io.github.artcraftandroid.tooncraft.core.sheetFrame
import io.github.artcraftandroid.tooncraft.core.sliderDrag

/** A field of the sheet: its outline, its caption, and the value typed in it. */
@Composable
private fun SheetField(
    x: Float,
    y: Float,
    w: Float,
    caption: String,
    value: TextFieldValue,
    numbers: Boolean,
    onFocus: (Boolean) -> Unit = {},
    onChange: (TextFieldValue) -> Unit,
) {
    val k = Look.projects
    val z = Projects.sizes
    // a tap anywhere in the outline types in the field (not only on the text there); either way it
    // opens all chosen, so what is typed replaces it
    val focus = remember { FocusRequester() }
    val opening = rememberFieldOpening()
    Box(
        Modifier.offset(x.dp, y.dp).size(w.dp, z.fieldHeight.dp).border(1.dp, rgb(k.fieldBorder), RoundedCornerShape(z.fieldRadius.dp))
            .clickable(interactionSource = remember { MutableInteractionSource() }, indication = null) { focus.requestFocus() },
    )
    TextAt(x + z.fieldTextX, y + z.captionMid, caption, z.captionSize, rgb(k.caption), width = w - 2 * z.fieldTextX)
    Box(Modifier.offset((x + z.fieldTextX).dp, (y + z.valueMid - 14f).dp).size((w - 2 * z.fieldTextX).dp, 28.dp), contentAlignment = Alignment.CenterStart) {
        BasicTextField(
            value,
            onValueChange = { onChange(opening.change(value.text, it)) },
            singleLine = true,
            textStyle = TextStyle(color = rgb(k.value), fontSize = units(z.valueSize), fontFamily = Look.family),
            cursorBrush = SolidColor(rgb(Look.theme.accent1)),
            keyboardOptions = if (numbers) KeyboardOptions(keyboardType = KeyboardType.Number) else KeyboardOptions.Default,
            modifier = Modifier.fillMaxWidth().focusRequester(focus).onFocusChanged {
                if (opening.focus(it.isFocused)) onChange(openedForTyping(value, singleLine = true))
                onFocus(it.isFocused)
            },
        )
    }
}

/**
 * The New Project sheet over the dimmed projects screen: the name, the size, the rate (slider and
 * number), the workflow, the presets and the recent sizes, Cancel and Create. Create makes the
 * project in the library and opens it in the editor.
 */
@Composable
fun NewProjectSheet(vm: CanvasViewModel, w: Float, h: Float, onClose: () -> Unit) {
    val recent = remember { vm.library.recentConfigs() }
    ConfigSheet(w, h, "New Project", defaultProjectConfig(), recent, onClose) { vm.create(it) }
}

/**
 * The New Project sheet's form (the New Animation Clip sheet too), titled [title], starting at
 * [start], with [recent] sizes beside the presets; Create hands [onCreate] the values checked.
 */
@Composable
fun ConfigSheet(
    w: Float,
    h: Float,
    title: String,
    start: ProjectConfig,
    recent: List<ProjectConfig>,
    onClose: () -> Unit,
    onCreate: (ProjectConfig) -> Unit,
) {
    val k = Look.projects
    val z = Projects.sizes
    val d = remember { start }
    var name by remember { mutableStateOf(TextFieldValue(d.name)) }
    var width by remember { mutableStateOf(TextFieldValue(d.width.toString())) }
    var height by remember { mutableStateOf(TextFieldValue(d.height.toString())) }
    var fps by remember { mutableStateOf(d.fps) }
    var fpsText by remember { mutableStateOf(TextFieldValue(d.fps.toString())) }
    var keyframing by remember { mutableStateOf(d.keyframing) }
    var dragging by remember { mutableStateOf(false) }
    fun take(c: ProjectConfig) {
        width = TextFieldValue(c.width.toString())
        height = TextFieldValue(c.height.toString())
        fps = c.fps
        fpsText = TextFieldValue(c.fps.toString())
        keyframing = c.keyframing
    }

    // the screen dims; taps on it go nowhere
    Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = k.dim)).blockTouches())
    // where it lies (the core's): raised over the keyboard while it shows, Create in sight; on a
    // short screen shorter, its rows scrolling under its buttons; on a narrow one filling it
    val keyboard = WindowInsets.ime.getBottom(LocalDensity.current) / LocalDensity.current.density
    val frame = sheetFrame(w, h, keyboard)
    val left = frame.left
    val sheetTop = frame.top
    val shape = RoundedCornerShape(frame.radius.dp)
    Box(
        Modifier.offset(left.dp, sheetTop.dp).size(frame.width.dp, frame.height.dp)
            .shadow(if (frame.radius > 0f) 24.dp else 0.dp, shape)
            .background(rgb(k.sheet), shape)
            .blockTouches(),
    )
    val innerW = frame.inner
    val half = (innerW - z.fieldGap) / 2f
    val canScroll = frame.scrollMost > 0f
    // the rows (the title to the presets), shown down to the buttons' backing and scrolled there;
    // placed from the sheet's top left
    val rows = rememberScrollState()
    Box(Modifier.offset(left.dp, sheetTop.dp).size(frame.width.dp, frame.rowsBottom.dp).clipToBounds().verticalScroll(rows)) {
        Box(Modifier.size(frame.width.dp, frame.rowsHeight.dp)) {
            val x0 = z.sheetPad
            val top = 0f
            TextAt(x0 + 1.5f, top + z.sheetTitleMid, title, z.sheetTitleSize, rgb(k.title), FontWeight.SemiBold, width = innerW)

            SheetField(x0, top + z.nameTop, innerW, "Name", name, numbers = false) { name = it }
            SheetField(x0, top + z.sizeTop, half, "Width", width, numbers = true, onFocus = { focused ->
                if (!focused) width = TextFieldValue(numberFromText(width.text, 1u, 4096u, d.width).toString())
            }) { width = it }
            SheetField(x0 + half + z.fieldGap, top + z.sizeTop, half, "Height", height, numbers = true, onFocus = { focused ->
                if (!focused) height = TextFieldValue(numberFromText(height.text, 1u, 4096u, d.height).toString())
            }) { height = it }

            // FPS: its label, its number (typed or dragged), the slider
            TextAt(x0 + 1f, top + z.fpsMid, "FPS", z.captionSize, rgb(k.caption))
            val fpsOpening = rememberFieldOpening()
            Box(Modifier.offset((frame.width - z.sheetPad - 80f).dp, (top + z.fpsValueMid - 10f).dp).size(80.dp, 20.dp), contentAlignment = Alignment.CenterEnd) {
                BasicTextField(
                    fpsText,
                    onValueChange = { fpsText = fpsOpening.change(fpsText.text, it) },
                    singleLine = true,
                    textStyle = TextStyle(color = rgb(k.value), fontSize = units(z.captionSize), fontFamily = Look.family, textAlign = TextAlign.End),
                    cursorBrush = SolidColor(rgb(Look.theme.accent1)),
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                    modifier = Modifier.onFocusChanged {
                        // all chosen as it opens, wherever the tap lands (one left of the number
                        // once put the caret before it)
                        if (fpsOpening.focus(it.isFocused)) fpsText = openedForTyping(fpsText, singleLine = true)
                        if (!it.isFocused) {
                            fps = numberFromText(fpsText.text, 1u, 60u, fps)
                            fpsText = TextFieldValue(fps.toString())
                        }
                    },
                )
            }
            val trackLeft = x0 + 0.5f
            val trackW = innerW - 0.5f
            val setFps by rememberUpdatedState { t: Float ->
                fps = fpsAt(t)
                fpsText = TextFieldValue(fps.toString())
            }
            val scrolls by rememberUpdatedState(canScroll)
            At(trackLeft - 10f, top + z.fpsTrackY - 16f, trackW + 20f, 32f) {
                Canvas(
                    Modifier.fillMaxSize().pointerInput(Unit) {
                        val inset = 10f * density
                        fun at(x: Float) = ((x - inset) / (size.width - 2 * inset)).coerceIn(0f, 1f)
                        awaitEachGesture {
                            val down = awaitFirstDown()
                            if (!scrolls) {
                                // all the rows show: the knob jumps to the finger and follows it
                                dragging = true
                                setFps(at(down.position.x))
                                drag(down.id) {
                                    setFps(at(it.position.x))
                                    it.consume()
                                }
                                dragging = false
                                return@awaitEachGesture
                            }
                            // the rows scroll: a press waits for the way it goes (the core's rule): up or
                            // down is the rows' scroll (left to them, the rate kept); across, the knob
                            // follows the finger; let go before either, a tap: the knob goes there
                            var way = SliderDrag.UNDECIDED
                            try {
                                while (true) {
                                    val change = awaitPointerEvent().changes.firstOrNull { it.id == down.id } ?: break
                                    if (!change.pressed) {
                                        if (way == SliderDrag.UNDECIDED) setFps(at(down.position.x))
                                        break
                                    }
                                    if (way == SliderDrag.UNDECIDED) {
                                        val d = change.position - down.position
                                        way = sliderDrag(d.x / density, d.y / density, true)
                                        if (way == SliderDrag.SCROLL) break
                                    }
                                    if (way == SliderDrag.SLIDER) {
                                        dragging = true
                                        setFps(at(change.position.x))
                                        change.consume()
                                    }
                                }
                            } finally {
                                dragging = false
                            }
                        }
                    },
                ) {
                    val u = density
                    val inset = 10f * u
                    val y = size.height / 2f
                    val trackWidth = size.width - 2 * inset
                    val x = inset + trackWidth * fpsSlider(fps)
                    drawRoundRect(rgb(k.sliderTrack), topLeft = Offset(inset, y - 2 * u), size = Size(trackWidth, 4 * u), cornerRadius = CornerRadius(2 * u))
                    drawRoundRect(rgb(k.sliderFill), topLeft = Offset(inset, y - 2 * u), size = Size(x - inset, 4 * u), cornerRadius = CornerRadius(2 * u))
                    drawCircle(rgb(Look.theme.thumb), radius = (if (dragging) z.fpsThumbDragged else z.fpsThumb) / 2f * u, center = Offset(x, y))
                }
            }

            // the workflow
            TextAt(x0 + 1f, top + z.workflowMid, "Default Workflow", z.captionSize, rgb(k.caption))
            val segTop = top + z.segmentsTop
            Box(Modifier.offset(x0.dp, segTop.dp).size(innerW.dp, z.segmentsHeight.dp).background(rgb(k.segments), RoundedCornerShape(z.segmentRadius.dp)))
            listOf("Traditional", "Keyframing").forEachIndexed { i, label ->
                val partX = x0 + i * innerW / 2f
                val chosen = keyframing == (i == 1)
                At(partX, segTop, innerW / 2f, z.segmentsHeight) {
                    Box(Modifier.fillMaxSize().clickable { keyframing = i == 1 }, contentAlignment = Alignment.Center) {
                        if (chosen) {
                            Box(
                                Modifier.offset(0.dp, 0.dp).size((innerW / 2f - 2 * z.segmentInset).dp, (z.segmentsHeight - 2 * z.segmentInset).dp)
                                    .background(rgb(k.segmentSelected), RoundedCornerShape((z.segmentRadius - z.segmentInset).dp)),
                            )
                        }
                        Text(label, color = rgb(Look.theme.text), fontSize = units(z.segmentTextSize), fontFamily = Look.family, fontWeight = FontWeight.Medium, maxLines = 1)
                    }
                }
            }

            // the presets and the recent sizes
            for ((title, colLeft, configs) in listOf(Triple("Presets", x0, projectPresets()), Triple("Recent", x0 + half + z.fieldGap, recent))) {
                TextAt(colLeft + 1.5f, top + z.presetsMid, title, z.presetsSize, rgb(k.presetsTitle), FontWeight.SemiBold, width = half)
                configs.forEachIndexed { i, c ->
                    val chipTop = top + z.chipsTop + i * z.chipPitch
                    Box(
                        Modifier.offset(colLeft.dp, chipTop.dp).size(half.dp, z.chipHeight.dp)
                            .background(rgb(k.chip), RoundedCornerShape(z.chipRadius.dp)).clickable { take(c) },
                    )
                    val labels = configLabels(c)
                    TextAt(colLeft + z.chipTextX, chipTop + z.chipHeight / 2f, labels.getOrElse(0) { "" }, z.chipTextSize, rgb(k.chipText), width = half - z.chipDivider - z.chipTextX)
                    TextAt(colLeft + half - z.chipFpsRight, chipTop + z.chipHeight / 2f, labels.getOrElse(1) { "" }, z.chipTextSize, rgb(k.chipText), align = Alignment.CenterEnd, width = z.chipDivider)
                    Box(
                        Modifier.offset((colLeft + half - z.chipDivider - 1f).dp, (chipTop + 6f).dp).size(2.dp, (z.chipHeight - 12f).dp)
                            .background(rgb(k.chipDivider), RoundedCornerShape(1.dp)),
                    )
                }
            }

        }
    }

    // Cancel and Create, at the sheet's bottom over their backing
    val x0 = left + z.sheetPad
    val by = sheetTop + frame.buttonsTop
    At(x0, by, z.cancelWidth, z.buttonHeight) {
        Box(
            Modifier.fillMaxSize().background(rgb(k.cancel), RoundedCornerShape(z.cancelRadius.dp)).clickable(onClick = onClose),
            contentAlignment = Alignment.Center,
        ) { Text("Cancel", color = rgb(k.value), fontSize = units(z.cancelTextSize), fontFamily = Look.family) }
    }
    val createX = x0 + z.cancelWidth + z.buttonGap
    At(createX, by, x0 + innerW - createX, z.buttonHeight) {
        Box(
            Modifier.fillMaxSize().background(rgb(k.create), RoundedCornerShape(z.createRadius.dp)).clickable {
                val config = checkedProjectConfig(
                    ProjectConfig(
                        name.text,
                        numberFromText(width.text, 1u, 4096u, d.width),
                        numberFromText(height.text, 1u, 4096u, d.height),
                        numberFromText(fpsText.text, 1u, 60u, fps),
                        keyframing,
                    ),
                )
                onClose()
                onCreate(config)
            },
            contentAlignment = Alignment.Center,
        ) { Text("Create", color = rgb(k.createText), fontSize = units(z.createTextSize), fontFamily = Look.family) }
    }
}
