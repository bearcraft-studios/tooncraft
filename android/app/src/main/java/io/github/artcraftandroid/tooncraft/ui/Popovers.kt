package io.github.artcraftandroid.tooncraft.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.drag
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.unit.dp
import io.github.artcraftandroid.tooncraft.canvas.CanvasViewModel
import io.github.artcraftandroid.tooncraft.core.ArrowPoints
import io.github.artcraftandroid.tooncraft.core.Bounds
import io.github.artcraftandroid.tooncraft.core.EasingSetting
import io.github.artcraftandroid.tooncraft.core.EasingView
import io.github.artcraftandroid.tooncraft.core.Icon
import io.github.artcraftandroid.tooncraft.core.LayerList
import io.github.artcraftandroid.tooncraft.core.LoopSettings
import io.github.artcraftandroid.tooncraft.core.SwipeOutcome
import io.github.artcraftandroid.tooncraft.core.TimelineMenuKind
import io.github.artcraftandroid.tooncraft.core.listLooks
import io.github.artcraftandroid.tooncraft.core.OnionSettings
import io.github.artcraftandroid.tooncraft.core.PopoverPlace
import io.github.artcraftandroid.tooncraft.core.Session
import io.github.artcraftandroid.tooncraft.core.easingActionLabel
import io.github.artcraftandroid.tooncraft.core.easingKinds
import io.github.artcraftandroid.tooncraft.core.easingLooks
import io.github.artcraftandroid.tooncraft.core.easingPreviewAt
import io.github.artcraftandroid.tooncraft.core.easingModes
import io.github.artcraftandroid.tooncraft.core.easingPresets
import io.github.artcraftandroid.tooncraft.core.popoverAbove
import io.github.artcraftandroid.tooncraft.core.popoverAboveFit
import io.github.artcraftandroid.tooncraft.core.popoverOverFit
import io.github.artcraftandroid.tooncraft.core.sideMenuCard
import io.github.artcraftandroid.tooncraft.core.timelineMenu
import kotlin.math.roundToInt

/** The segmented control: a track with the chosen segment raised. */
@Composable
internal fun Segmented(labels: List<String>, chosen: Int, modifier: Modifier, onPick: (Int) -> Unit) {
    val t = Look.theme
    Row(modifier.background(rgb(t.segmentTrack), RoundedCornerShape(8.dp)).padding(2.dp)) {
        labels.forEachIndexed { i, text ->
            Box(
                Modifier.weight(1f).fillMaxHeight()
                    .background(if (i == chosen) rgb(t.segmentSelected) else Color.Transparent, RoundedCornerShape(7.dp))
                    .clickable { if (i != chosen) onPick(i) },
                contentAlignment = Alignment.Center,
            ) { SegmentLabel(text, rgb(t.text)) }
        }
    }
}

/** Calls [onValue] with 0..1 along (or, [vertical], up) the box while it is dragged. */
private fun Modifier.dragValue(vertical: Boolean, onValue: (Float) -> Unit): Modifier = pointerInput(vertical) {
    val inset = 6f * density
    fun at(o: Offset): Float = if (vertical) {
        ((size.height - inset - o.y) / (size.height - 2 * inset)).coerceIn(0f, 1f)
    } else {
        ((o.x - inset) / (size.width - 2 * inset)).coerceIn(0f, 1f)
    }
    awaitEachGesture {
        val down = awaitFirstDown()
        onValue(at(down.position))
        drag(down.id) {
            onValue(at(it.position))
            it.consume()
        }
    }
}

/** A 4-unit track with a 12-unit thumb at [t] (0..1); [mirrored] fills from the right. */
@Composable
private fun Track(t: Float, vertical: Boolean, mirrored: Boolean, modifier: Modifier, onValue: (Float) -> Unit) {
    val change by rememberUpdatedState(onValue)
    Canvas(modifier.dragValue(vertical) { change(if (mirrored) 1f - it else it) }) {
        val u = density
        val inset = 6f * u
        val v = t.coerceIn(0f, 1f)
        val grey = rgb(Look.theme.cardTrack)
        val fill = rgb(Look.theme.sliderFill)
        if (vertical) {
            val x = size.width / 2
            val y = size.height - inset - (size.height - 2 * inset) * v
            drawRoundRect(grey, Offset(x - 2 * u, 0f), Size(4 * u, size.height), CornerRadius(2 * u))
            drawRoundRect(fill, Offset(x - 2 * u, y), Size(4 * u, size.height - y), CornerRadius(2 * u))
            drawCircle(fill, 6 * u, Offset(x, y))
        } else {
            val y = size.height / 2
            val pos = if (mirrored) 1f - v else v
            val x = inset + (size.width - 2 * inset) * pos
            drawRoundRect(grey, Offset(0f, y - 2 * u), Size(size.width, 4 * u), CornerRadius(2 * u))
            if (mirrored) {
                drawRoundRect(fill, Offset(x, y - 2 * u), Size(size.width - x, 4 * u), CornerRadius(2 * u))
            } else {
                drawRoundRect(fill, Offset(0f, y - 2 * u), Size(x, 4 * u), CornerRadius(2 * u))
            }
            drawCircle(fill, 6 * u, Offset(x, y))
        }
    }
}

