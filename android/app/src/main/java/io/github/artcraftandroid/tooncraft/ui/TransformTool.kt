package io.github.artcraftandroid.tooncraft.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import io.github.artcraftandroid.tooncraft.canvas.CanvasViewModel
import io.github.artcraftandroid.tooncraft.core.GizmoPoint
import io.github.artcraftandroid.tooncraft.core.Icon
import io.github.artcraftandroid.tooncraft.core.Session
import io.github.artcraftandroid.tooncraft.core.TransformField
import io.github.artcraftandroid.tooncraft.core.TransformGizmo
import io.github.artcraftandroid.tooncraft.core.fieldLeft
import io.github.artcraftandroid.tooncraft.core.fieldWidth
import io.github.artcraftandroid.tooncraft.core.resizeFilterIcon
import io.github.artcraftandroid.tooncraft.core.resizeFilterLabel
import io.github.artcraftandroid.tooncraft.core.resizeFilters
import io.github.artcraftandroid.tooncraft.core.scalingModeIcon
import io.github.artcraftandroid.tooncraft.core.scalingModeLabel
import io.github.artcraftandroid.tooncraft.core.scalingModes
import io.github.artcraftandroid.tooncraft.core.transformLooks
import io.github.artcraftandroid.tooncraft.core.transformOptionPlaces

private val looks = transformLooks()

/** One of the gizmo's handles: a grey ring round a dark one round a light middle. */
fun DrawScope.gizmoHandle(p: GizmoPoint) = handle(p)

private fun DrawScope.handle(p: GizmoPoint) {
    val u = density
    val c = Offset(p.x * u, p.y * u)
    val r = looks.handle / 2f * u
    drawCircle(rgb(looks.handleOuter), r, c)
    drawCircle(rgb(looks.handleRing), r - looks.handleRingWidth * u, c)
    drawCircle(rgb(looks.handleMiddle), looks.handleMiddleSide / 2f * u, c)
}

/**
 * The motion path's keys over the gizmo: the picked key's handles (lines to their knobs), then the keys, the others
 * faded while one is picked.
 */
private fun DrawScope.pathKeys(g: TransformGizmo) {
    val u = density
    fun o(p: GizmoPoint) = Offset(p.x * u, p.y * u)
    val picked = g.pathKeyPicked?.let { g.pathKeys.getOrNull(it.toInt()) }
    if (picked != null) {
        for (k in g.pathKnobs) drawLine(rgb(looks.pathKnobLine), o(picked), o(k), looks.pathKnobLineWidth * u)
    }
    for (k in g.pathKnobs) {
        val side = looks.pathKnob * u
        val halo = side + 3f * u
        val r = looks.pathKnobRadius * u
        drawRoundRect(rgb(looks.pathKnobHalo), o(k) - Offset(halo / 2f, halo / 2f), Size(halo, halo), CornerRadius(r + 1.5f * u))
        drawRoundRect(rgb(looks.pathKeyFill), o(k) - Offset(side / 2f, side / 2f), Size(side, side), CornerRadius(r))
        drawRoundRect(
            rgb(looks.pathKeyEdge), o(k) - Offset(side / 2f - 0.5f * u, side / 2f - 0.5f * u),
            Size(side - u, side - u), CornerRadius(r), style = Stroke(1f * u),
        )
    }
    g.pathKeys.forEachIndexed { i, k ->
        val faded = g.pathKeyPicked != null && g.pathKeyPicked!!.toInt() != i
        val alpha = if (faded) looks.pathKeyDimmed else 1f
        val m = o(k)
        val r = looks.pathKey / 2f * u
        val diamond = Path().apply {
            moveTo(m.x, m.y - r)
            lineTo(m.x + r, m.y)
            lineTo(m.x, m.y + r)
            lineTo(m.x - r, m.y)
            close()
        }
        drawPath(diamond, rgb(looks.pathKeyFill).copy(alpha = alpha))
        drawPath(diamond, rgb(looks.pathKeyEdge).copy(alpha = alpha), style = Stroke(1f * u))
    }
}

/**
 * The transform tool's gizmo over the canvas: the box with its handles, the rotation handle and
 * the pivot, snapping's guides, the turn's label while it is dragged and the motion path. Read
 * again whenever the session changes or a pointer moves on the canvas.
 */
