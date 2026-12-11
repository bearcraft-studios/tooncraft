package io.github.artcraftandroid.tooncraft.ui

import android.content.Context
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.wrapContentSize
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.core.content.FileProvider
import io.github.artcraftandroid.tooncraft.canvas.CanvasViewModel
import androidx.compose.runtime.DisposableEffect
import io.github.artcraftandroid.tooncraft.core.ColourKind
import io.github.artcraftandroid.tooncraft.core.colourSizesFor
import io.github.artcraftandroid.tooncraft.core.colourOpacityTop
import io.github.artcraftandroid.tooncraft.core.colourValuesAt
import io.github.artcraftandroid.tooncraft.core.colourPopoverFit
import io.github.artcraftandroid.tooncraft.core.colourPopoverSide
import io.github.artcraftandroid.tooncraft.core.ColourPickerView
import io.github.artcraftandroid.tooncraft.core.ColourState
import io.github.artcraftandroid.tooncraft.core.ColourTab
import io.github.artcraftandroid.tooncraft.core.Icon
import io.github.artcraftandroid.tooncraft.core.PaletteAction
import io.github.artcraftandroid.tooncraft.core.PaletteView
import io.github.artcraftandroid.tooncraft.core.Phase
import io.github.artcraftandroid.tooncraft.core.Session
import io.github.artcraftandroid.tooncraft.core.ValueSlider
import io.github.artcraftandroid.tooncraft.core.colourTabIcon
import io.github.artcraftandroid.tooncraft.core.colourTabLabel
import io.github.artcraftandroid.tooncraft.core.colourTabs
import io.github.artcraftandroid.tooncraft.core.hsvRgb
import io.github.artcraftandroid.tooncraft.core.paletteActionIcon
import io.github.artcraftandroid.tooncraft.core.paletteActionLabel
import io.github.artcraftandroid.tooncraft.core.trackKnobX
import io.github.artcraftandroid.tooncraft.core.trackPosition
import java.io.File
import kotlinx.coroutines.launch

/** The colour picker's sizes, read once from the core: as a popover and as a floating panel (its colours are the theme's). */
private object ColourLook {
    val popover = colourSizesFor(false)
    val floating = colourSizesFor(true)
}

/** The sizes the picker is laid out by now. */
private val LocalColourSizes = staticCompositionLocalOf { ColourLook.popover }

/**
 * A press on the card's top near its middle (the core says where) drags the card off its button
 * to float as a panel, or moves it once it floats. [at] gives the card's top left on the screen
 * (units) as last laid out and [scale] how large it is drawn; [w] × [h] the screen.
 */
private fun Modifier.panelDrag(s: Session, vm: CanvasViewModel, w: Float, h: Float, at: () -> Offset, scale: () -> Float): Modifier =
    pointerInput(w, h) {
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
            val card = at()
            fun screen(o: Offset): Offset {
                val c = at()
                val k = scale()
                return Offset(c.x + o.x / density * k, c.y + o.y / density * k)
            }
            val p0 = screen(down.position)
            if (!s.colourPanelPress(Phase.DOWN, p0.x, p0.y, card.x, card.y, w, h)) return@awaitEachGesture
            while (true) {
                val change = awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.id == down.id }
                if (change == null) {
                    s.colourPanelPress(Phase.CANCEL, p0.x, p0.y, card.x, card.y, w, h)
                    vm.changed()
                    break
                }
                val p = screen(change.position)
                if (!change.pressed) {
                    s.colourPanelPress(Phase.UP, p.x, p.y, card.x, card.y, w, h)
                    vm.changed()
                    break
                }
                s.colourPanelPress(Phase.MOVE, p.x, p.y, card.x, card.y, w, h)
                if (change.position != change.previousPosition) change.consume()
                vm.changed()
            }
        }
    }

private const val COLUMNS = 10
private const val ROWS = 3

/** Reports a press's place in this box (interface units) as it goes down, moves and lifts. */
private fun Modifier.touches(onTouch: (Phase, Float, Float) -> Unit): Modifier = pointerInput(Unit) {
    fun send(phase: Phase, o: Offset) = onTouch(phase, o.x / density, o.y / density)
    awaitEachGesture {
        val down = awaitFirstDown()
        send(Phase.DOWN, down.position)
        while (true) {
            val change = awaitPointerEvent().changes.firstOrNull { it.id == down.id }
            if (change == null) {
                send(Phase.CANCEL, down.position)
                break
            }
            if (!change.pressed) {
                send(Phase.UP, change.position)
                break
            }
            send(Phase.MOVE, change.position)
            change.consume()
        }
    }
}

/** A knob: a disc of [fill] with a white ring, [radius] to its outer edge. */
private fun DrawScope.knob(at: Offset, radius: Float, fill: UInt) {
    val ring = ColourLook.popover.knobRing * density
    drawCircle(rgb(fill), radius * density, at)
    drawCircle(Color.White, radius * density - ring / 2f, at, style = Stroke(ring))
}

/** A track filling this scope, round ends, showing [stops] evenly along its length. */
private fun DrawScope.track(stops: List<UInt>) {
    val colours = stops.map { rgb(it) }
    val brush = if (colours.size > 1) Brush.horizontalGradient(colours) else SolidColor(colours.firstOrNull() ?: Color.Black)
    drawRoundRect(brush, cornerRadius = CornerRadius(size.height / 2f))
}

/**
 * The colour popover, 400 by 718, left of the right bar, its arrow pointing at the colour button
 * whose middle is ([anchorX], [anchorY]): the swatches, the page of the tab chosen (Classic,
 * Wheel, Values, Palettes), the recent colours and the current palette under the first pages, and
 * the tab bar; a palette's menu, a held slot's menu and the delete alert over it. Its top dragged
 * (the tools' colour's picker only), it floats as a panel of 300 by 400 where it was dragged, with
 * a close button and no arrow, the canvas round it taking presses. Sizes are the core's
 * (`colours`); what each touch does is the core's.
 */