/**
 * A popover card of [w] by [h] 14 above [anchorX], [anchorY] (a button's top middle), arrow down,
 * kept on a screen [screenW] by [screenH] (moved down onto the button, without its arrow, when
 * there's no room above: the core's placing; drawn smaller, all on it with it, where the screen less
 * its margins is narrower or shorter than the card: a phone's); a press beside it calls [onClose]
 * (none: the press goes on to what is under it).
 */
@Composable
fun CardAbove(
    screenW: Float,
    anchorX: Float,
    anchorY: Float,
    w: Float,
    h: Float,
    onClose: (() -> Unit)?,
    screenH: Float = Float.POSITIVE_INFINITY,
    content: @Composable (left: Float, top: Float) -> Unit,
) {
    val fit = popoverAboveFit(anchorX, anchorY, w, h, screenW, screenH)
    val k = fit.scale
    if (k >= 1f) {
        CardPlaced(fit.place, onClose, content)
        return
    }
    // the card and its arrow where the core put the smaller card; what's on it laid out at its own
    // size and drawn (and pressed) at the card's
    CardPlaced(fit.place, onClose) { left, top ->
        Box(Modifier.fillMaxSize().graphicsLayer { scaleX = k; scaleY = k; transformOrigin = TransformOrigin(0f, 0f) }) {
            content(left / k, top / k)
        }
    }
}

/**
 * A popover card where the core placed it ([place], in the screen's units), its arrow drawn where
 * the core says; a press beside it calls [onClose] (none: the press goes on to what is under it).
 */
@Composable
fun CardPlaced(place: PopoverPlace, onClose: (() -> Unit)?, content: @Composable (left: Float, top: Float) -> Unit) {
    val left = place.card.x
    val top = place.card.y
    val w = place.card.width
    val h = place.card.height
    val source = remember { MutableInteractionSource() }
    if (onClose != null) Box(Modifier.fillMaxSize().clickable(interactionSource = source, indication = null, onClick = onClose))
    Box(Modifier.offset(left.dp, top.dp).size(w.dp, h.dp).popoverCard().blockTouches())
    // the arrow, its base on the card's side facing the source
    val half = 13f
    val tipX = place.tipX
    val tipY = place.tipY
    if (place.arrow != ArrowPoints.NOWHERE) {
        val boxLeft = minOf(tipX, left) - 1f
        val boxTop = minOf(tipY, top) - 1f
        At(boxLeft, boxTop, maxOf(tipX, left + w) - boxLeft + 1f, maxOf(tipY, top + h) - boxTop + 1f) {
            Canvas(Modifier.fillMaxSize()) {
                val u = density
                fun pt(x: Float, y: Float) = Offset((x - boxLeft) * u, (y - boxTop) * u)
                val (a, b) = when (place.arrow) {
                    ArrowPoints.RIGHT -> pt(left + w - 1f, tipY - half) to pt(left + w - 1f, tipY + half)
                    ArrowPoints.LEFT -> pt(left + 1f, tipY - half) to pt(left + 1f, tipY + half)
                    ArrowPoints.UP -> pt(tipX - half, top + 1f) to pt(tipX + half, top + 1f)
                    else -> pt(tipX - half, top + h - 1f) to pt(tipX + half, top + h - 1f)
                }
                val tip = pt(tipX, tipY)
                drawPath(Path().apply {
                    moveTo(a.x, a.y)
                    lineTo(tip.x, tip.y)
                    lineTo(b.x, b.y)
                    close()
                }, rgb(Look.theme.background3))
            }
        }
    }
    content(left, top)
}