@Composable
fun TransformGizmoOverlay(s: Session, vm: CanvasViewModel, canvasTop: Float, canvasLeft: Float, canvasW: Float) {
    val g = remember(vm.version, vm.moves) { s.transformGizmo() } ?: return
    val t = Look.theme
    Canvas(Modifier.fillMaxSize()) {
        val u = density
        fun o(p: GizmoPoint) = Offset(p.x * u, p.y * u)
        // the motion path's dots under everything
        for (d in g.path) {
            val r = (looks.pathDot / 2f - 0.5f) * u
            drawCircle(rgb(looks.pathDotColour).copy(alpha = looks.pathDotAlpha), r, o(d))
            drawCircle(rgb(looks.pathDotRim).copy(alpha = looks.pathDotAlpha), r, o(d), style = Stroke(1f * u))
        }
        val line = rgb(looks.boxLine).copy(alpha = if (g.dimmed) looks.boxLineDimmed else 1f)
        // the warp's grid lines on the bent box
        for (w in g.warpLines) {
            val path = Path().apply {
                w.points.forEachIndexed { i, p -> if (i == 0) moveTo(p.x * u, p.y * u) else lineTo(p.x * u, p.y * u) }
            }
            drawPath(path, rgb(w.colour), style = Stroke(w.width * u))
        }
        if (g.boxShown) {
            val ring = Path().apply {
                g.corners.forEachIndexed { i, p -> if (i == 0) moveTo(p.x * u, p.y * u) else lineTo(p.x * u, p.y * u) }
                close()
            }
            drawPath(ring, line, style = Stroke(looks.boxLineWidth * u))
        }
        if (g.rotationShown) drawLine(line, o(g.stem), o(g.rotation), looks.boxLineWidth * u)
        for (h in g.handles) handle(h)
        for (h in g.warpPoints) handle(h)
        if (g.rotationShown) handle(g.rotation)
        g.pivot?.let { pv ->
            val m = o(pv)
            val r = looks.pivotMark / 2f * u
            val c = rgb(looks.pivotColour)
            drawCircle(c, r * 0.55f, m, style = Stroke(1.5f * u))
            for ((dx, dy) in listOf(1f to 0f, -1f to 0f, 0f to 1f, 0f to -1f)) {
                drawLine(c, Offset(m.x + dx * r * 0.55f, m.y + dy * r * 0.55f), Offset(m.x + dx * r, m.y + dy * r), 1.5f * u)
            }
        }
        for (l in g.guides) drawLine(rgb(looks.guideColour), Offset(l.x0 * u, l.y0 * u), Offset(l.x1 * u, l.y1 * u), looks.guideWidth * u)
        pathKeys(g)
    }
    g.angle?.let { text ->
        val x = canvasLeft + canvasW / 2f - looks.angleLabelWidth / 2f
        val y = canvasTop + looks.angleLabelY
        Box(
            Modifier.offset(x.dp, y.dp).size(looks.angleLabelWidth.dp, looks.angleLabelHeight.dp)
                .background(rgb(t.background2), RoundedCornerShape(looks.angleLabelRadius.dp)),
            contentAlignment = Alignment.Center,
        ) { Label(text, looks.angleLabelText, rgb(t.foreground).copy(alpha = looks.angleLabelAlpha)) }
    }
}

/**
 * The transform tool's options in the top bar: snapping, the scaling mode (whose list [onModes] opens), the resizing
 * filter while it works on a selection (whose list [onFilters] opens), the flips.
 */
@Composable
fun TransformOptions(s: Session, vm: CanvasViewModel, w: Float, onModes: (Float, Float) -> Unit, onFilters: (Float, Float) -> Unit) {
    val o = remember(vm.version) { s.transformOptions() }
    val withFilter = o.filter != null
    val places = remember(w, o.scalingShown, withFilter) { transformOptionPlaces(w, o.scalingShown, withFilter) }
    val z = Look.sizes
    val top = (z.topBar - looks.optionHeight) / 2f
    @Composable
    fun Option(i: Int, icon: Icon, on: Boolean, onTap: () -> Unit) {
        At(places[i].left, top, places[i].width, looks.optionHeight) {
            Box(
                Modifier.fillMaxSize()
                    .background(if (on) rgb(Look.theme.accent2) else Color.Transparent, RoundedCornerShape(looks.optionRadius.dp))
                    .clickable(onClick = onTap),
                contentAlignment = Alignment.Center,
            ) {
                // the icon at its own size, as in the bars
                Canvas(Modifier.requiredSize(50.dp)) {
                    drawIcon(icon, rgb(Look.theme.foreground), if (on) rgb(Look.theme.accent2) else rgb(Look.theme.background2))
                }
            }
        }
    }
    Option(0, Icon.MAGNET, o.snapping) {
        s.setTransformSnapping(!o.snapping)
        vm.changed()
    }
    // several things selected: no scaling mode
    if (o.scalingShown) Option(1, scalingModeIcon(o.scaling), false) { onModes(places[1].left + places[1].width / 2f, top + looks.optionHeight) }
    val filterAt = if (o.scalingShown) 2 else 1
    o.filter?.let { f -> Option(filterAt, resizeFilterIcon(f), false) { onFilters(places[filterAt].left + places[filterAt].width / 2f, top + looks.optionHeight) } }
    val flips = places.size - 2
    Option(flips, Icon.FLIP_ACROSS, false) {
        s.flipLayer(true)
        vm.changed()
    }
    Option(flips + 1, Icon.FLIP_DOWN, false) {
        s.flipLayer(false)
        vm.changed()
    }
}