@Composable
fun ColourPopover(s: Session, vm: CanvasViewModel, w: Float, h: Float, anchorX: Float, anchorY: Float, onClose: () -> Unit) {
    val t = Look.theme
    val state = remember(vm.version) { s.colourState() }
    val view = remember(vm.version) { s.colourPicker() }
    val floating = view.floating
    val z = if (floating) ColourLook.floating else ColourLook.popover
    val frame = if (floating) remember(vm.version, w, h) { s.colourPanelFrame(w, h) } else null
    val pw = z.popoverWidth
    val ph = z.popoverHeight
    // left of the button, or right of it when there's no room (left-handed)
    val side = colourPopoverSide(anchorX, w)
    val left = frame?.left ?: side.left
    // on a screen shorter than the card (a phone on its side) the card is drawn smaller, whole,
    // about its corner by the button (the arrow stays at the button)
    val fit = if (frame != null) 1f else colourPopoverFit(h)
    val pivotX = if (side.arrowRight && frame == null) left + pw else left
    val top = frame?.top ?: (anchorY - 15.5f).coerceIn(10f, (h - ph * fit - 10f).coerceAtLeast(10f))
    // where the card was last laid out on the screen, for the drag on its top
    var cardAt by remember { mutableStateOf(Offset.Zero) }
    val fitNow by rememberUpdatedState(fit)
    val density = LocalDensity.current.density
    // a point on the screen where it lies in the card's own (unscaled) places
    val inCard = { at: Offset -> Offset(pivotX + (at.x - pivotX) / fit, top + (at.y - top) / fit) }
    var menu by remember { mutableStateOf<Pair<UInt, Offset>?>(null) }
    var slotMenu by remember { mutableStateOf<Triple<UInt, UInt, Offset>?>(null) }
    var renaming by remember { mutableStateOf<UInt?>(null) }
    var confirmDelete by remember { mutableStateOf<UInt?>(null) }
    var message by remember { mutableStateOf<String?>(null) }
    val context = LocalContext.current
    val importer = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        for (uri in uris) {
            try {
                val bytes = context.contentResolver.openInputStream(uri)?.use { it.readBytes() } ?: error("no data")
                s.importPalette(bytes)
            } catch (e: Exception) {
                io.github.artcraftandroid.tooncraft.RunLog.failed("importing a palette", e)
                message = "The palette couldn't be imported: ${e.message}"
            }
        }
        vm.changed()
    }
    val onHold = { p: UInt, k: UInt, at: Offset -> slotMenu = Triple(p, k, at) }
    // a gradient stop's Delete menu (the stop, its handle's top)
    var stopMenu by remember { mutableStateOf<Pair<UInt, Offset>?>(null) }
    // the gradient's canvas gizmo shows while the popover is open; a press on it goes to it
    DisposableEffect(Unit) {
        s.setColourPickerOpen(true)
        vm.changed()
        onDispose {
            s.setColourPickerOpen(false)
            vm.changed()
        }
    }
    // floating, the canvas round the panel takes its presses, the gizmo's too (the core hands
    // them to it while the gradient tool stands in); a tap there on the selected middle handle
    // brings its Delete
    if (floating) LaunchedEffect(vm.version) {
        val i = s.takeGradientDelete() ?: return@LaunchedEffect
        gizmoHandleTop(s, i)?.let { stopMenu = i to inCard(it) }
    }
    if (!floating) Box(Modifier.fillMaxSize().colourGround(s, vm, onMenu = { i, at -> stopMenu = i to inCard(at) }, onClose = onClose))
    GradientGizmoLayer(s, vm)
    if (!floating) At(if (side.arrowRight) left + pw - 1f else left - 12f, anchorY - 13f, 13f, 26f) {
        Canvas(Modifier.fillMaxSize()) {
            drawPath(Path().apply {
                if (side.arrowRight) {
                    moveTo(0f, 0f)
                    lineTo(size.width, size.height / 2)
                    lineTo(0f, size.height)
                } else {
                    moveTo(size.width, 0f)
                    lineTo(0f, size.height / 2)
                    lineTo(size.width, size.height)
                }
                close()
            }, rgb(t.background3))
        }
    }
    CompositionLocalProvider(LocalColourSizes provides z) {
    Box(
        Modifier.fillMaxSize().graphicsLayer {
            scaleX = fit
            scaleY = fit
            transformOrigin = TransformOrigin(pivotX.dp.toPx() / size.width.coerceAtLeast(1f), top.dp.toPx() / size.height.coerceAtLeast(1f))
        },
    ) {
        // (its whole height even where the screen is shorter: drawn smaller, it fits); a press on
        // its top drags it off the button (the tools' colour's picker: the core says)
        Box(
            Modifier.offset(left.dp, top.dp).wrapContentSize(Alignment.TopStart, unbounded = true).size(pw.dp, ph.dp)
                .onGloballyPositioned { val r = it.positionInRoot(); cardAt = Offset(r.x / density, r.y / density) }
                .popoverCard().panelDrag(s, vm, w, h, { cardAt }, { fitNow }).blockTouches(),
        )
        // the grabber
        Box(Modifier.offset((left + z.grabberLeft).dp, (top + z.grabberTop).dp).size(z.grabberWidth.dp, z.grabberHeight.dp).background(rgb(Look.theme.outline), RoundedCornerShape(z.grabberRadius.dp)))
        // floating: the close button at the top right
        if (floating) {
            At(left + z.closeLeft - 4f, top + z.closeTop - 4f, z.closeSize + 8f, z.closeSize + 8f) {
                Canvas(Modifier.fillMaxSize().clickable(interactionSource = remember { MutableInteractionSource() }, indication = null) {
                    s.closeColourPanel()
                    vm.changed()
                    onClose()
                }) { drawIcon(Icon.CROSS, rgb(Look.theme.outline), rgb(Look.theme.background3)) }
            }
        }
        Swatches(s, vm, state, left, top)
        // a path layer's stroke or fill: the Solid / Linear / Radial buttons; a gradient's slider over
        // the page, which gives up room for it
        val fill = remember(vm.version) { s.colourFill() }
        if (fill != null) GradientKindButtons(s, vm, fill.kind, left + z.kindLeft, top + z.kindTop)
        val gradient = fill?.takeIf { it.kind != ColourKind.SOLID && view.tab != ColourTab.PALETTES }
        val shift = if (gradient != null) z.gradientShift else 0f
        if (gradient != null) GradientSlider(s, vm, gradient, left + z.left, top + z.top, z.width) { i, at -> stopMenu = i to at }
        // a colour that takes an alpha: the opacity slider under the page, which gives up its foot
        val opacity = remember(vm.version) { s.colourOpacity() }
        val cut = if (opacity != null) z.opacityRoom else 0f
        if (opacity != null) OpacitySlider(s, vm, opacity, left + z.left, top + colourOpacityTop(z.floating, view.tab))
        when (view.tab) {
            ColourTab.WHEEL -> {
                Wheel(s, vm, left, top, shift, cut)
                if (z.lists) {
                    Recent(s, vm, state, left, top)
                    CurrentPalette(s, vm, view, left, top, onHold)
                }
            }
            ColourTab.VALUES -> {
                Values(s, vm, view, left, top, shift, cut)
                if (z.lists) CurrentPalette(s, vm, view, left, top, onHold)
            }
            ColourTab.PALETTES -> Palettes(s, vm, left, top, renaming, { renaming = null }, { p, at -> menu = p to at }, onHold)
            else -> {
                Classic(s, vm, state, left, top, shift, cut)
                if (z.lists) {
                    Recent(s, vm, state, left, top)
                    CurrentPalette(s, vm, view, left, top, onHold)
                }
            }
        }
        TabBar(s, vm, view.tab, left, top, onClose)
        menu?.let { (palette, more) ->
            PaletteMenu(s, vm, palette, more, h, onClose = { menu = null }) { action ->
                menu = null
                when (action) {
                    PaletteAction.SET_AS_CURRENT -> s.selectPalette(palette)
                    PaletteAction.RENAME -> renaming = palette
                    PaletteAction.SHARE -> sharePalette(s, palette, context)
                    PaletteAction.IMPORT -> importer.launch(arrayOf("application/json", "application/octet-stream", "*/*"))
                    PaletteAction.DELETE -> confirmDelete = palette
                }
                vm.changed()
            }
        }
        stopMenu?.let { (stop, at) ->
            SlotMenu(w, at, onClose = { stopMenu = null }) {
                stopMenu = null
                s.deleteGradientStop(stop)
                vm.changed()
            }
        }
        slotMenu?.let { (palette, slot, at) ->
            SlotMenu(w, at, onClose = { slotMenu = null }) {
                slotMenu = null
                s.clearPaletteSlot(palette, slot)
                vm.changed()
            }
        }
    }
    }
    confirmDelete?.let { palette ->
        Alert(w, h, "Delete", s.deletePaletteMessage(palette), listOf("Cancel" to false, "Delete" to true)) { i ->
            confirmDelete = null
            if (i == 1) s.deletePalette(palette)
            vm.changed()
        }
    }
    message?.let { m ->
        Alert(w, h, "Import", m, listOf("OK" to false)) { message = null }
    }
}

