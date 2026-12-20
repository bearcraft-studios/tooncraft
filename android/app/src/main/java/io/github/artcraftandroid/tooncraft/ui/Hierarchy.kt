package io.github.artcraftandroid.tooncraft.ui

import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.drawscope.inset
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.artcraftandroid.tooncraft.canvas.CanvasViewModel
import io.github.artcraftandroid.tooncraft.core.HierarchyDragView
import io.github.artcraftandroid.tooncraft.core.HierarchyList
import io.github.artcraftandroid.tooncraft.core.HierarchyRow
import io.github.artcraftandroid.tooncraft.core.HierarchySizes
import io.github.artcraftandroid.tooncraft.core.Icon
import io.github.artcraftandroid.tooncraft.core.Session
import io.github.artcraftandroid.tooncraft.core.hierarchyHint
import io.github.artcraftandroid.tooncraft.core.hierarchyPulls
import io.github.artcraftandroid.tooncraft.core.hierarchySizes
import kotlin.math.floor

/** A row of the popover being held: the row, its list (0 the first, 1 the tree), and the pointer in the popover's units; [dragging] once it follows the pointer. */
private data class HeldRow(val id: ULong, val list: Int, val pointer: Offset, val dragging: Boolean)

/**
 * The Transform Hierarchy popover above ([anchorX], [anchorY]) (the hierarchy button's top
 * middle): the title, the two lists' labels, every row not in the scene's transform hierarchy and
 * the hierarchy's tree on its own ground (when empty its icon and hint). A row held a moment lifts
 * (one pulled sideways goes along at once) and can be dragged from one list to the other or within
 * the tree, the rows sliding to make room where it would land; where they show, where it lands and what that does are the core's.
 */
