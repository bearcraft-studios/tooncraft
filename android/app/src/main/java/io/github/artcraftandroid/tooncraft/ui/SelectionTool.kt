package io.github.artcraftandroid.tooncraft.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.drag
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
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
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.unit.dp
import io.github.artcraftandroid.tooncraft.canvas.CanvasViewModel
import io.github.artcraftandroid.tooncraft.core.Icon
import io.github.artcraftandroid.tooncraft.core.SelectionAction
import io.github.artcraftandroid.tooncraft.core.Session
import io.github.artcraftandroid.tooncraft.core.maxSoftEdge
import io.github.artcraftandroid.tooncraft.core.selectionActionIcon
import io.github.artcraftandroid.tooncraft.core.selectionActionLabel
import io.github.artcraftandroid.tooncraft.core.selectionLooks
import io.github.artcraftandroid.tooncraft.core.selectionModeIcon
import io.github.artcraftandroid.tooncraft.core.selectionModeLabel
import io.github.artcraftandroid.tooncraft.core.selectionModeTitle
import io.github.artcraftandroid.tooncraft.core.selectionModes
import io.github.artcraftandroid.tooncraft.core.selectionOptionPlaces
import io.github.artcraftandroid.tooncraft.core.transformLooks

private val looks = transformLooks()
private val sel = selectionLooks()

/**
 * The selection tool's options in the top bar: Add and Subtract (the one in use lit), the mode (whose list [onModes]
 * opens), Deselect and More (whose menu [onMore] opens), each under its button's middle.
 */
@Composable
fun SelectionOptions(s: Session, vm: CanvasViewModel, w: Float, onModes: (Float, Float) -> Unit, onMore: (Float, Float) -> Unit) {
    val o = remember(vm.version) { s.selectionOptions() }
    val places = remember(w) { selectionOptionPlaces(w) }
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
                Canvas(Modifier.requiredSize(50.dp)) {
                    drawIcon(icon, rgb(Look.theme.foreground), if (on) rgb(Look.theme.accent2) else rgb(Look.theme.background2))
                }
            }
        }
    }
    val below = top + looks.optionHeight
    Option(0, Icon.ADD, !o.subtract) {
        s.setSelectionSubtract(false)
        vm.changed()
    }
    Option(1, Icon.SUBTRACT, o.subtract) {
        s.setSelectionSubtract(true)
        vm.changed()
    }
    Option(2, selectionModeIcon(o.mode), false) { onModes(places[2].left + places[2].width / 2f, below) }
    Option(3, Icon.CLEAR_SELECTION, false) {
        s.deselect()
        vm.changed()
    }
    Option(4, Icon.MORE, false) { onMore(places[4].left + places[4].width / 2f, below) }
}

/** The selection modes under their button, the current one ticked. */
@Composable
fun SelectionModeList(s: Session, vm: CanvasViewModel, screenW: Float, anchorX: Float, anchorY: Float, onClose: () -> Unit) {
    val modes = remember { selectionModes() }
    val current = remember(vm.version) { s.selectionOptions().mode }
    val items = modes.map { OptionItem(selectionModeIcon(it), selectionModeLabel(it), true, it == current) }
    OptionList(selectionModeTitle(), items, screenW, anchorX, anchorY, onPick = { i ->
        s.setSelectionMode(modes[i])
        vm.changed()
    }, onClose = onClose)
}