/** The onion skin popover, 455 by 473, above the onion button (smaller on a screen [screenW] by [screenH] too small for it). */
@Composable
fun OnionPopover(s: Session, vm: CanvasViewModel, screenW: Float, screenH: Float, anchorX: Float, anchorY: Float, onClose: () -> Unit) {
    val t = Look.theme
    val o = remember(vm.version) { s.onionSettings() }
    fun set(next: OnionSettings) {
        s.setOnionSettings(next)
        vm.changed()
    }
    CardAbove(screenW, anchorX, anchorY, 455f, 473f, onClose, screenH) { l, top ->
        val mid = 455f / 2f
        val grey = rgb(t.foreground).copy(alpha = 0.7f)
        At(l + 14f, top + 14f, 300f, 25f) { Box(Modifier.fillMaxSize(), contentAlignment = Alignment.CenterStart) { Label("Onion Skin", 20f, rgb(t.foreground), semibold = true) } }
        At(l + 14f, top + 51f, mid - 21f, 32f) {
            Segmented(listOf("Drawings", "Frames"), if (o.byFrames) 1 else 0, Modifier.fillMaxSize()) { set(o.copy(byFrames = it == 1)) }
        }
        At(l + mid + 7f, top + 51f, mid - 21f, 32f) {
            Segmented(listOf("Behind", "In Front"), if (o.inFront) 1 else 0, Modifier.fillMaxSize()) { set(o.copy(inFront = it == 1)) }
        }
        val what = if (o.byFrames) "Frames" else "Drawings"
        val sideW = mid - 32f - 14f
        At(l + 14f, top + 99f, sideW, 18f) {
            Row(Modifier.fillMaxSize(), verticalAlignment = Alignment.CenterVertically) {
                Label(o.before.toString(), 18f, rgb(t.foreground))
                Box(Modifier.weight(1f), contentAlignment = Alignment.CenterEnd) { Label("Previous $what", Look.sizes.onionLabel, grey) }
            }
        }
        At(l + mid + 32f, top + 99f, sideW, 18f) {
            Row(Modifier.fillMaxSize(), verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.weight(1f), contentAlignment = Alignment.CenterStart) { Label("Next $what", Look.sizes.onionLabel, grey) }
                Label(o.after.toString(), 18f, rgb(t.foreground))
            }
        }
        At(l + 14f, top + 120.5f, sideW, 20f) {
            Track(o.before.toFloat() / 5f, vertical = false, mirrored = true, modifier = Modifier.fillMaxSize()) { set(o.copy(before = (it * 5f).roundToInt().toUInt())) }
        }
        At(l + mid + 32f, top + 120.5f, sideW, 20f) {
            Track(o.after.toFloat() / 5f, vertical = false, mirrored = false, modifier = Modifier.fillMaxSize()) { set(o.copy(after = (it * 5f).roundToInt().toUInt())) }
        }
        At(l + mid - 25f, top + 105.5f, 50f, 50f) {
            IconButton(Icon.LOOP, on = o.looped, modifier = Modifier.fillMaxSize()) { set(o.copy(looped = !o.looped)) }
        }
        Box(Modifier.offset((l + 14f).dp, (top + 157f).dp).size((455f - 28f).dp, 2.dp).background(rgb(t.popoverBorder), RoundedCornerShape(1.dp)))
        At(l + 14f, top + 176f, 455f - 28f, 32f) {
            Segmented(listOf("Tinted", "Original Colors"), if (o.tinted) 0 else 1, Modifier.fillMaxSize()) { set(o.copy(tinted = it == 0)) }
        }
        At(l + 14f, top + 228f, 455f - 28f, 21f) { ColourStrip(o.beforeColour, o.afterColour) }
        At(l + 14f, top + 269f, 200f, 20f) { Box(Modifier.fillMaxSize(), contentAlignment = Alignment.CenterStart) { Label("Opacity", Look.sizes.onionLabel, grey) } }
        for (k in 0 until 5) {
            val d = 5 - k
            At(l + k * 42f, top + 300f, 40f, 110f) {
                Track(o.beforeOpacity.getOrElse(d - 1) { 0f }, vertical = true, mirrored = false, modifier = Modifier.fillMaxSize()) {
                    s.setOnionOpacity(-d, it)
                    vm.changed()
                }
            }
            At(l + 247f + k * 42f, top + 300f, 40f, 110f) {
                Track(o.afterOpacity.getOrElse(k) { 0f }, vertical = true, mirrored = false, modifier = Modifier.fillMaxSize()) {
                    s.setOnionOpacity(k + 1, it)
                    vm.changed()
                }
            }
        }
        At(l + mid - 20f, top + 370f, 40f, 40f) {
            Canvas(Modifier.fillMaxSize().clickable { set(o.copy(linked = !o.linked)) }) {
                drawIcon(if (o.linked) Icon.LINKED else Icon.UNLINKED, rgb(t.foreground).copy(alpha = 0.9f))
            }
        }
        // the out-of-peg buttons: a neighbour given a transform (to move it off its pegs) or put
        // back; the middle one turns out of pegs off, every neighbour back on its pegs
        for (k in 0 until 11) {
            val x = when {
                k < 5 -> k * 42f + 20f
                k == 5 -> mid
                else -> 247f + (k - 6) * 42f + 20f
            }
            val distance = k - 5
            val lit = when {
                distance == 0 -> o.pegsOn
                distance < 0 -> o.beforePegs.getOrElse(-distance - 1) { false }
                else -> o.afterPegs.getOrElse(distance - 1) { false }
            }
            At(l + x - 20f, top + 424f, 40f, 40f) {
                Canvas(Modifier.fillMaxSize().clickable {
                    s.toggleOnionPeg(distance)
                    vm.changed()
                }) {
                    // on its pegs a grey dot; off them the PegsOn icon
                    if (lit) drawIcon(Icon.PEGS_ON, rgb(t.foreground), rgb(t.background3))
                    else drawCircle(rgb(t.pegDot), Look.sizes.onionPegDot / 2f * density)
                }
            }
        }
    }
}

/** Each side's colour fading out toward the ends, over a checker. */
@Composable
private fun ColourStrip(before: UInt, after: UInt) {
    Canvas(Modifier.fillMaxSize()) {
        val u = density
        val sq = 6f * u
        clipRect {
            drawRoundRect(rgb(0x2A2A2Au), cornerRadius = CornerRadius(4 * u))
            var j = 0
            while (j * sq < size.height) {
                var i = j % 2
                while (i * sq < size.width) {
                    drawRect(Color.White.copy(alpha = 0.2f), Offset(i * sq, j * sq), Size(sq, sq))
                    i += 2
                }
                j++
            }
            val steps = 40
            val half = size.width / 2
            val w = half / steps
            for (k in 0 until steps) {
                val a = (k + 0.5f) / steps
                drawRect(rgb(before).copy(alpha = a), Offset(k * w, 0f), Size(w + 0.5f, size.height))
                drawRect(rgb(after).copy(alpha = a), Offset(size.width - (k + 1) * w, 0f), Size(w + 0.5f, size.height))
            }
        }
    }
}