@Composable
fun HierarchyPopover(s: Session, vm: CanvasViewModel, screenW: Float, screenH: Float, anchorX: Float, anchorY: Float, onClose: () -> Unit) {
    val z = remember { hierarchySizes() }
    val lists = remember(vm.version) { s.hierarchyLists() }
    val latest by rememberUpdatedState(listOf(lists.all, lists.tree))
    val scroll = remember { mutableStateListOf(0f, 0f) }
    var held by remember { mutableStateOf<HeldRow?>(null) }
    // while a row is dragged: where the core puts the rows and where it would land
    var view by remember { mutableStateOf<HierarchyDragView?>(null) }
    val measurer = rememberTextMeasurer()
    // each row's top in its list (none: not drawn), sliding to where the core puts it
    val tops = HashMap<Pair<Int, ULong>, Float?>()
    listOf(lists.all, lists.tree).forEachIndexed { k, rows ->
        val placed = view?.let { if (k == 0) it.allTops else it.treeTops }
        rows.forEachIndexed { i, row ->
            key(k, row.id) {
                val target = if (placed != null) placed.getOrNull(i) else i * z.row
                val slid by animateFloatAsState(
                    target ?: (i * z.row),
                    tween((z.slideSeconds * 1000f).toInt(), easing = FastOutSlowInEasing),
                    label = "row",
                )
                tops[k to row.id] = if (target == null) null else slid
            }
        }
    }
    val lift by animateFloatAsState(
        if (held != null && held?.dragging == false) z.liftScale else 1f,
        tween((z.liftSeconds * 1000f).toInt(), easing = FastOutSlowInEasing),
        label = "lift",
    )
    CardAbove(screenW, anchorX, anchorY, z.width, z.height, onClose, screenH) { left, top ->
        Canvas(
            Modifier.offset(left.dp, top.dp).size(z.width.dp, z.height.dp).pointerInput(Unit) {
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false)
                    val u = density
                    fun units(o: Offset) = Offset(o.x / u, o.y / u)
                    val start = units(down.position)
                    val k = listAt(z, start) ?: return@awaitEachGesture
                    val rows = latest.getOrNull(k) ?: return@awaitEachGesture
                    val first = scroll[k]
                    val i = floor((start.y - z.listsTop + first) / z.row).toInt()
                    val row = rows.getOrNull(i)
                    down.consume()
                    // before the hold: moved past the slop it scrolls its list (1), or pulled sideways
                    // it takes the row along (3); let go, nothing (2)
                    var outcome = 0
                    var last = start
                    withTimeoutOrNull((z.hold * 1000f).toLong()) {
                        while (outcome == 0) {
                            val change = awaitPointerEvent().changes.firstOrNull { it.id == down.id }
                            if (change == null || !change.pressed) {
                                outcome = 2
                            } else {
                                change.consume()
                                last = units(change.position)
                                val moved = last - start
                                if (moved.getDistance() > z.holdSlop) outcome = if (hierarchyPulls(moved.x, moved.y, false)) 3 else 1
                            }
                        }
                    }
                    if (outcome == 2) return@awaitEachGesture
                    if (outcome == 1 || row == null) {
                        val most = (rows.size * z.row - (z.height - z.listsTop)).coerceAtLeast(0f)
                        while (true) {
                            val change = awaitPointerEvent().changes.firstOrNull { it.id == down.id } ?: break
                            if (!change.pressed) break
                            change.consume()
                            scroll[k] = (first - (units(change.position).y - start.y)).coerceIn(0f, most)
                        }
                        return@awaitEachGesture
                    }
                    // lifted: moved a little it follows the pointer, the core saying where the rows
                    // show and where it would land; let go it lands there (over the tree in it, over
                    // the first list from the tree out of the hierarchy; elsewhere nothing happens)
                    val from = last
                    held = HeldRow(row.id, k, from, dragging = outcome == 3)
                    fun list(n: Int) = if (n == 1) HierarchyList.TREE else HierarchyList.ALL
                    try {
                        while (true) {
                            val change = awaitPointerEvent().changes.firstOrNull { it.id == down.id } ?: break
                            change.consume()
                            val p = units(change.position)
                            val now = held ?: break
                            held = now.copy(pointer = p, dragging = now.dragging || (p - from).getDistance() > z.dragStart)
                            if (held?.dragging == true) {
                                val over = listAt(z, p)
                                val y = if (over != null) p.y - z.listsTop + scroll[over] else 0f
                                view = s.hierarchyDrag(row.id, list(k), over?.let { list(it) }, y, view?.hover)
                            }
                            if (!change.pressed) {
                                val drop = view?.hover?.drop
                                if (held?.dragging == true && drop != null) {
                                    s.hierarchyDrop(row.id, drop)
                                    vm.changed()
                                }
                                break
                            }
                        }
                    } finally {
                        held = null
                        view = null
                    }
                }
            },
        ) {
            val t = Look.theme
            val u = density
            val fg = rgb(t.foreground)
            fun text(value: String, size: Float, colour: Color, semibold: Boolean = false, width: Float? = null) = measurer.measure(
                value,
                TextStyle(color = colour, fontSize = (size / fontScale).sp, fontFamily = Look.family, fontWeight = if (semibold) FontWeight.SemiBold else FontWeight.Normal),
                constraints = if (width != null) Constraints(maxWidth = (width * u).toInt()) else Constraints(),
            )
            // each line of text centred in its height
            val title = text("Transform Hierarchy", z.titleSize, fg, semibold = true)
            drawText(title, topLeft = Offset(z.titleLeft * u, (z.titleTop + z.titleHeight / 2) * u - title.size.height / 2f))
            val grey = fg.copy(alpha = z.labelAlpha)
            for ((label, x) in listOf("All Layers" to z.titleLeft, "Hierarchy" to z.treeLabelLeft)) {
                val line = text(label, z.labelSize, grey)
                drawText(line, topLeft = Offset(x * u, (z.labelsTop + z.labelHeight / 2) * u - line.size.height / 2f))
            }
            // the tree's ground, its bottom right corner the card's
            val tree = Rect(z.allWidth * u, z.listsTop * u, size.width, size.height)
            val corner = CornerRadius(z.treeCorner * u)
            drawPath(Path().apply { addRoundRect(RoundRect(tree, CornerRadius.Zero, CornerRadius.Zero, corner, CornerRadius.Zero)) }, rgb(t.background2))
            val areas = listOf(Rect(0f, z.listsTop * u, z.allWidth * u, size.height), tree)
            val now = held
            for (k in 0..1) {
                val area = areas[k]
                val rows = if (k == 0) lists.all else lists.tree
                clipRect(area.left, area.top, area.right, area.bottom) {
                    // each where it slides to (the dragged row and what rides along under it nowhere)
                    rows.forEachIndexed { i, row ->
                        val rowTop = tops[k to row.id] ?: return@forEachIndexed
                        val y = area.top + (rowTop - scroll[k]) * u
                        if (y > area.bottom || y + z.row * u < area.top) return@forEachIndexed
                        val mine = now != null && now.id == row.id && now.list == k
                        if (!mine) hierarchyRow(measurer, z, row, k == 1, area.left, y, area.width)
                    }
                }
            }
            // the empty tree: its icon over its hint, in the middle of its ground
            if (lists.tree.isEmpty()) {
                val mid = tree.center
                val tint = fg.copy(alpha = z.hintAlpha)
                val side = z.emptyIcon * u
                val cy = mid.y - z.emptyIconRise * u
                inset(mid.x - side / 2, cy - side / 2, size.width - mid.x - side / 2, size.height - cy - side / 2) {
                    drawIcon(Icon.HIERARCHY, tint, rgb(t.background2))
                }
                val hint = text(hierarchyHint(), z.hintSize, tint, width = z.hintWidth)
                drawText(hint, topLeft = Offset(mid.x - z.hintWidth * u / 2, mid.y - hint.size.height / 2f))
            }
            // the held row: lifted in its place, or its own size under the pointer, over the rest
            if (now != null) {
                val area = areas[now.list]
                val rows = if (now.list == 0) lists.all else lists.tree
                val i = rows.indexOfFirst { it.id == now.id }
                val row = rows.getOrNull(i)
                if (row != null) {
                    if (now.dragging) {
                        val x = now.pointer.x * u - area.width / 2
                        val y = (now.pointer.y - z.row / 2) * u
                        hierarchyRow(measurer, z, row, now.list == 1, x, y, area.width)
                    } else {
                        val y = area.top + (i * z.row - scroll[now.list]) * u
                        scale(lift, pivot = Offset(area.left + area.width / 2, y + z.row * u / 2)) {
                            hierarchyRow(measurer, z, row, now.list == 1, area.left, y, area.width)
                        }
                    }
                }
            }
        }
    }
}