/** The secondary swatch behind (a tap swaps them), the primary in front with a white ring. */
@Composable
private fun Swatches(s: Session, vm: CanvasViewModel, state: ColourState, left: Float, top: Float) {
    val z = LocalColourSizes.current
    val r = z.swatchRadius
    // a gradient's colours evenly spaced across the disc
    val back = remember(vm.version) { s.wellGradient(false) }
    val front = remember(vm.version) { s.wellGradient(true) }
    At(left + z.swatchX + z.swatchGap - r, top + z.swatchY - r, 2 * r, 2 * r) {
        Canvas(Modifier.fillMaxSize().clickable {
            s.swapColours()
            vm.changed()
        }) {
            if (back.isEmpty()) drawCircle(rgb(state.secondary)) else gradientWell(back, size.minDimension / 2f)
            drawCircle(rgb(Look.theme.swatchRing), style = Stroke(density))
        }
    }
    At(left + z.swatchX - r, top + z.swatchY - r, 2 * r, 2 * r) {
        Canvas(Modifier.fillMaxSize()) {
            if (front.isEmpty()) drawCircle(rgb(state.primary)) else gradientWell(front, size.minDimension / 2f)
            drawCircle(Color.White, size.minDimension / 2f - density, style = Stroke(2 * density))
        }
    }
}