/**
 * A menu card above ([anchorX], [anchorY]), arrow down, kept on a screen [screenW] by [screenH]:
 * [groups] of items and labels, [pad] at its ends and its labels [labelX] in (a menu of words alone
 * takes the core's for those).
 */
@Composable
fun <T> MenuAbove(
    screenW: Float,
    anchorX: Float,
    anchorY: Float,
    width: Float,
    groups: List<List<Pair<T, String>>>,
    onClose: () -> Unit,
    pad: Float = 8f,
    labelX: Float = 53f,
    screenH: Float = Float.POSITIVE_INFINITY,
    onPick: (T) -> Unit,
) {
    val place = popoverAbove(anchorX, anchorY, width, menuHeight(groups, pad), screenW, screenH)
    MenuPlaced(place, groups, onClose, pad, labelX, { null }, onPick)
}

/**
 * A timeline menu of [kind] from [source] (a row's header, a cell) on a screen [screenW] by
 * [screenH], placed by the core: [groups] of items and labels, separated by lines, each item's
 * [icon] before its label.
 */
@Composable
fun <T> TimelineMenu(
    kind: TimelineMenuKind,
    source: Bounds,
    screenW: Float,
    screenH: Float,
    width: Float,
    groups: List<List<Pair<T, String>>>,
    onClose: () -> Unit,
    icon: (T) -> Icon?,
    onPick: (T) -> Unit,
) {
    val place = timelineMenu(kind, source, width, menuHeight(groups, 8f), screenW, screenH)
    MenuPlaced(place, groups, onClose, 8f, 53f, icon, onPick)
}

/** A menu's height: [pad] at its ends, 38 a row, 9 between groups. */
private fun <T> menuHeight(groups: List<List<T>>, pad: Float): Float =
    2f * pad + groups.sumOf { it.size } * 38f + (groups.size - 1).coerceAtLeast(0) * 9f

/**
 * A menu's card where the core placed it: [groups] of items and labels, [pad] at its ends, its labels
 * [labelX] in, each item's [icon] (if it has one) in its box before the label, as the editor menu's.
 * A menu taller than its card (the core fits the card to a short screen) scrolls its rows in it,
 * from its top each time it opens.
 */
@Composable
private fun <T> MenuPlaced(
    place: PopoverPlace,
    groups: List<List<Pair<T, String>>>,
    onClose: () -> Unit,
    pad: Float,
    labelX: Float,
    icon: (T) -> Icon?,
    onPick: (T) -> Unit,
) {
    val t = Look.theme
    val z = Look.sizes
    val width = place.card.width
    val whole = menuHeight(groups, pad)
    CardPlaced(place, onClose) { left, top ->
        val scroll = rememberScrollState()
        val card = Modifier.offset(left.dp, top.dp).size(width.dp, place.card.height.dp).clipToBounds()
        Box(card.verticalScroll(scroll, enabled = whole > place.card.height + 0.5f)) {
            Box(Modifier.size(width.dp, whole.dp)) {
                var y = pad
                groups.forEachIndexed { g, items ->
                    if (g > 0) {
                        Box(Modifier.offset(0.dp, (y + 4f).dp).size(width.dp, 1.dp).background(rgb(t.separator)))
                        y += 9f
                    }
                    for ((item, text) in items) {
                        At(0f, y, width, 38f) {
                            Box(Modifier.fillMaxSize().clickable { onPick(item) }.padding(start = labelX.dp), contentAlignment = Alignment.CenterStart) {
                                Label(text, 16.5f, rgb(t.menuLabel))
                            }
                        }
                        icon(item)?.let { drawn ->
                            val side = z.editorMenuIcon
                            At(z.editorMenuIconX - side / 2f, y + 19f - side / 2f, side, side) {
                                Canvas(Modifier.fillMaxSize()) { drawIcon(drawn, rgb(t.menuLabel), rgb(t.background3)) }
                            }
                        }
                        y += 38f
                    }
                }
            }
        }
    }
}

/** A popover card at [card] with no arrow; a press beside it calls [onClose]. */
@Composable
private fun CardAt(card: io.github.artcraftandroid.tooncraft.core.Bounds, onClose: () -> Unit, content: @Composable (left: Float, top: Float) -> Unit) {
    val source = remember { MutableInteractionSource() }
    Box(Modifier.fillMaxSize().clickable(interactionSource = source, indication = null, onClick = onClose))
    Box(Modifier.offset(card.x.dp, card.y.dp).size(card.width.dp, card.height.dp).popoverCard().blockTouches())
    content(card.x, card.y)
}