/** Which of the popover's lists [p] (the popover's units) is over: 0 the first, 1 the tree, none above them or outside. */
private fun listAt(z: HierarchySizes, p: Offset): Int? = when {
    p.y < z.listsTop || p.y > z.height || p.x < 0f || p.x > z.width -> null
    p.x < z.allWidth -> 0
    else -> 1
}

/** A row of either list at [x], [y] (pixels), [w] wide: its ground from its indent (in the tree, the tree's row ground round it), the tree's arrow, and its name. */
private fun DrawScope.hierarchyRow(measurer: TextMeasurer, z: HierarchySizes, r: HierarchyRow, tree: Boolean, x: Float, y: Float, w: Float) {
    val t = Look.theme
    val u = density
    val h = z.row * u
    if (tree) drawRect(rgb(t.hierarchyTreeGround), Offset(x, y), Size(w, h))
    val gx = x + r.indent * u
    val ground = rgb(t.hierarchyRow)
    drawRoundRect(ground, Offset(gx, y), Size(w - r.indent * u, h), CornerRadius(z.rowRadius * u))
    val ink = rgb(t.foreground)
    if (tree) {
        val side = z.arrowBox * u
        val cx = gx + z.arrowX * u
        val cy = y + h / 2 - z.arrowRise * u
        inset(cx - side / 2, cy - side / 2, size.width - cx - side / 2, size.height - cy - side / 2) {
            drawIcon(Icon.HIERARCHY_ARROW, ink, ground)
        }
    }
    // the name where the core puts it, ending in an ellipsis where its room runs out
    val nameX = x + r.nameLeft * u
    val name = measurer.measure(
        r.name,
        TextStyle(color = ink, fontSize = (z.nameSize / fontScale).sp, fontFamily = Look.family),
        overflow = TextOverflow.Ellipsis,
        softWrap = false,
        maxLines = 1,
        constraints = Constraints(maxWidth = (r.nameRoom * u).toInt().coerceAtLeast(1)),
    )
    clipRect(gx, y, x + w, y + h) {
        drawText(name, topLeft = Offset(nameX, y + h / 2 - name.size.height / 2f))
    }
}

/** A transform row's one cell from [x0] to [x1] (pixels) at the row whose top is [y], [h] tall: the patterned cells' ground, and on it our tree glyph once a tile from the cell's left, at the pattern's alpha. */
fun DrawScope.transformCell(x0: Float, x1: Float, y: Float, h: Float) {
    val t = Look.theme
    val z = Look.sizes
    val p = patternSizes
    val u = density
    val ground = rgb(t.cameraCell)
    drawRoundRect(ground, Offset(x0, y), Size(x1 - x0, h), CornerRadius(z.cellRadius * u))
    if (p.patternWidth <= 0f) return
    val tile = p.patternWidth * u
    val glyph = rgb(t.foreground).copy(alpha = p.patternAlpha)
    val box = z.cameraGlyphBox * u
    clipRect(maxOf(x0, 0f), y, minOf(x1, size.width), y + h) {
        var k = floor((maxOf(0f, -x0)) / tile).toInt()
        while (x0 + k * tile < minOf(x1, size.width)) {
            val cx = x0 + (k + 0.5f) * tile
            val cy = y + p.patternHeight * u / 2
            inset(cx - box / 2, cy - box / 2, size.width - cx - box / 2, size.height - cy - box / 2) {
                drawIcon(Icon.HIERARCHY, glyph, ground)
            }
            k++
        }
    }
}

/** The popover's measures (a transform row's pattern among them), read once. */
private val patternSizes: HierarchySizes by lazy { hierarchySizes() }