/** Classic: the saturation and brightness square and the hue bar. */
@Composable
private fun Classic(s: Session, vm: CanvasViewModel, state: ColourState, left: Float, top: Float, shift: Float, cut: Float) {
    val z = LocalColourSizes.current
    val current by rememberUpdatedState(state)
    val squareHeight = z.squareHeight - shift - cut
    At(left + z.left, top + z.top + shift, z.width, squareHeight) {
        Canvas(Modifier.fillMaxSize().touches { _, x, y ->
            val sat = (x / z.width).coerceIn(0f, 1f)
            val v = 1f - (y / squareHeight).coerceIn(0f, 1f)
            s.setColourHsv(current.hue, sat, v)
            vm.changed()
        }) {
            val corner = CornerRadius(z.squareRadius * density)
            drawRoundRect(Brush.horizontalGradient(listOf(Color.White, rgb(hsvRgb(state.hue, 1f, 1f)))), cornerRadius = corner)
            drawRoundRect(Brush.verticalGradient(listOf(Color.Transparent, Color.Black)), cornerRadius = corner)
            val k = Offset(size.width * state.saturation, size.height * (1f - state.brightness))
            knob(k, z.knobRadius, state.primary)
        }
    }
    At(left + z.left, top + z.hueBarTop - cut, z.width, z.track) {
        Canvas(Modifier.fillMaxSize().touches { _, x, _ ->
            s.setColourHsv(trackPosition(x, z.width) * 360f, current.saturation, current.brightness)
            vm.changed()
        }) {
            track((0..6).map { hsvRgb(it * 60f, 1f, 1f) })
            val x = trackKnobX(state.hue / 360f, z.width) * density
            knob(Offset(x, size.height / 2f), z.knobRadius, hsvRgb(state.hue, 1f, 1f))
        }
    }
}

/** The recent colours: the title, the strip, the first ten (newest first; a gradient's colours corner to corner); a tap takes one. */
@Composable
private fun Recent(s: Session, vm: CanvasViewModel, state: ColourState, left: Float, top: Float) {
    val recent = state.recent
    val z = LocalColourSizes.current
    TextAt(left + z.left, top + z.recentMid, "Recent", z.titleSize, rgb(Look.theme.secondaryLabel))
    val shape = RoundedCornerShape(z.gridRadius.dp)
    Box(Modifier.offset((left + z.left).dp, (top + z.recentTop).dp).size(z.width.dp, z.recentHeight.dp).background(rgb(z.emptySlot), shape))
    recent.take(COLUMNS).forEachIndexed { i, colour ->
        val r = z.gridRadius.dp
        val cell = RoundedCornerShape(
            topStart = if (i == 0) r else 0.dp,
            bottomStart = if (i == 0) r else 0.dp,
            topEnd = if (i == COLUMNS - 1) r else 0.dp,
            bottomEnd = if (i == COLUMNS - 1) r else 0.dp,
        )
        val stops = state.recentStops.getOrNull(i).orEmpty()
        val ground = if (stops.isEmpty()) Modifier.background(rgb(colour), cell) else Modifier.clip(cell).drawBehind { gradientCell(stops, Offset.Zero, size) }
        Box(
            Modifier.offset((left + z.left + i * z.cell).dp, (top + z.recentTop).dp).size(z.cell.dp, z.recentHeight.dp)
                .then(ground).clickable {
                    s.tapRecentColour(i.toUInt())
                    vm.changed()
                },
        )
    }
}

/**
 * A palette's 10 × 3 grid at ([x], [y]): a tap picks a colour (or puts the colour in an empty
 * slot), a colour held opens its menu ([onHold] with the slot's top middle, in this grid's
 * parent's units), and a colour held and then dragged onto another slot moves there.
 */
@Composable
private fun PaletteGrid(s: Session, vm: CanvasViewModel, palette: UInt, view: PaletteView, x: Float, y: Float, onHold: (UInt, UInt, Offset) -> Unit) {
    val slots = view.slots
    val z = LocalColourSizes.current
    val cell = z.cell
    val current by rememberUpdatedState(slots)
    var dragged by remember { mutableStateOf<Pair<Int, Offset>?>(null) }
    fun slotAt(o: Offset): Int? {
        if (o.x < 0f || o.y < 0f) return null
        val col = (o.x / cell).toInt()
        val row = (o.y / cell).toInt()
        return if (col < COLUMNS && row < ROWS) row * COLUMNS + col else null
    }
    At(x, y, COLUMNS * cell, ROWS * cell) {
        Canvas(Modifier.fillMaxSize().pointerInput(palette) {
            awaitEachGesture {
                val down = awaitFirstDown()
                val slot = slotAt(Offset(down.position.x / density, down.position.y / density)) ?: return@awaitEachGesture
                val filled = current.getOrNull(slot) != null
                // lifted soon (a tap), moved soon (a scroll: nothing here), or held
                val quick = withTimeoutOrNull(viewConfiguration.longPressTimeoutMillis) {
                    var lifted = false
                    while (true) {
                        val c = awaitPointerEvent().changes.firstOrNull { it.id == down.id } ?: break
                        if (!c.pressed) {
                            lifted = true
                            break
                        }
                        if ((c.position - down.position).getDistance() > viewConfiguration.touchSlop) break
                    }
                    lifted
                }
                when (quick) {
                    true -> {
                        s.tapPaletteSlot(palette, slot.toUInt())
                        vm.changed()
                    }
                    false -> {}
                    null -> if (filled) {
                        // held: lifted where it went down opens its menu; moved drags the colour
                        var moved = false
                        while (true) {
                            val c = awaitPointerEvent().changes.firstOrNull { it.id == down.id } ?: break
                            val at = Offset(c.position.x / density, c.position.y / density)
                            if ((c.position - down.position).getDistance() > viewConfiguration.touchSlop) moved = true
                            if (moved) dragged = slot to at
                            if (!c.pressed) {
                                if (moved) {
                                    slotAt(at)?.let { to -> s.movePaletteSlot(palette, slot.toUInt(), to.toUInt()) }
                                    vm.changed()
                                } else {
                                    onHold(palette, slot.toUInt(), Offset(x + (slot % COLUMNS + 0.5f) * cell, y + slot / COLUMNS * cell))
                                }
                                break
                            }
                            c.consume()
                        }
                        dragged = null
                    }
                }
            }
        }) {
            val c = cell * density
            val r = CornerRadius(z.gridRadius * density)
            for (i in 0 until COLUMNS * ROWS) {
                val col = i % COLUMNS
                val row = i / COLUMNS
                val colour = rgb(slots.getOrNull(i) ?: z.emptySlot)
                val o = Offset(col * c, row * c)
                val corner = i == 0 || i == COLUMNS - 1 || i == COLUMNS * (ROWS - 1) || i == COLUMNS * ROWS - 1
                val stops = view.stops.getOrNull(i).orEmpty()
                if (stops.isNotEmpty()) {
                    // a gradient: its colours corner to corner, rounded with the grid's corner
                    val round = { k: Int -> if (i == k) r else CornerRadius.Zero }
                    gradientCell(stops, o, Size(c, c), listOf(round(0), round(COLUMNS - 1), round(COLUMNS * ROWS - 1), round(COLUMNS * (ROWS - 1))))
                } else if (corner) {
                    // rounded, then squared off on the sides away from the grid's corner
                    drawRoundRect(colour, o, Size(c, c), r)
                    drawRect(colour, Offset(if (col == 0) o.x + c / 2f else o.x, o.y), Size(c / 2f, c))
                    drawRect(colour, Offset(o.x, if (row == 0) o.y + c / 2f else o.y), Size(c, c / 2f))
                } else {
                    drawRect(colour, o, Size(c, c))
                }
            }
            dragged?.let { (from, at) ->
                slots.getOrNull(from)?.let { colour ->
                    drawRoundRect(rgb(colour), Offset(at.x * density - c / 2f, at.y * density - c / 2f), Size(c, c), r)
                }
            }
        }
    }
}