/** The More menu under its button: a row per item (its icon and label); Soft Edge asks for its popover ([onSoftEdge]). */
@Composable
fun SelectionMoreMenu(s: Session, vm: CanvasViewModel, screenW: Float, anchorX: Float, anchorY: Float, onSoftEdge: () -> Unit, onClose: () -> Unit) {
    val t = Look.theme
    val actions = remember(vm.version) { s.selectionActions() }
    val w = sel.menuWidth
    val h = 16f + sel.menuRow * actions.size
    val left = (anchorX - w / 2f).coerceIn(10f, (screenW - w - 10f).coerceAtLeast(10f))
    val top = anchorY + 8f
    Scrim(onClose)
    Box(Modifier.offset(left.dp, top.dp).size(w.dp, h.dp).popoverCard().blockTouches())
    actions.forEachIndexed { i, a ->
        At(left, top + 8f + sel.menuRow * i, w, sel.menuRow) {
            Box(
                Modifier.fillMaxSize().clickable {
                    if (a == SelectionAction.SOFT_EDGE) {
                        onSoftEdge()
                    } else {
                        s.selectionAction(a)
                        vm.changed()
                        onClose()
                    }
                },
            ) {
                Canvas(Modifier.offset(10.dp, 3.dp).size(38.dp, 38.dp)) { drawIcon(selectionActionIcon(a), rgb(t.foreground), rgb(t.background3)) }
                Box(Modifier.fillMaxSize().padding(start = 53.dp), contentAlignment = Alignment.CenterStart) {
                    Label(selectionActionLabel(a), 17f, rgb(t.foreground))
                }
            }
        }
    }
}

/** The Soft Edge popover hanging from the screen's middle near its top: its title and value, a slider over 0..200 px. */
@Composable
fun SoftEdgePopover(s: Session, vm: CanvasViewModel, w: Float, onClose: () -> Unit) {
    val t = Look.theme
    val value = remember(vm.version) { s.softEdge() }
    if (value == null) {
        // the selection went: the popover goes with it
        SideEffect { onClose() }
        return
    }
    val most = remember { maxSoftEdge() }
    Scrim(onClose)
    val left = w / 2f - sel.softEdgeWidth / 2f
    val top = sel.softEdgeY + 8f
    val inset = sel.softEdgeInset
    Box(Modifier.offset(left.dp, top.dp).size(sel.softEdgeWidth.dp, sel.softEdgeHeight.dp).popoverCard().blockTouches())
    Box(Modifier.offset((left + inset).dp, (top + inset).dp)) { Label("Soft Edge", sel.softEdgeTitle, rgb(t.foreground), semibold = true) }
    val text = kotlin.math.round(value * 10f).let { if (it % 10f == 0f) "${(it / 10f).toInt()}px" else "${it / 10f}px" }
    Box(Modifier.offset(left.dp, (top + inset).dp).size((sel.softEdgeWidth - inset).dp, 25.dp), contentAlignment = Alignment.TopEnd) {
        Label(text, sel.softEdgeValue, rgb(t.foreground))
    }
    var dragging by remember { mutableStateOf(false) }
    val change by rememberUpdatedState { v: Float ->
        s.setSoftEdge(kotlin.math.round(v * most * 10f) / 10f)
        vm.changed()
    }
    At(left + inset, top + sel.softEdgeSliderTop, sel.softEdgeWidth - 2 * inset, sel.softEdgeSliderHeight) {
        Canvas(
            Modifier.fillMaxSize().pointerInput(Unit) {
                fun at(x: Float) = (x / size.width).coerceIn(0f, 1f)
                awaitEachGesture {
                    val down = awaitFirstDown()
                    dragging = true
                    change(at(down.position.x))
                    drag(down.id) {
                        change(at(it.position.x))
                        it.consume()
                    }
                    dragging = false
                }
            },
        ) {
            val u = density
            val y = size.height / 2 + 6 * u
            val x = size.width * (value / most).coerceIn(0f, 1f)
            drawRoundRect(rgb(t.sliderTrack), topLeft = Offset(0f, y - 2 * u), size = Size(size.width, 4 * u), cornerRadius = CornerRadius(2 * u))
            drawRoundRect(rgb(t.sliderFill), topLeft = Offset(0f, y - 2 * u), size = Size(x, 4 * u), cornerRadius = CornerRadius(2 * u))
            val thumb = if (dragging) Look.sizes.sliderThumb else 12f
            drawCircle(rgb(t.sliderFill), radius = thumb / 2f * u, center = Offset(x, y))
        }
    }
}