/** One row of a drop-down list: its icon and label, whether it can be picked, whether it is the current one. */
internal data class OptionItem(val icon: Icon, val label: String, val usable: Boolean, val current: Boolean)

/** A drop-down list under its button, [w] wide with rows [row] tall: a title, each item (those not usable greyed), the current one ticked. */
@Composable
internal fun OptionList(
    title: String,
    items: List<OptionItem>,
    screenW: Float,
    anchorX: Float,
    anchorY: Float,
    onPick: (Int) -> Unit,
    onClose: () -> Unit,
    w: Float = 220f,
    row: Float = 44f,
) {
    val t = Look.theme
    val h = 50f + row * items.size + 8f
    val left = (anchorX - w / 2f).coerceIn(10f, (screenW - w - 10f).coerceAtLeast(10f))
    val top = anchorY + 8f
    Scrim(onClose)
    Box(Modifier.offset(left.dp, top.dp).size(w.dp, h.dp).popoverCard().blockTouches())
    At(left + 16f, top, w - 32f, 50f) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.CenterStart) { Label(title, 19f, rgb(t.foreground), semibold = true) }
    }
    // a narrow list draws its icons smaller and closer
    val narrow = w < 200f
    val icon = if (narrow) 30f else 38f
    val iconLeft = if (narrow) 22f - icon / 2f else 10f
    val labelX = if (narrow) 40f else 53f
    val tickEnd = if (narrow) 8f else 18f
    items.forEachIndexed { i, item ->
        val colour = rgb(t.menuLabel).copy(alpha = if (item.usable) 1f else 0.3f)
        At(left, top + 50f + row * i, w, row) {
            Box(
                Modifier.fillMaxSize().clickable(enabled = item.usable) {
                    onPick(i)
                    onClose()
                },
            ) {
                Canvas(Modifier.offset(iconLeft.dp, ((row - icon) / 2f).dp).size(icon.dp, icon.dp)) { drawIcon(item.icon, colour, rgb(t.background3)) }
                Box(Modifier.fillMaxSize().padding(start = labelX.dp), contentAlignment = Alignment.CenterStart) { Label(item.label, 17f, colour) }
                if (item.current) {
                    Canvas(Modifier.align(Alignment.CenterEnd).padding(end = tickEnd.dp).size(14.dp, 12.dp)) {
                        val u = density
                        val p = Path().apply {
                            moveTo(1f * u, 6f * u)
                            lineTo(5f * u, 10f * u)
                            lineTo(13f * u, 1f * u)
                        }
                        drawPath(p, rgb(t.accent1), style = Stroke(2f * u))
                    }
                }
            }
        }
    }
}

/** The resizing filters under their button, the current one ticked. */
@Composable
fun ResizingFilterList(s: Session, vm: CanvasViewModel, screenW: Float, anchorX: Float, anchorY: Float, onClose: () -> Unit) {
    val filters = remember { resizeFilters() }
    val current = remember(vm.version) { s.transformOptions().filter }
    val items = filters.map { OptionItem(resizeFilterIcon(it), resizeFilterLabel(it), true, it == current) }
    OptionList("Resizing Filter", items, screenW, anchorX, anchorY, onPick = { i ->
        s.setResizeFilter(filters[i])
        vm.changed()
    }, onClose = onClose)
}