/** The current palette under the Classic, Wheel and Values pages: its name and slots. */
@Composable
private fun CurrentPalette(s: Session, vm: CanvasViewModel, view: ColourPickerView, left: Float, top: Float, onHold: (UInt, UInt, Offset) -> Unit) {
    val z = LocalColourSizes.current
    TextAt(left + z.left, top + z.paletteMid, view.palette.name, z.titleSize, rgb(Look.theme.secondaryLabel))
    PaletteGrid(s, vm, view.currentPalette, view.palette, left + z.left, top + z.paletteTop, onHold)
}

/** Wheel: the ring of hues round the triangle (white, the hue and black at its corners). */
@Composable
private fun Wheel(s: Session, vm: CanvasViewModel, left: Float, top: Float, shift: Float, cut: Float) {
    val z = LocalColourSizes.current
    val side = z.wheelSide - shift - cut
    val l = remember(vm.version, side) { s.wheelLayout(side) }
    At(left + z.wheelLeft + (shift + cut) / 2f, top + z.top + shift, side, side) {
        Canvas(Modifier.fillMaxSize().touches { phase, x, y ->
            s.wheelTouch(phase, x, y, side)
            vm.changed()
        }) {
            val d = density
            // the triangle, blended between its corners' colours
            val pts = floatArrayOf(l.hueCorner.x * d, l.hueCorner.y * d, l.whiteCorner.x * d, l.whiteCorner.y * d, l.blackCorner.x * d, l.blackCorner.y * d)
            val colours = intArrayOf(rgb(l.hueColour).toArgb(), Color.White.toArgb(), Color.Black.toArgb(), 0, 0, 0)
            drawIntoCanvas {
                it.nativeCanvas.drawVertices(
                    android.graphics.Canvas.VertexMode.TRIANGLES, pts.size, pts, 0, null, 0, colours, 0, null, 0, 0,
                    android.graphics.Paint().apply { isAntiAlias = true },
                )
            }
            // the triangle's knob, under the ring
            knob(Offset(l.triangleKnob.x * d, l.triangleKnob.y * d), l.triangleKnobRadius, l.colour)
            val hues = (0..12).map { rgb(hsvRgb(it * 30f, 1f, 1f)) }
            val centre = Offset(l.centre.x * d, l.centre.y * d)
            drawCircle(Brush.sweepGradient(hues, centre), (l.outer + l.inner) / 2f * d, centre, style = Stroke((l.outer - l.inner) * d))
            knob(Offset(l.ringKnob.x * d, l.ringKnob.y * d), l.ringKnobRadius, l.hueColour)
        }
    }
}

/**
 * Values: Red, Green and Blue, the hexadecimal field, then Hue, Saturation and Brightness; on the
 * floating panel the HSB | RGB switch, the group it picks, then the hexadecimal field.
 */