/** The scenes popover, 320 wide, centred on the screen without an arrow: the title and add button, a row each. */
@Composable
fun ScenesPopover(s: Session, vm: CanvasViewModel, screenW: Float, screenH: Float, onClose: () -> Unit) {
    val t = Look.theme
    val scenes = remember(vm.version) { s.scenes() }
    val rowH = listLooks().sceneRow
    val card = io.github.artcraftandroid.tooncraft.core.scenesCard(screenW, screenH, scenes.names.size.toUInt())
    // the scenes: held and dragged to a new place, swiped left for Rename, Duplicate, Delete
    val drag = rememberListDrag(s, LayerList.SCENES)
    val view = drag.view()
    val out = drag.swipes()
    var renaming by remember { mutableStateOf<Int?>(null) }
    var text by remember { mutableStateOf("") }
    LaunchedEffect(vm.version) {
        val o = s.takeSwipeOutcome()
        if (o is SwipeOutcome.RenameScene) {
            renaming = o.index.toInt()
            text = scenes.names.getOrNull(o.index.toInt()) ?: ""
        }
    }
    val latestNames by rememberUpdatedState(scenes.names)
    val latestRenaming by rememberUpdatedState(renaming)
    // a scene's actions left out go back with the popover
    androidx.compose.runtime.DisposableEffect(Unit) { onDispose { s.closeSwipe(nowSeconds()) } }
    CardAt(card, onClose) { left, top ->
        At(left + 20f, top + 20f, 200f, 22f) { Box(Modifier.fillMaxSize(), contentAlignment = Alignment.CenterStart) { Label("Scenes", 20f, rgb(t.foreground), semibold = true) } }
        At(left + 320f - 56f, top + 6f, 50f, 50f) {
            IconButton(Icon.ADD, modifier = Modifier.fillMaxSize()) {
                s.addScene()
                vm.changed()
                onClose()
            }
        }
        val listTop = top + 62f
        val listH = rowH * scenes.names.size
        Box(
            Modifier.offset(left.dp, listTop.dp).size(320.dp, listH.dp).pointerInput(Unit) {
                listGestures(
                    s,
                    drag,
                    320f,
                    visible = { rowH * latestNames.size },
                    pick = { _, y -> (y / rowH).toInt().takeIf { y >= 0f && it < latestNames.size && it != latestRenaming } },
                    onChange = { vm.changed() },
                ) { i ->
                    s.selectScene(i.toUInt())
                    vm.changed()
                    onClose()
                }
            },
        )
        Window(left, listTop, 320f, listH) {
            scenes.names.forEachIndexed { i, name ->
                val held = view?.takeIf { it.index.toInt() == i }
                // its place stays empty while its picture is dragged
                if (held != null && !held.inPlace) return@forEachIndexed
                val open = i.toUInt() == scenes.open
                val y = listTop + drag.top(view, i, i * rowH)
                val (shift, actions) = drag.shift(view, out, i)
                ActionStrip(left, y, 320f, rowH, shift, actions)
                MovedRow(left + shift.coerceAtMost(0f), y, 320f, rowH, held?.scale ?: 1f, 1f) {
                    SceneRow(name, open, renaming == i, text, onText = { text = it }) {
                        // (the text is this row's while it is the one being renamed)
                        if (renaming == i) {
                            renaming = null
                            s.renameScene(i.toUInt(), text)
                            vm.changed()
                        }
                    }
                }
            }
        }
        view?.preview?.let { p ->
            val name = scenes.names.getOrNull(view.index.toInt()) ?: return@let
            MovedRow(left + p.x - 160f, listTop + p.y - p.height / 2f, 320f, p.height, 1f, p.alpha) {
                SceneRow(name, open = false, renaming = false, text = "", onText = {}) {}
            }
        }
    }
}

/**
 * A scene's row: its name (white on the accent while open), or the field renaming it, whose typing
 * is kept by [onEnd] when it ends (Done, a press outside it).
 */
@Composable
private fun SceneRow(name: String, open: Boolean, renaming: Boolean, text: String, onText: (String) -> Unit, onEnd: () -> Unit) {
    val t = Look.theme
    Box(Modifier.fillMaxSize().background(rgb(if (open) t.accent2 else t.background2)).padding(start = 20.dp), contentAlignment = Alignment.CenterStart) {
        if (!renaming) {
            Label(name, 15f, rgb(if (open) t.selectedForeground else t.icon))
        } else {
            val focus = remember { androidx.compose.ui.focus.FocusRequester() }
            LaunchedEffect(Unit) { focus.requestFocus() }
            EndCaretField(
                text,
                onValueChange = onText,
                singleLine = true,
                textStyle = androidx.compose.ui.text.TextStyle(color = rgb(t.foreground), fontSize = units(15f), fontFamily = Look.family),
                cursorBrush = androidx.compose.ui.graphics.SolidColor(rgb(t.accent1)),
                keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(imeAction = androidx.compose.ui.text.input.ImeAction.Done),
                modifier = Modifier.focusRequester(focus),
                onEnd = onEnd,
            )
        }
    }
}

/** The loop popover, 300 by 160, above the loop button: its Start and End fields typed into (a tap
 *  starts typing, Done or leaving the field keeps it), Normal or Boomerang. */