/**
 * The outline of the area the selection tool is drawing (marching dashes, light over dark and dark over light) and the
 * handle closing a lasso, over the canvas. The dashes move while it shows.
 */
@Composable
fun SelectionOutlineOverlay(s: Session, vm: CanvasViewModel) {
    val active = remember(vm.version, vm.moves) { s.selectionOverlay(0.0) != null }
    var time by remember { mutableDoubleStateOf(0.0) }
    LaunchedEffect(active) {
        while (active) withFrameNanos { time = it / 1e9 }
    }
    if (!active) return
    val o = s.selectionOverlay(time) ?: return
    Canvas(Modifier.fillMaxSize()) {
        val u = density
        for (d in o.dashes) {
            val path = Path().apply {
                d.points.forEachIndexed { i, p -> if (i == 0) moveTo(p.x * u, p.y * u) else lineTo(p.x * u, p.y * u) }
            }
            drawPath(path, rgb(d.colour).copy(alpha = o.alpha), style = Stroke(o.width * u, cap = StrokeCap.Butt, join = StrokeJoin.Round))
        }
        o.close?.let { h ->
            val c = Offset(h.x * u, h.y * u)
            val k = o.closeSize / looks.handle
            val r = o.closeSize / 2f * u
            drawCircle(rgb(looks.handleOuter), r, c)
            drawCircle(rgb(looks.handleRing), r - looks.handleRingWidth * k * u, c)
            drawCircle(rgb(looks.handleMiddle), looks.handleMiddleSide / 2f * k * u, c)
        }
    }
}

/** The way of the eraser's trim while it is drawn: the lines it crosses go as it lifts. */
@Composable
fun TrimLineOverlay(s: Session, vm: CanvasViewModel) {
    val active = remember(vm.version, vm.moves) { s.trimLine() != null }
    var frame by remember { mutableDoubleStateOf(0.0) }
    LaunchedEffect(active) {
        while (active) withFrameNanos { frame = it / 1e9 }
    }
    // (read each frame: the line grows with the pen)
    if (!active || frame < 0.0) return
    val l = s.trimLine() ?: return
    if (l.points.size < 4) return
    Canvas(Modifier.fillMaxSize()) {
        val u = density
        val path = Path().apply {
            moveTo(l.points[0] * u, l.points[1] * u)
            for (i in 2 until l.points.size - 1 step 2) lineTo(l.points[i] * u, l.points[i + 1] * u)
        }
        drawPath(path, rgb(l.colour), style = Stroke(l.width * u, cap = StrokeCap.Butt, join = StrokeJoin.Round))
    }
}

/** The fill tool's flash round an area it found open: the lines round it, fading out (drawn each frame until gone). */
@Composable
fun FillFlashOverlay(s: Session, vm: CanvasViewModel) {
    val started = remember(vm.version) { s.fillFlash() != null }
    var frame by remember { mutableDoubleStateOf(0.0) }
    var showing by remember { mutableStateOf(false) }
    LaunchedEffect(started) {
        showing = started
        while (showing) withFrameNanos {
            frame = it / 1e9
            showing = s.fillFlash() != null
        }
    }
    if (!showing) return
    // (read each frame: the flash fades by the core's clock)
    if (frame < 0.0) return
    val f = s.fillFlash() ?: return
    Canvas(Modifier.fillMaxSize()) {
        val u = density
        for (line in f.lines) {
            if (line.size < 4) continue
            val path = Path().apply {
                moveTo(line[0] * u, line[1] * u)
                var i = 2
                while (i + 1 < line.size) {
                    lineTo(line[i] * u, line[i + 1] * u)
                    i += 2
                }
                close()
            }
            drawPath(path, rgb(f.colour).copy(alpha = f.alpha), style = Stroke(f.width * u, cap = StrokeCap.Round, join = StrokeJoin.Round))
        }
    }
}