/** The scaling modes under their button: a title, each mode (those it can't use now greyed), the current one ticked. */
@Composable
fun ScalingModeList(s: Session, vm: CanvasViewModel, screenW: Float, anchorX: Float, anchorY: Float, onClose: () -> Unit) {
    val modes = remember { scalingModes() }
    val current = remember(vm.version) { s.transformOptions().scaling }
    val items = remember(vm.version) { modes.map { OptionItem(scalingModeIcon(it), scalingModeLabel(it), s.scalingModeUsable(it), it == current) } }
    OptionList("Scaling Mode", items, screenW, anchorX, anchorY, onPick = { i ->
        s.setScalingMode(modes[i])
        vm.changed()
    }, onClose = onClose)
}

/** The menu a tap on the box opens, pointing at the pivot. */
@Composable
fun TransformMenuPopover(s: Session, vm: CanvasViewModel, screenW: Float) {
    val m = remember(vm.version) { s.transformMenu() } ?: return
    val groups = m.groups.map { g -> g.map { it.action to it.label } }
    MenuAbove(screenW, m.x, m.y - 10f, m.width, groups, onClose = {
        s.closeTransformMenu()
        vm.changed()
    }) { action ->
        s.transformAction(action)
        vm.changed()
    }
}

/**
 * The Properties panel's Transform card at ([x], [y]), [w] wide: X, Y and the turn across its first
 * row, Scale X and Scale Y across its second; each field takes a number. Returns its bottom (or
 * [y] less the gap when there is nothing to show).
 */
@Composable
fun TransformCard(s: Session, vm: CanvasViewModel, x: Float, y: Float, w: Float): Float {
    val v = remember(vm.version) { s.transformValues() } ?: return y - cardMetrics.gap
    val t = Look.theme
    CardBack(x, y, w, io.github.artcraftandroid.tooncraft.core.cardHeight(cardMetrics.transformRow), "Transform")
    // three fields on the first line, two on the second
    val m = cardMetrics
    val first = m.header + m.fieldTop
    val second = first + m.fieldLine
    val third = fieldWidth(w, 3u)
    val half = fieldWidth(w, 2u)
    val fields = listOf(
        listOf(TransformField.X, "X", fieldLeft(w, 3u, 0u), first, third),
        listOf(TransformField.Y, "Y", fieldLeft(w, 3u, 1u), first, third),
        listOf(TransformField.ROTATION, "°", fieldLeft(w, 3u, 2u), first, third),
        listOf(TransformField.SCALE_X, "Scale X", fieldLeft(w, 2u, 0u), second, half),
        listOf(TransformField.SCALE_Y, "Scale Y", fieldLeft(w, 2u, 1u), second, half),
    )
    fields.forEachIndexed { k, f ->
        val field = f[0] as TransformField
        val caption = f[1] as String
        val fx = x + f[2] as Float
        val fy = y + f[3] as Float
        val fw = f[4] as Float
        val shown = v.texts.getOrNull(k)?.removeSuffix("°") ?: ""
        var typed by remember(shown) { mutableStateOf(shown) }
        val commit = {
            typed.trim().removeSuffix("°").replace(',', '.').toFloatOrNull()?.let {
                if (typed != shown) s.setTransformField(field, it)
            }
            vm.changed()
        }
        // the caption from the field's left, the number right-aligned over the whole field (a long
        // one runs under the caption rather than being cut), each the core's inset from its side
        Box(
            Modifier.offset(fx.dp, fy.dp).size(fw.dp, m.fieldHeight.dp).background(rgb(t.field), RoundedCornerShape(8.dp))
                .border(1.dp, rgb(t.fieldBorder), RoundedCornerShape(8.dp)),
            contentAlignment = Alignment.CenterStart,
        ) {
            Box(Modifier.padding(start = m.fieldInset.dp)) { Label(caption, 14f, rgb(t.label)) }
            EndCaretField(
                typed,
                { typed = it },
                Modifier.align(Alignment.CenterEnd).fillMaxWidth().padding(end = m.fieldInset.dp).onFocusChanged { if (!it.isFocused && typed != shown) commit() },
                singleLine = true,
                textStyle = TextStyle(color = rgb(t.foreground), fontSize = units(15f), fontFamily = Look.family, textAlign = TextAlign.End),
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal, imeAction = ImeAction.Done),
                keyboardActions = KeyboardActions(onDone = { commit() }),
                cursorBrush = SolidColor(rgb(t.foreground)),
            )
        }
    }
    return y + io.github.artcraftandroid.tooncraft.core.cardHeight(cardMetrics.transformRow)
}