@Composable
fun LoopPopover(s: Session, vm: CanvasViewModel, screenW: Float, screenH: Float, anchorX: Float, anchorY: Float, onClose: () -> Unit) {
    val t = Look.theme
    val l = remember(vm.version) { s.loopSettings() }
    fun set(next: LoopSettings) {
        s.setLoopSettings(next)
        vm.changed()
    }
    CardAbove(screenW, anchorX, anchorY, 300f, 160f, onClose, screenH) { left, top ->
        val mid = 150f
        At(left + 16f, top + 16f, 250f, 22f) { Box(Modifier.fillMaxSize(), contentAlignment = Alignment.CenterStart) { Label("Loop", 20f, rgb(t.foreground), semibold = true) } }
        for (k in 0..1) {
            val start = k == 0
            val x = if (start) left + 12f else left + mid + 6f
            // unset, the start shows 0 and the end the clip's length
            val shown = remember(vm.version) { s.loopField(start) }
            var typed by remember { mutableStateOf<String?>(null) }
            fun commit() {
                val text = typed ?: return
                typed = null
                s.typeLoopField(start, text)
                vm.changed()
            }
            At(x, top + 60f, mid - 18f, 32f) {
                Row(
                    Modifier.fillMaxSize().background(rgb(t.row), RoundedCornerShape(7.dp))
                        .clickable { if (typed == null) typed = shown }
                        .padding(horizontal = 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Box(Modifier.weight(1f)) { Label(if (start) "Start" else "End", 14f, rgb(t.foreground).copy(alpha = 0.7f)) }
                    val text = typed
                    if (text == null) {
                        Label(shown, 16f, rgb(t.foreground))
                    } else {
                        val focus = remember { androidx.compose.ui.focus.FocusRequester() }
                        LaunchedEffect(Unit) { focus.requestFocus() }
                        EndCaretField(
                            text,
                            onValueChange = { typed = it },
                            singleLine = true,
                            textStyle = androidx.compose.ui.text.TextStyle(
                                color = rgb(t.foreground),
                                fontSize = units(16f),
                                fontFamily = Look.family,
                                textAlign = androidx.compose.ui.text.style.TextAlign.End,
                            ),
                            cursorBrush = androidx.compose.ui.graphics.SolidColor(rgb(t.accent1)),
                            keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(
                                keyboardType = androidx.compose.ui.text.input.KeyboardType.Number,
                                imeAction = androidx.compose.ui.text.input.ImeAction.Done,
                            ),
                            keyboardActions = androidx.compose.foundation.text.KeyboardActions(onDone = { commit() }),
                            modifier = Modifier.weight(1f).focusRequester(focus)
                                .onFocusLeft { if (typed != null) commit() },
                        )
                    }
                }
            }
        }
        At(left + 12f, top + 160f - 18f - 32f, 300f - 24f, 32f) {
            Segmented(listOf("Normal", "Boomerang"), if (l.boomerang) 1 else 0, Modifier.fillMaxSize()) { set(l.copy(boomerang = it == 1)) }
        }
    }
}

/** The easing popover above ([ax], [ay]) (the curves button): the picked key's curve kinds, its
 *  graph with the custom curve's points, the mode segments and the settings card. */
@Composable
fun EasingPopover(s: Session, vm: CanvasViewModel, w: Float, ax: Float, ay: Float, onClose: () -> Unit) {
    val view = remember(vm.version) { s.easing() }
    Scrim(onClose)
    if (view == null) {
        LaunchedEffect(Unit) { onClose() }
        return
    }
    val width = easingListW + (if (view.hasGraph) easingGraphW else 0f) + easingCardW
    // drawn smaller where the screen is narrower than it (a phone held upright), else whole
    val place = popoverOverFit(ax, ay, width, easingHeight, 14f, w)
    val k = place.scale
    Box(Modifier.fillMaxSize().graphicsLayer { scaleX = k; scaleY = k; transformOrigin = TransformOrigin(0f, 0f) }) {
        EasingCard(s, vm, view, place.left / k, place.top / k)
    }
}

private const val easingListW = 148f
private const val easingGraphW = 335f
private const val easingCardW = 235f
private const val easingHeight = 321f

/** The easing popover's card and all on it, its top left at ([left], [top]). */
@Composable
private fun EasingCard(s: Session, vm: CanvasViewModel, view: EasingView, left: Float, top: Float) {
    val t = Look.theme
    val looks = remember(view) { easingLooks(view) }
    val listW = easingListW
    val graphW = if (view.hasGraph) easingGraphW else 0f
    val width = listW + graphW + easingCardW
    val height = easingHeight
    Box(Modifier.offset(left.dp, top.dp).size(width.dp, height.dp).popoverCard().blockTouches())
    At(left + 26f, top + 14f, 160f, 25f) { Label("Easing Curve", 20f, rgb(t.foreground), semibold = true) }
    // the kinds (a tap on the chosen one opens its menu: Set as Default, Copy, Paste)
    val kinds = remember { easingKinds() }
    var menuAt by remember { mutableStateOf<Float?>(null) }
    val listScroll = rememberScrollState()
    val dens = androidx.compose.ui.platform.LocalDensity.current.density
    Box(Modifier.offset((left + 14f).dp, (top + 52f).dp).size(120.dp, 256.dp).verticalScroll(listScroll)) {
        Column {
            kinds.forEachIndexed { i, name ->
                val chosen = i.toUInt() == view.kind
                Box(
                    Modifier.size(120.dp, 30.dp).padding(horizontal = 1.dp, vertical = 2.dp)
                        .background(if (chosen) rgb(t.accent2) else Color.Transparent, RoundedCornerShape(5.6.dp))
                        .clickable {
                            if (chosen) {
                                menuAt = if (menuAt == null) top + 52f + i * 30f + 15f - listScroll.value / dens else null
                            } else {
                                s.setEasingKind(i.toUInt())
                                menuAt = null
                            }
                            vm.changed()
                        },
                    contentAlignment = Alignment.CenterStart,
                ) { Box(Modifier.padding(start = 13.dp)) { Label(name, 18f, rgb(if (chosen) t.selectedForeground else t.tabText)) } }
            }
        }
    }
    var x = left + listW
    if (view.hasGraph) {
        val sq = 212f
        At(x + 63f, top + 34f, sq, sq) {
            Canvas(
                Modifier.fillMaxSize().pointerInput(view.isCustom) {
                    if (!view.isCustom) return@pointerInput
                    awaitEachGesture {
                        val down = awaitFirstDown()
                        val c = s.easing()?.controls ?: return@awaitEachGesture
                        fun unit(o: Offset) = Offset(o.x / size.width, 1f - o.y / size.height)
                        val p = unit(down.position)
                        val first = (p - Offset(c[0], c[1])).getDistance() <= (p - Offset(c[2], c[3])).getDistance()
                        drag(down.id) {
                            val q = unit(it.position)
                            val now = s.easing()?.controls
                            if (now != null && now.size == 4) {
                                if (first) s.setEasingControls(q.x, q.y, now[2], now[3], view.overshoot) else s.setEasingControls(now[0], now[1], q.x, q.y, view.overshoot)
                                vm.changed()
                            }
                            it.consume()
                        }
                    }
                },
            ) {
                val u = density
                for (k in 1..3) {
                    val g = size.width * k / 4f
                    drawLine(rgb(t.graphGrid), Offset(g, 0f), Offset(g, size.height), u)
                    drawLine(rgb(t.graphGrid), Offset(0f, g), Offset(size.width, g), u)
                }
                drawRect(rgb(t.outline), style = Stroke(u))
                fun at(tx: Float, v: Float) = Offset(size.width * tx, size.height * (1f - v))
                val n = (view.curve.size - 1).coerceAtLeast(1)
                val path = Path()
                view.curve.forEachIndexed { i, v ->
                    val o = at(i.toFloat() / n, v)
                    if (i == 0) path.moveTo(o.x, o.y) else path.lineTo(o.x, o.y)
                }
                drawPath(path, rgb(t.curve), style = Stroke(u))
                for (end in listOf(at(0f, 0f), at(1f, 1f))) {
                    val d = 4 * u
                    val diamond = Path().apply {
                        moveTo(end.x, end.y - d)
                        lineTo(end.x + d, end.y)
                        lineTo(end.x, end.y + d)
                        lineTo(end.x - d, end.y)
                        close()
                    }
                    drawPath(diamond, rgb(t.curve))
                }
                if (view.isCustom && view.controls.size == 4) {
                    val c = view.controls
                    for ((from, knob) in listOf(at(0f, 0f) to at(c[0], c[1]), at(1f, 1f) to at(c[2], c[3]))) {
                        drawLine(rgb(t.secondaryLabel), from, knob, u)
                        drawCircle(rgb(t.curve), radius = 6 * u, center = knob, style = Stroke(2 * u))
                    }
                }
            }
        }
        // the preview: a dot rising through the curve's values, over and over, by the frames' clock (a
        // Compose animation stands still at its end while the system's animations are off: battery saver)
        var previewMs by remember { mutableLongStateOf(0L) }
        LaunchedEffect(view.kind, view.curve) {
            eachFrameMillis { previewMs = it }
        }
        val dotY = top + 34f + sq - easingPreviewAt(view, previewMs.toULong()) * sq
        val dot = looks.dot
        At(x + 63f + sq + looks.dotX - dot / 2f, dotY - dot / 2f, dot, dot) {
            Canvas(Modifier.fillMaxSize()) { drawCircle(rgb(t.accent2)) }
        }
        if (view.hasMode) {
            val modes = remember { easingModes() }
            Segmented(modes, view.mode.toInt(), Modifier.offset((x + 14f).dp, (top + 274f).dp).size(307.dp, 32.dp)) {
                s.setEasingMode(it.toUInt())
                vm.changed()
            }
        }
        x += graphW
    }
    // the settings card (as measured: 192 wide, as tall as its rows; the custom curve's holds its
    // presets too)
    val cardLeft = x + looks.cardX
    val cardTop = top + looks.cardTop
    val cw = looks.cardWidth
    val switchRow = 40f
    val rows = mutableListOf<Triple<String, String, Pair<Float, (Float) -> Unit>>>()
    // the setting each row's value types into (a tap on the value), in step with the rows
    val typedInto = mutableListOf<EasingSetting>()
    fun percent(v: Float) = "${(v * 100f).roundToInt()}%"
    fun countAt(v: UInt, most: UInt) = (v.toFloat() - 1f) / (maxOf(most, 2u).toFloat() - 1f)
    if (view.hasIntensity) {
        rows += Triple("Intensity", percent(view.intensity), view.intensity / view.mostIntensity to { v: Float -> s.setEasingSetting(EasingSetting.INTENSITY, v * view.mostIntensity) })
        typedInto += EasingSetting.INTENSITY
    }
    if (view.isBounce) {
        rows += Triple("Bounciness", percent(view.bounciness), view.bounciness to { v: Float -> s.setEasingSetting(EasingSetting.BOUNCINESS, v) })
        rows += Triple("First Bounce", percent(view.firstBounce), view.firstBounce to { v: Float -> s.setEasingSetting(EasingSetting.FIRST_BOUNCE, v) })
        typedInto += listOf(EasingSetting.BOUNCINESS, EasingSetting.FIRST_BOUNCE)
    }
    if (view.isLoop) {
        val most = view.mostLooped.toFloat()
        rows += Triple("Previous Keyframes", view.looped.toString(), countAt(view.looped, view.mostLooped) to { v: Float -> s.setEasingSetting(EasingSetting.PREVIOUS_KEYFRAMES, 1f + v * (most - 1f)) })
        typedInto += EasingSetting.PREVIOUS_KEYFRAMES
    } else {
        val most = view.mostStep.toFloat()
        rows += Triple("Step", view.step.toString(), countAt(view.step, view.mostStep) to { v: Float -> s.setEasingSetting(EasingSetting.STEP, 1f + v * (most - 1f)) })
        typedInto += EasingSetting.STEP
    }
    val cardH = looks.cardHeight
    Box(Modifier.offset(cardLeft.dp, cardTop.dp).size(cw.dp, cardH.dp).background(rgb(t.row), RoundedCornerShape(10.dp)))
    var y = cardTop + 14f
    // the custom curve's Allow Overshoot first
    if (view.isCustom) {
        At(cardLeft, y - 6f, cw, switchRow) {
            Box(Modifier.fillMaxSize().padding(horizontal = 14.dp)) {
                Box(Modifier.align(Alignment.CenterStart)) { Label("Allow Overshoot", 16f, rgb(t.foreground)) }
                Box(
                    Modifier.align(Alignment.CenterEnd).size(51.dp, 31.dp)
                        .background(rgb(if (view.overshoot) t.accent1 else t.toggleOff), RoundedCornerShape(15.5.dp))
                        .clickable {
                            s.setEasingOvershoot(!view.overshoot)
                            vm.changed()
                        },
                    contentAlignment = if (view.overshoot) Alignment.CenterEnd else Alignment.CenterStart,
                ) { Box(Modifier.padding(2.dp).size(27.dp).background(Color.White, RoundedCornerShape(13.5.dp))) }
            }
        }
        y += switchRow
    }
    for ((i, row) in rows.withIndex()) {
        val (label, shown, slider) = row
        val (at, onValue) = slider
        val setting = typedInto[i]
        At(cardLeft + 12f, y, cw - 25.5f, 16f) {
            Box(Modifier.fillMaxSize()) {
                Box(Modifier.align(Alignment.CenterStart)) { Label(label, 16f, rgb(t.foreground)) }
                // the value types (a tap on it): what was typed taken in its units
                val style = androidx.compose.ui.text.TextStyle(color = rgb(t.foreground), fontSize = units(16f), fontFamily = Look.family, textAlign = androidx.compose.ui.text.style.TextAlign.End)
                TypedValue(shown, style, { typed -> if (s.typeEasingSetting(setting, typed)) vm.changed() }, Modifier.align(Alignment.CenterEnd).size(80.dp, 16.dp)) {
                    Label(shown, 16f, rgb(t.foreground))
                }
            }
        }
        At(cardLeft + 14f, y + 14f, cw - 28f, 24f) {
            Canvas(
                Modifier.fillMaxSize().dragValue(false) { v ->
                    onValue(v)
                    vm.changed()
                },
            ) {
                val u = density
                val inset = 6 * u
                val cy = size.height / 2
                val tx = inset + (size.width - 2 * inset) * at.coerceIn(0f, 1f)
                drawRoundRect(rgb(t.sliderTrack), Offset(inset, cy - 2 * u), Size(size.width - 2 * inset, 4 * u), CornerRadius(2 * u))
                drawRoundRect(rgb(t.sliderFill), Offset(inset, cy - 2 * u), Size(tx - inset, 4 * u), CornerRadius(2 * u))
                drawCircle(rgb(t.sliderFill), radius = 9 * u, center = Offset(tx, cy))
            }
        }
        y += 56f
    }
    if (view.isCustom) {
        easingPresets().forEachIndexed { i, name ->
            At(cardLeft, y, cw, 30f) {
                Box(
                    Modifier.fillMaxSize().clickable {
                        s.setEasingPreset(i.toUInt())
                        vm.changed()
                    },
                    contentAlignment = Alignment.CenterStart,
                ) { Box(Modifier.padding(start = 14.dp)) { Label(name, 16f, rgb(t.foreground)) } }
            }
            y += 30f
        }
    }
    // the chosen kind's menu beside its row, its middle on the row's (menuAt), placed by the core
    val rowMiddle = menuAt
    if (rowMiddle != null) {
        val items = remember(vm.version) { s.easingMenu() }
        val z = Look.sizes
        val b = sideMenuCard(left + 134f, rowMiddle, 200f, items.size.toUInt())
        Box(Modifier.offset(b.x.dp, b.y.dp).size(b.width.dp, b.height.dp).popoverCard().blockTouches())
        items.forEachIndexed { k, a ->
            At(b.x, b.y + z.actionMenuPad + k * z.menuRow, b.width, z.menuRow) {
                Box(
                    Modifier.fillMaxSize().clickable {
                        s.easingAction(a)
                        menuAt = null
                        vm.changed()
                    }.padding(start = z.actionLabelX.dp),
                    contentAlignment = Alignment.CenterStart,
                ) { Label(easingActionLabel(a), 16f, rgb(t.foreground)) }
            }
        }
    }
}