@Composable
private fun Values(s: Session, vm: CanvasViewModel, view: ColourPickerView, left: Float, top: Float, shift: Float, cut: Float) {
    val z = LocalColourSizes.current
    val sliders = remember(vm.version) { s.colourValuesShown() }
    // with the gradient slider (and the opacity slider), each part moved by its share of the room given up
    fun down(y: Float) = colourValuesAt(z.floating, shift > 0f, cut > 0f, y)
    if (z.floating) {
        Segmented(
            listOf("HSB", "RGB"), if (view.valuesRgb) 1 else 0,
            Modifier.offset((left + z.left).dp, (top + down(z.selectorTop)).dp).size(z.width.dp, z.selectorHeight.dp),
        ) { i ->
            s.setColourValuesRgb(i == 1)
            vm.changed()
        }
    }
    sliders.forEachIndexed { i, slider ->
        val mid = z.valueLabelMid.getOrNull(i) ?: return@forEachIndexed
        val trackTop = z.valueTrackTop.getOrNull(i) ?: return@forEachIndexed
        ValueRow(s, vm, slider, left, top, down(mid), down(trackTop))
    }
    // the hexadecimal field: a tap types in it; Return sets the colour, leaving it doesn't
    val fx = left + z.left
    val fy = top + down(z.hexTop)
    val shape = RoundedCornerShape(z.hexRadius.dp)
    Box(Modifier.offset(fx.dp, fy.dp).size(z.width.dp, z.hexHeight.dp).background(rgb(Look.theme.row), shape).border(1.dp, rgb(Look.theme.fieldBorder), shape))
    TextAt(fx + z.hexInset, fy + z.hexHeight / 2f, "Hexadecimal", z.valueTextSize, rgb(Look.theme.menuLabel))
    var editing by remember { mutableStateOf(false) }
    if (editing) {
        val focus = remember { FocusRequester() }
        var text by remember { mutableStateOf(view.hex) }
        var focused by remember { mutableStateOf(false) }
        Box(Modifier.offset((fx + z.width / 2f).dp, fy.dp).size((z.width / 2f - z.hexValueInset).dp, z.hexHeight.dp), contentAlignment = Alignment.CenterEnd) {
            EndCaretField(
                text,
                onValueChange = { text = it },
                singleLine = true,
                textStyle = TextStyle(color = rgb(Look.theme.text), fontSize = units(z.valueTextSize), fontFamily = Look.family, textAlign = TextAlign.End),
                cursorBrush = SolidColor(rgb(Look.theme.accent1)),
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                keyboardActions = KeyboardActions(onDone = {
                    s.setColourHex(text)
                    editing = false
                    vm.changed()
                }),
                modifier = Modifier.focusRequester(focus).onFocusChanged {
                    if (focused && !it.isFocused) editing = false
                    focused = it.isFocused
                },
            )
        }
        LaunchedEffect(Unit) { focus.requestFocus() }
    } else {
        TextAt(fx + z.width - z.hexValueInset, fy + z.hexHeight / 2f, view.hex, z.valueTextSize, rgb(Look.theme.text), align = Alignment.CenterEnd)
        Box(Modifier.offset(fx.dp, fy.dp).size(z.width.dp, z.hexHeight.dp).clickable { editing = true })
    }
}

/**
 * The opacity slider at ([x0], [y0]): the track from clear to the colour at full strength over a
 * checker, the knob at the colour's alpha showing the colour at that alpha; a touch along it sets
 * the alpha (the core's).
 */
@Composable
private fun OpacitySlider(s: Session, vm: CanvasViewModel, slider: io.github.artcraftandroid.tooncraft.core.OpacitySlider, x0: Float, y0: Float) {
    val z = LocalColourSizes.current
    At(x0, y0, z.width, z.track) {
        Canvas(Modifier.fillMaxSize().touches { _, x, _ ->
            s.setColourOpacity(trackPosition(x, z.width))
            vm.changed()
        }) {
            val corner = CornerRadius(size.height / 2f)
            val clip = Path().apply { addRoundRect(androidx.compose.ui.geometry.RoundRect(0f, 0f, size.width, size.height, corner)) }
            clipPath(clip) {
                // the checker: white squares at a fifth between clear ones
                val sq = z.checker * density
                val white = Color.White.copy(alpha = z.checkerAlpha)
                var row = 0
                var yy = 0f
                while (yy < size.height) {
                    var col = 0
                    var xx = 0f
                    while (xx < size.width) {
                        if ((row + col) % 2 == 0) drawRect(white, Offset(xx, yy), androidx.compose.ui.geometry.Size(sq, sq))
                        xx += sq
                        col++
                    }
                    yy += sq
                    row++
                }
            }
            val colours = slider.stops.map { Color(it.toInt()) }
            drawRoundRect(Brush.horizontalGradient(colours), cornerRadius = corner)
            val at = Offset(trackKnobX(slider.position, z.width) * density, size.height / 2f)
            val r = z.knobRadius * density
            drawCircle(Color.White, r, at)
            drawCircle(rgb(slider.colour).copy(alpha = slider.position.coerceIn(0f, 1f)), r, at)
            val ring = z.knobRing * density
            drawCircle(Color.White, r - ring / 2f, at, style = Stroke(ring))
        }
    }
}

@Composable
private fun ValueRow(s: Session, vm: CanvasViewModel, slider: ValueSlider, left: Float, top: Float, mid: Float, trackTop: Float) {
    val z = LocalColourSizes.current
    TextAt(left + z.left, top + mid, slider.label, z.valueTextSize, rgb(Look.theme.tabText))
    TextAt(left + z.left + z.width, top + mid, slider.text, z.valueTextSize, rgb(Look.theme.text), align = Alignment.CenterEnd)
    At(left + z.left, top + trackTop, z.width, z.track) {
        Canvas(Modifier.fillMaxSize().touches { _, x, _ ->
            s.setColourValue(slider.kind, trackPosition(x, z.width))
            vm.changed()
        }) {
            track(slider.stops)
            knob(Offset(trackKnobX(slider.position, z.width) * density, size.height / 2f), z.knobRadius, slider.knob)
        }
    }
}

/**
 * Palettes: the add button and every palette (its name, "more" button and grid; the current one
 * ringed), scrolling between the swatches and the tab bar. [onMenu] and [onHold] get places in
 * the screen's units.
 */
@Composable
private fun Palettes(
    s: Session,
    vm: CanvasViewModel,
    left: Float,
    top: Float,
    renaming: UInt?,
    onRenamed: () -> Unit,
    onMenu: (UInt, Offset) -> Unit,
    onHold: (UInt, UInt, Offset) -> Unit,
) {
    val z = LocalColourSizes.current
    val list = remember(vm.version) { s.palettes() }
    val scroll = rememberScrollState()
    val scope = rememberCoroutineScope()
    val density = LocalDensity.current.density
    // the add button: a new palette at the top, scrolled into sight
    At(left + z.popoverWidth - z.addRight - z.addSize, top + z.addTop, z.addSize, z.addSize) {
        Canvas(Modifier.fillMaxSize().clickable {
            s.addPalette()
            vm.changed()
            scope.launch { scroll.scrollTo(0) }
        }) {
            val half = z.addCross / 2f * density
            val ink = rgb(Look.theme.panelTitle)
            drawLine(ink, Offset(center.x - half, center.y), Offset(center.x + half, center.y), 1.6f * density)
            drawLine(ink, Offset(center.x, center.y - half), Offset(center.x, center.y + half), 1.6f * density)
        }
    }
    val clipTop = top + z.listClipTop
    val clipHeight = z.popoverHeight - z.listClipBottom - z.listClipTop
    val first = z.top - z.listClipTop
    val content = first + z.palettePitch * (list.size - 1).coerceAtLeast(0) + z.paletteCellHeight
    // the list's top on the screen as scrolled
    val listTop = clipTop - scroll.value / density
    Box(Modifier.offset(left.dp, clipTop.dp).wrapContentSize(Alignment.TopStart, unbounded = true).size(z.popoverWidth.dp, clipHeight.dp).clipToBounds().verticalScroll(scroll)) {
        Box(Modifier.size(z.popoverWidth.dp, content.dp)) {
            list.forEachIndexed { i, palette ->
                val y = first + z.palettePitch * i
                PaletteCell(
                    s, vm, i.toUInt(), palette, y, renaming == i.toUInt(), onRenamed,
                    onMenu = { p, at -> onMenu(p, Offset(left + at.x, listTop + at.y)) },
                    onHold = { p, k, at -> onHold(p, k, Offset(left + at.x, listTop + at.y)) },
                )
            }
        }
    }
}

/** One palette in the list, [y] from the list's top: its name (in place while renamed), its "more" button and grid. */
@Composable
private fun PaletteCell(
    s: Session,
    vm: CanvasViewModel,
    i: UInt,
    palette: PaletteView,
    y: Float,
    renaming: Boolean,
    onRenamed: () -> Unit,
    onMenu: (UInt, Offset) -> Unit,
    onHold: (UInt, UInt, Offset) -> Unit,
) {
    val z = LocalColourSizes.current
    val grey = rgb(Look.theme.secondaryLabel)
    if (renaming) {
        val focus = remember { FocusRequester() }
        var text by remember { mutableStateOf(palette.name) }
        var focused by remember { mutableStateOf(false) }
        val commit = {
            onRenamed()
            s.renamePalette(i, text)
            vm.changed()
        }
        Box(Modifier.offset(z.left.dp, (y + z.paletteTitleMid - 11f).dp).size((z.width - z.moreWidth).dp, 22.dp), contentAlignment = Alignment.CenterStart) {
            EndCaretField(
                text,
                onValueChange = { text = it },
                singleLine = true,
                textStyle = TextStyle(color = grey, fontSize = units(z.titleSize), fontFamily = Look.family),
                cursorBrush = SolidColor(rgb(Look.theme.accent1)),
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                keyboardActions = KeyboardActions(onDone = { commit() }),
                modifier = Modifier.focusRequester(focus).onFocusChanged {
                    if (focused && !it.isFocused) commit()
                    focused = it.isFocused
                },
            )
        }
        LaunchedEffect(Unit) { focus.requestFocus() }
    } else {
        TextAt(z.left, y + z.paletteTitleMid, palette.name, z.titleSize, grey)
        // a tap on the card off its slots makes it current
        Box(
            Modifier.offset(0.dp, y.dp).size((z.width - z.moreWidth).dp, z.paletteGridTop.dp)
                .clickable(interactionSource = remember { MutableInteractionSource() }, indication = null) {
                    s.selectPalette(i)
                    vm.changed()
                },
        )
    }
    // the "more" button: three small rings
    val moreX = z.popoverWidth - z.left - z.moreWidth
    At(moreX, y, z.moreWidth, z.moreHeight) {
        Canvas(Modifier.fillMaxSize().clickable { onMenu(i, Offset(moreX + z.moreWidth / 2f, y + z.moreHeight / 2f)) }) {
            for (n in -1..1) {
                val at = Offset(center.x + n * z.moreRingGap * density, center.y)
                drawCircle(grey, z.moreRing * density, at, style = Stroke(z.moreRingWidth * density))
            }
        }
    }
    val gridTop = y + z.paletteGridTop
    if (palette.current) {
        val g = z.currentGap
        At(z.left - g - z.currentRing / 2f, gridTop - g - z.currentRing / 2f, z.width + 2 * g + z.currentRing, 3 * z.cell + 2 * g + z.currentRing) {
            Canvas(Modifier.fillMaxSize()) {
                val ring = z.currentRing * density
                drawRoundRect(
                    rgb(Look.theme.accent1), Offset(ring / 2f, ring / 2f), Size(size.width - ring, size.height - ring),
                    CornerRadius(z.currentRadius * density), style = Stroke(ring),
                )
            }
        }
    }
    PaletteGrid(s, vm, i, palette, z.left, gridTop, onHold)
}

/** A palette's menu left of its "more" button ([more] its middle), the arrow pointing right at it. */
@Composable
private fun PaletteMenu(s: Session, vm: CanvasViewModel, palette: UInt, more: Offset, h: Float, onClose: () -> Unit, onPick: (PaletteAction) -> Unit) {
    val z = LocalColourSizes.current
    val actions = remember(vm.version, palette) { s.paletteActions(palette) }
    val height = 2 * z.menuPad + actions.size * z.menuRow
    val tipX = more.x - z.moreWidth / 2f - 1.5f
    val left = tipX - z.menuArrow - z.menuWidth
    val top = (more.y - height / 2f).coerceIn(10f, (h - height - 10f).coerceAtLeast(10f))
    MenuCard(left, top, z.menuWidth, height, onClose)
    MenuArrow(Offset(left + z.menuWidth - 0.5f, more.y - 13f), Offset(tipX, more.y), Offset(left + z.menuWidth - 0.5f, more.y + 13f))
    actions.forEachIndexed { n, action ->
        MenuRow(left, top + z.menuPad + n * z.menuRow, paletteActionIcon(action), paletteActionLabel(action)) { onPick(action) }
    }
}

/** A held slot's menu above it ([at] its top middle), the arrow pointing down at it: Delete. */
@Composable
private fun SlotMenu(w: Float, at: Offset, onClose: () -> Unit, onDelete: () -> Unit) {
    val z = LocalColourSizes.current
    val height = 2 * z.menuPad + z.menuRow
    val left = (at.x - z.menuWidth / 2f).coerceIn(10f, (w - z.menuWidth - 10f).coerceAtLeast(10f))
    val top = at.y - z.menuArrow - height
    MenuCard(left, top, z.menuWidth, height, onClose)
    MenuArrow(Offset(at.x - 13f, top + height - 0.5f), at, Offset(at.x + 13f, top + height - 0.5f))
    MenuRow(left, top + z.menuPad, Icon.TRASH, "Delete", onDelete)
}

/** A menu's card over everything; a tap outside it closes only it. */
@Composable
private fun MenuCard(left: Float, top: Float, w: Float, h: Float, onClose: () -> Unit) {
    val source = remember { MutableInteractionSource() }
    Box(Modifier.fillMaxSize().clickable(interactionSource = source, indication = null, onClick = onClose))
    Box(Modifier.offset(left.dp, top.dp).size(w.dp, h.dp).popoverCard().blockTouches())
}

/** A menu's arrow from its card's edge ([a], [b]) to [tip], filled and edged as the card. */
@Composable
private fun MenuArrow(a: Offset, tip: Offset, b: Offset) {
    val t = Look.theme
    val minX = minOf(a.x, tip.x, b.x)
    val minY = minOf(a.y, tip.y, b.y)
    val maxX = maxOf(a.x, tip.x, b.x)
    val maxY = maxOf(a.y, tip.y, b.y)
    At(minX, minY, maxX - minX, maxY - minY) {
        Canvas(Modifier.fillMaxSize()) {
            fun p(o: Offset) = Offset((o.x - minX) * density, (o.y - minY) * density)
            val path = Path().apply {
                moveTo(p(a).x, p(a).y)
                lineTo(p(tip).x, p(tip).y)
                lineTo(p(b).x, p(b).y)
                close()
            }
            drawPath(path, rgb(t.background3))
            drawLine(rgb(t.popoverBorder), p(a), p(tip), density)
            drawLine(rgb(t.popoverBorder), p(tip), p(b), density)
        }
    }
}

/** A menu's row: its icon and label. */
@Composable
private fun MenuRow(left: Float, top: Float, icon: Icon, label: String, onTap: () -> Unit) {
    val z = LocalColourSizes.current
    val t = Look.theme
    Box(Modifier.offset(left.dp, top.dp).size(z.menuWidth.dp, z.menuRow.dp).clickable(onClick = onTap))
    At(left + z.menuIconX - z.menuIcon / 2f, top + z.menuRow / 2f - z.menuIcon / 2f, z.menuIcon, z.menuIcon) {
        Canvas(Modifier.fillMaxSize()) { drawIcon(icon, rgb(t.menuLabel), rgb(t.background3)) }
    }
    TextAt(left + z.menuLabelX, top + z.menuRow / 2f, label, z.menuLabelSize, rgb(t.menuLabel))
}

/** The tab bar: each tab's icon and label, the page shown lit; Pick takes up the pipette and closes the popover. */
@Composable
private fun TabBar(s: Session, vm: CanvasViewModel, shown: ColourTab, left: Float, top: Float, onClose: () -> Unit) {
    val z = LocalColourSizes.current
    colourTabs().forEachIndexed { i, tab ->
        val colour = rgb(if (tab == shown) Look.theme.panelTitle else Look.theme.tabText)
        val x = left + i * z.tabWidth
        val barTop = top + z.popoverHeight - z.tabBar
        Box(
            Modifier.offset(x.dp, barTop.dp).size(z.tabWidth.dp, z.tabBar.dp)
                .clickable(interactionSource = remember { MutableInteractionSource() }, indication = null) {
                    if (s.selectColourTab(tab)) onClose()
                    vm.changed()
                },
        )
        At(x + z.tabWidth / 2f - z.tabIcon / 2f, barTop + z.tabIconMid - z.tabIcon / 2f, z.tabIcon, z.tabIcon) {
            Canvas(Modifier.fillMaxSize()) { drawIcon(colourTabIcon(tab), colour, rgb(Look.theme.background3)) }
        }
        TextAt(x + z.tabWidth / 2f, barTop + z.tabLabelMid, colourTabLabel(tab), z.tabLabelSize, colour, align = Alignment.Center, width = z.tabWidth)
    }
}

/** Share: the palette's file handed to the system's share sheet. */
private fun sharePalette(s: Session, palette: UInt, context: Context) {
    val bytes = s.paletteFile(palette) ?: return
    val dir = File(context.cacheDir, "export").apply { mkdirs() }
    val file = File(dir, s.paletteFileName(palette))
    try {
        file.writeBytes(bytes)
        val uri = FileProvider.getUriForFile(context, context.packageName + ".files", file)
        val send = android.content.Intent(android.content.Intent.ACTION_SEND).putExtra(android.content.Intent.EXTRA_STREAM, uri)
        send.type = "application/json"
        send.addFlags(android.content.Intent.FLAG_GRANT_READ_URI_PERMISSION)
        context.startActivity(io.github.artcraftandroid.tooncraft.canvas.ShareSheet.of(context, send))
    } catch (e: Exception) {
        io.github.artcraftandroid.tooncraft.RunLog.failed("sharing the palette", e)
    }
}
