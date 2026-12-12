package io.github.artcraftandroid.tooncraft.ui

import android.graphics.Bitmap
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.preferKeepClear
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.focus.focusRequester
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.drawscope.inset
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import io.github.artcraftandroid.tooncraft.core.KeyLabelRelease
import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.material3.Text
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.artcraftandroid.tooncraft.canvas.CanvasViewModel
import io.github.artcraftandroid.tooncraft.core.Bounds
import io.github.artcraftandroid.tooncraft.core.timelineFollow
import io.github.artcraftandroid.tooncraft.core.timelineScrollKept
import io.github.artcraftandroid.tooncraft.core.CellInfo
import io.github.artcraftandroid.tooncraft.core.MadePicture
import io.github.artcraftandroid.tooncraft.core.PictureKey
import io.github.artcraftandroid.tooncraft.core.keptPictures
import io.github.artcraftandroid.tooncraft.core.GridCell
import io.github.artcraftandroid.tooncraft.core.GridView
import io.github.artcraftandroid.tooncraft.core.GridWindow
import io.github.artcraftandroid.tooncraft.core.GroupLoop
import io.github.artcraftandroid.tooncraft.core.Icon
import io.github.artcraftandroid.tooncraft.core.KeyRowInfo
import io.github.artcraftandroid.tooncraft.core.LayerList
import io.github.artcraftandroid.tooncraft.core.RowInfo
import io.github.artcraftandroid.tooncraft.core.Session
import io.github.artcraftandroid.tooncraft.core.StripPicture
import io.github.artcraftandroid.tooncraft.core.Thumbnail
import io.github.artcraftandroid.tooncraft.core.HeaderLift
import io.github.artcraftandroid.tooncraft.core.TimelineInfo
import io.github.artcraftandroid.tooncraft.core.cellWidth
import io.github.artcraftandroid.tooncraft.core.currentFrameBox
import io.github.artcraftandroid.tooncraft.core.drawingCellStrip
import io.github.artcraftandroid.tooncraft.core.drawingMarks
import io.github.artcraftandroid.tooncraft.core.fitPicture
import io.github.artcraftandroid.tooncraft.core.frameX
import io.github.artcraftandroid.tooncraft.core.gridLooks
import io.github.artcraftandroid.tooncraft.core.groupCellStrip
import io.github.artcraftandroid.tooncraft.core.paperCell
import io.github.artcraftandroid.tooncraft.core.RulerTap
import io.github.artcraftandroid.tooncraft.core.markerInfoAnchor
import io.github.artcraftandroid.tooncraft.core.markerLooks
import io.github.artcraftandroid.tooncraft.core.markerStrip
import io.github.artcraftandroid.tooncraft.core.loopBand
import io.github.artcraftandroid.tooncraft.core.rulerHeight
import io.github.artcraftandroid.tooncraft.core.labelGap
import io.github.artcraftandroid.tooncraft.core.rulerMarks
import io.github.artcraftandroid.tooncraft.core.rulerNumbersTop
import io.github.artcraftandroid.tooncraft.core.bottomBarFit
import io.github.artcraftandroid.tooncraft.core.sceneButtonWidth
import io.github.artcraftandroid.tooncraft.core.timelineHeaderSided
import io.github.artcraftandroid.tooncraft.core.timelineHeaderOnButton
import io.github.artcraftandroid.tooncraft.core.listIndent
import io.github.artcraftandroid.tooncraft.core.listLooks
import io.github.artcraftandroid.tooncraft.core.rowsScroll
import java.nio.ByteBuffer
import kotlinx.coroutines.delay

/** The drawings' thumbnails as bitmaps, made again only when a drawing (or the size) changes. */
/** A selected cell with grips: a drawing's (or a group of rows' cell's, [group]: grips alone, no ring) [id], first frame and length. */
private class Grip(val id: ULong, val start: UInt, val length: UInt, val group: Boolean = false)

/** The selected cells with grips, each with its row's place in [tl]'s rows: the chosen drawing, those selected beside it, and a selected group of rows' cell. */
private fun gripCells(tl: TimelineInfo): List<Pair<Int, Grip>> = tl.rows.flatMapIndexed { i, r ->
    val cells = r.cells.filter { it.selected || it.secondary }.map { i to Grip(it.id, it.start, it.length) }
    if (r.groupSelected) {
        val end = maxOf(if (r.spanEnd == 0u) tl.length else r.spanEnd, r.spanStart)
        cells + (i to Grip(r.id, r.spanStart, end - r.spanStart + 1u, group = true))
    } else {
        cells
    }
}

/**
 * The pictures along drawings' and groups of rows' cells. The core makes them away from this
 * thread: a cell lacking its picture (or showing an older one) asks for it and shows what it had
 * meanwhile; [keep] takes those made. Kept by what they show, the least recently drawn let go past
 * the core's bound.
 */
private class Thumbs {
    private companion object {
        /** How many cells' layouts are kept (a pinch of the frames lays each at many widths). */
        const val KEPT_STRIPS = 256
    }

    /** Moves on as pictures come: the timeline's drawing reads it, so it draws again. */
    var arrived by mutableIntStateOf(0)

    private val kept = object : LinkedHashMap<PictureKey, Pair<ULong, ImageBitmap?>>(64, 0.75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<PictureKey, Pair<ULong, ImageBitmap?>>) =
            size > keptPictures().toInt()
    }

    fun drawing(s: Session, row: Int, cell: CellInfo, frame: UInt): ImageBitmap? =
        picture(s, PictureKey.Drawing(row.toUInt(), cell.id, frame), cell.version)

    fun group(s: Session, row: RowInfo, frame: UInt): ImageBitmap? =
        picture(s, PictureKey.Group(row.index, frame), row.groupVersion)

    /** What a drawing's cell is laid from: its length, its frames' width and what the timeline tells of it. */
    private data class StripKey(val length: UInt, val fw: Float, val clear: Boolean, val heldFrom: UInt)

    private val strips = HashMap<StripKey, List<StripPicture>>()

    /** The pictures along drawing [cell]'s cell, its frames [fw] wide: asked of the core (which needs no session for them) once for each length, width and look, so drawing the cells waits for nothing. */
    fun strip(cell: CellInfo, fw: Float): List<StripPicture> {
        val key = StripKey(cell.length, fw, cell.clear, cell.heldFrom)
        strips[key]?.let { return it }
        if (strips.size >= KEPT_STRIPS) strips.clear()
        return drawingCellStrip(cell.length, fw, cell.clear, cell.heldFrom).also { strips[key] = it }
    }

    /** What a group's cell is laid from: its frames, its frames' width and how it repeats. */
    private data class GroupStripKey(val start: UInt, val end: UInt, val fw: Float, val looping: GroupLoop?)

    private val groupStrips = HashMap<GroupStripKey, List<StripPicture>>()

    /** The pictures along group [row]'s cell, over frames to [end] (the scene's length unless bounded), its frames [fw] wide: asked of the core (which needs no session for them) once for each span, width and loop, so drawing the cells waits for nothing. */
    fun groupStrip(row: RowInfo, end: UInt, fw: Float): List<StripPicture> {
        val key = GroupStripKey(row.spanStart, end, fw, row.groupLoop)
        groupStrips[key]?.let { return it }
        if (groupStrips.size >= KEPT_STRIPS) groupStrips.clear()
        return groupCellStrip(row.spanStart, end, fw, row.groupLoop).also { groupStrips[key] = it }
    }

    private fun picture(s: Session, key: PictureKey, version: ULong): ImageBitmap? {
        // (read while drawing: the timeline draws again as pictures come)
        if (arrived < 0) return null
        val had = kept[key]
        if (had?.first != version) s.wantPicture(key, version)
        return had?.second
    }

    /** Keeps the pictures the core made. */
    fun keep(made: List<MadePicture>) {
        if (made.isEmpty()) return
        for (m in made) kept[m.key] = m.version to m.picture?.let(::bitmap)
        arrived++
    }

    /** A picture from the core as a bitmap: its pixels are premultiplied RGBA, as a bitmap keeps them. */
    private fun bitmap(t: Thumbnail): ImageBitmap {
        val bitmap = Bitmap.createBitmap(t.width.toInt(), t.height.toInt(), Bitmap.Config.ARGB_8888)
        bitmap.copyPixelsFromBuffer(ByteBuffer.wrap(t.pixels))
        return bitmap.asImageBitmap()
    }
}

/**
 * The timeline: the header with the transport, and when expanded the frame ruler, the rows (the
 * layer column and the drawings' cells) and the bottom bar.
 */
@Composable
fun Timeline(
    s: Session,
    vm: CanvasViewModel,
    w: Float,
    top: Float,
    height: Float,
    sourceTl: TimelineInfo,
    renamingRow: Pair<Int, String>?,
    onRenamed: () -> Unit,
    onFps: () -> Unit,
    onSettings: (Popover, Float, Float) -> Unit,
    onRowMenu: (Int, Float, Float) -> Unit,
    onKeyRowMenu: (Float, Float) -> Unit,
    onCellMenu: (Int, Float, Float) -> Unit,
    hierarchyOpen: Boolean,
    onHierarchy: () -> Unit,
    onHierarchyButton: (Offset) -> Unit,
    curvesOpen: Boolean = false,
    onCursorMenu: (Float, Float) -> Unit = { _, _ -> },
    onMarkerInfo: (UInt, Float, Float) -> Unit = { _, _, _ -> },
    pendingInfo: Pair<UInt, Boolean>? = null,
    onInfoAnchor: (Float, Float) -> Unit = { _, _ -> },
    hiddenTrackIds: Set<ULong> = emptySet(),
) {
    // This is a display-only filter. The source timeline and its animation/key data are untouched.
    val hiddenTrackIndexes = remember(sourceTl, hiddenTrackIds) {
        sourceTl.rows.filter { it.id in hiddenTrackIds }.map { it.index }.toSet()
    }
    val tl = remember(sourceTl, hiddenTrackIds) {
        sourceTl.copy(rows = sourceTl.rows.filterNot { it.id in hiddenTrackIds })
    }
    val t = Look.theme
    val z = Look.sizes
    Box(Modifier.offset(0.dp, top.dp).size(w.dp, height.dp).background(rgb(t.background2)).blockTouches())
    Header(s, vm, w, top, height, sourceTl, onFps, onSettings)
    if (!tl.expanded) return
    val rulerTop = top + z.timelineHeader
    // with frame markers the ruler is taller: a strip of them over its numbers
    val hasMarkers = tl.markers.isNotEmpty()
    val rulerH = rulerHeight(hasMarkers)
    val numbersTop = rulerNumbersTop(hasMarkers)
    val rowsTop = rulerTop + rulerH
    val bottomTop = top + height - z.timelineBottom
    var scroll by remember { mutableFloatStateOf(0f) }
    // the frames glide on sideways after a drag let go while moving (a press stops them)
    val glideScope = rememberCoroutineScope()
    val glide = remember { Glide() }
    // the rows' area scrolls up and down once they don't fit (past the cap)
    var vscroll by remember { mutableFloatStateOf(0f) }
    val thumbs = remember { Thumbs() }
    // the pictures the core makes, taken as they come
    LaunchedEffect(s) {
        while (true) {
            thumbs.keep(s.takePictures())
            delay(if (s.picturesPending()) 16L else 100L)
        }
    }
    val measurer = rememberTextMeasurer()
    // the open clip's own frame width (the gestures read it as it is now: a pinch changes it)
    val frameWidth = tl.frameWidth
    val latestFrameWidth by rememberUpdatedState(frameWidth)
    // the current frame changed (stepped, the start or end button, played) or the timeline first
    // shows: the core says where the frames go to keep it in view (paged once it is wholly out)
    var followed by remember { mutableStateOf<UInt?>(null) }
    if (followed != tl.frame) {
        scroll = timelineFollow(tl.frame, frameWidth, scroll, w - z.layerColumn, tl.length, followed == null)
        followed = tl.frame
    }
    val latest by rememberUpdatedState(tl)
    val rowCount = tl.rows.size + 1
    // keyframe mode: the property rows of each row whose properties show (the selected one's, or
    // every row's), under it, pushing the rows below down
    val keys = remember(vm.version, tl.keyframeMode) { if (tl.keyframeMode) s.keyRows() else emptyList() }
    val tops = remember(tl) { rowTops(tl, z.timelineRow, z.keyRow) }
    val sourceTops = remember(sourceTl) { rowTops(sourceTl, z.timelineRow, z.keyRow) }
    // Convert the compressed display position back to the full timeline's row coordinates for
    // the core's cel/key hit-testing. Hidden rows still exist in the document and in the core.
    val mapRowsY: (Float) -> Float = { y ->
        val displayIndex = tops.indexOfLast { y >= it }.coerceIn(0, tl.rows.size)
        val displayTop = tops[displayIndex]
        val sourceIndex = if (displayIndex < tl.rows.size) {
            sourceTl.rows.indexOfFirst { it.id == tl.rows[displayIndex].id }.coerceAtLeast(0)
        } else sourceTl.rows.size
        sourceTops[sourceIndex] + (y - displayTop)
    }
    val mapSourceY: (Float) -> Float = { y ->
        val sourceIndex = sourceTops.indexOfLast { y >= it }.coerceIn(0, sourceTl.rows.size)
        val sourceTop = sourceTops[sourceIndex]
        val displayIndex = if (sourceIndex < sourceTl.rows.size) {
            tl.rows.indexOfFirst { it.id == sourceTl.rows[sourceIndex].id }.takeIf { it >= 0 } ?: tl.rows.size
        } else tl.rows.size
        tops[displayIndex] + (y - sourceTop)
    }
    val rowTop = { i: Int -> tops.getOrElse(i) { 0f } }
    val keyLines = (0..tl.rows.size).sumOf { linesUnder(tl, it) }
    val rowsVisible = (bottomTop - rowsTop).coerceAtLeast(0f)
    // the layer column: the rows' headers where a drag puts them; a press held on one lifts it to
    // drag it elsewhere (the eyes, a name being typed and the property labels take their own presses,
    // over the column's). A drag held near the rows' top or bottom scrolls them as far as the core
    // says, kept after
    val drag = rememberListDrag(s, LayerList.ROWS)
    val view = drag.view()
    val vs = rowsScroll(view?.scrolled ?: vscroll, rowCount.toUInt(), keyLines.toUInt(), rowsVisible)
    SideEffect { view?.scrolled?.let { vscroll = it } }
    val latestVs by rememberUpdatedState(vs)
    val latestRowsSpan by rememberUpdatedState(Triple(rowCount, keyLines, rowsVisible))
    val scrollRows = { d: Float ->
        val (n, k, v) = latestRowsSpan
        vscroll = rowsScroll(latestVs + d, n.toUInt(), k.toUInt(), v)
    }
    val out = drag.swipes()
    val headerTop = { i: Int -> drag.top(view, i, rowTop(i)) }
    val cellBelow = { i: Int -> linesUnder(tl, i) * z.keyRow }
    val latestHeaders by rememberUpdatedState(List(tl.rows.size) { headerTop(it) })
    val latestRenamingRow by rememberUpdatedState(renamingRow?.first?.let { r -> tl.rows.indexOfFirst { it.index.toInt() == r } })
    val deepest = tl.rows.maxOfOrNull { it.depth } ?: 0u
    val indent = { i: Int -> tl.rows.getOrNull(i)?.let { listIndent(it.depth, deepest, z.layerColumn) } ?: 0f }
    val latestVisible by rememberUpdatedState(bottomTop - rowsTop)
    val latestRowsTop by rememberUpdatedState(rowsTop)
    Box(
        Modifier.offset(0.dp, rowsTop.dp).size(z.layerColumn.dp, (bottomTop - rowsTop).coerceAtLeast(0f).dp).pointerInput(hiddenTrackIds) {
            val pickRow: (Float, Float) -> Int? = { _, y ->
                latestHeaders.indexOfFirst { y >= it && y < it + z.timelineRow }
                    .takeIf { it >= 0 && it != latestRenamingRow }
            }
            if (hiddenTrackIds.isEmpty()) {
                listGestures(
                    s,
                    drag,
                    z.layerColumn,
                    visible = { latestVisible },
                    pick = pickRow,
                    onChange = { vm.changed() },
                    scrolled = { latestVs },
                    onScroll = scrollRows,
                ) { i ->
                    val row = latest.rows.getOrNull(i) ?: return@listGestures
                    if (row.selected) {
                        onRowMenu(row.index.toInt(), 110f, latestRowsTop + (latestHeaders.getOrNull(i) ?: 0f))
                    } else {
                        s.selectLayer(row.index)
                        vm.changed()
                    }
                }
            } else {
                // While rows are hidden, keep tap-to-select and vertical scrolling available.
                // Reordering is paused so hidden rows cannot distort the core's full-list drag indices.
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false)
                    val u = density
                    val index = pickRow(down.position.x / u, down.position.y / u + latestVs)
                        ?: return@awaitEachGesture
                    down.consume()
                    var lastY = down.position.y
                    var total = 0f
                    var scrolling = false
                    val slop = viewConfiguration.touchSlop
                    while (true) {
                        val change = awaitPointerEvent().changes.firstOrNull { it.id == down.id } ?: break
                        val dy = change.position.y - lastY
                        lastY = change.position.y
                        total += dy
                        if (!scrolling && kotlin.math.abs(total) > slop) {
                            scrolling = true
                            scrollRows(-total / u)
                        } else if (scrolling) {
                            scrollRows(-dy / u)
                        }
                        change.consume()
                        if (!change.pressed) {
                            if (!scrolling) {
                                val row = latest.rows.getOrNull(index)
                                if (row != null) {
                                    if (row.selected) {
                                        onRowMenu(row.index.toInt(), 110f, latestRowsTop + (latestHeaders.getOrNull(index) ?: 0f))
                                    } else {
                                        s.selectLayer(row.index)
                                    }
                                    vm.changed()
                                }
                            }
                            break
                        }
                    }
                }
            }
        },
    )
    // the rows inside the rows' area (scrolled; none over the bottom bar)
    Window(0f, rowsTop, w, rowsVisible) {
        for (i in 0 until rowCount) {
            val y = rowsTop + headerTop(i) - vs
            if (y >= bottomTop || y + z.timelineRow + cellBelow(i) <= rowsTop) continue
            // what is inside a dragged group rides along unseen
            if (view?.riding?.contains(i.toUInt()) == true) continue
            val held = view?.takeIf { it.index.toInt() == i }
            // its place stays empty while its picture is dragged
            if (held != null && !held.inPlace) continue
            // swiped: the row moved right over the strip behind it, or left off its actions
            val (swipe, actions) = drag.shift(view, out, i)
            if (swipe > 0f) SwipeStrip(indent(i), y, swipe, z.timelineRow)
            ActionStrip(0f, y, z.layerColumn, z.timelineRow, swipe, actions)
            MovedRow(swipe, y, z.layerColumn, z.timelineRow + cellBelow(i), held?.scale ?: 1f, 1f) {
                RowCell(s, vm, i, tl, keys, indent(i), live = held == null || (held.scale == 1f && swipe == 0f), renamingRow = renamingRow, onRenamed = onRenamed, onKeyMenu = { ky -> onKeyRowMenu(z.keyInset + 110f, y + ky) }, onPaperMenu = { onRowMenu(tl.paperIndex.toInt(), 110f, y) })
            }
        }
    }
    view?.preview?.let { p ->
        // shrinking into a group's row: the row at its size, scaled down
        val k = (p.width / z.layerColumn).coerceIn(0.001f, 1f)
        val i = view.index.toInt()
        MovedRow(p.x - z.layerColumn / 2f, rowsTop + p.y - vs - p.height / k / 2f, z.layerColumn, p.height / k, k, p.alpha) {
            RowCell(s, vm, i, tl, keys, indent(i), live = false, renamingRow = null, onRenamed = {})
        }
        CountBadge(p.x + p.width / 2f, rowsTop + p.y - vs - p.height / 2f, view.count)
    }

    // the ruler and the cells: the grid's presses go to the core, which says what they do (a tap on
    // the ruler picks its frame, a drag on it scrolls)
    val cellsWidth = w - z.layerColumn
    // every scroll of the frames stops at the content's end: the scene's frames (or those in view)
    // and room for 40 more (the core's reach)
    val latestLength by rememberUpdatedState(tl.length)
    val latestCellsWidthNow by rememberUpdatedState(cellsWidth)
    fun kept(v: Float) = timelineScrollKept(v, latestFrameWidth, latestLength, latestCellsWidthNow)
    LaunchedEffect(tl.length, frameWidth, cellsWidth) { scroll = kept(scroll) }
    var gridClock by remember { mutableDoubleStateOf(nowSeconds()) }
    var gridPointer by remember { mutableStateOf<Offset?>(null) }
    val gridView: GridView? = remember(gridClock, vm.version) { s.gridView(gridClock) }
    val latestWindow by rememberUpdatedState(GridWindow(scroll, cellsWidth, bottomTop - rowsTop))
    val unit = LocalDensity.current.density
    val fontScale = LocalDensity.current.fontScale
    // the markers' strip: their comments measured here, laid out by the core from what the timeline
    // told of them (the session not asked: a scroll or a frame played never waits for it)
    val markerWidths = remember(tl.markers, fontScale) { markerTextWidths(measurer, tl.markers, unit, fontScale) }
    val markerViews = remember(tl.markers, frameWidth, scroll, markerWidths, cellsWidth) { markerStrip(tl.markers, markerWidths, frameWidth, scroll, cellsWidth) }
    val markerLooks = remember(Look.light) { markerLooks(Look.light) }
    val latestRulerH by rememberUpdatedState(rulerH)
    val latestWidths by rememberUpdatedState(markerWidths)
    val latestViews by rememberUpdatedState(markerViews)
    val latestNumbersTop by rememberUpdatedState(numbersTop)
    val latestRulerTop by rememberUpdatedState(rulerTop)
    val latestCellsWidth by rememberUpdatedState(cellsWidth)
    // a marker Set Marker just made: its info points at it once laid out
    LaunchedEffect(pendingInfo, markerViews) {
        val (i, first) = pendingInfo ?: return@LaunchedEffect
        val v = markerViews.firstOrNull { it.index == i } ?: return@LaunchedEffect
        val a = markerInfoAnchor(v.hit, cellsWidth, first)
        onInfoAnchor(z.layerColumn + a[0], rulerTop + a[1])
    }
    LaunchedEffect(gridView != null) {
        var last = nowSeconds()
        while (gridView != null) {
            withFrameNanos { gridClock = it / 1e9 }
            val v = s.gridView(gridClock) ?: break
            val dt = (gridClock - last).coerceIn(0.0, 0.1).toFloat()
            last = gridClock
            // near the sides the grid scrolls by itself, the pointer staying put
            if (v.autoScroll != 0f) {
                scroll = kept(scroll + v.autoScroll * dt)
                // (the core measures the press against the part shown)
                s.gridScrolled(scroll)
                gridPointer?.let { p ->
                    val before = s.revision()
                    s.gridMove(p.x / unit + scroll, mapRowsY(p.y / unit - latestRulerH + latestVs), gridClock)
                    if (s.revision() != before) vm.changed()
                }
            }
        }
    }
    Canvas(
        Modifier.offset(z.layerColumn.dp, rulerTop.dp).size(cellsWidth.dp, (bottomTop - rulerTop).dp)
            .pointerInput(Unit) {
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false)
                    val u = density
                    glide.stop()
                    val speed = DragSpeed()
                    val glideOn = { glide.start(glideScope, speed.velocity()) { d -> scroll = kept(scroll + d) } }
                    if (down.position.y / u < latestRulerH) {
                        // the ruler: a tap reaches the play cursor (its menu), a marker (its info) or
                        // a frame (the core goes there); a drag scrubs, the playhead following the
                        // finger frame by frame (heard as scrubbing is), the timeline staying put; a
                        // drag once it has gone ten units across, however long it was held before
                        val press = RulerPress(down.position.x, u)
                        while (true) {
                            val change = awaitPointerEvent().changes.firstOrNull { it.id == down.id } ?: break
                            change.consume()
                            if (!change.pressed) {
                                if (!press.scrubbing) {
                                    val x = down.position.x / u
                                    when (val tap = s.rulerTap(x, down.position.y / u, latestFrameWidth, scroll, latestCellsWidth, latestWidths)) {
                                        is RulerTap.Cursor -> {
                                            val tab = currentFrameBox(frameX(latest.frame, latestFrameWidth, scroll), latestFrameWidth, 0f)
                                            onCursorMenu(z.layerColumn + tab.x + tab.width / 2f, latestRulerTop + latestNumbersTop)
                                        }
                                        is RulerTap.Marker -> latestViews.firstOrNull { it.index == tap.index }?.let { v ->
                                            val a = markerInfoAnchor(v.hit, latestCellsWidth, false)
                                            onMarkerInfo(tap.index, z.layerColumn + a[0], latestRulerTop + a[1])
                                        }
                                        is RulerTap.Frame -> {}
                                    }
                                    vm.changed()
                                }
                                break
                            }
                            if (press.move(change.position.x)) {
                                s.rulerScrub(change.position.x / u, latestFrameWidth, scroll)
                                vm.changed()
                            }
                        }
                        return@awaitEachGesture
                    }
                    // the cells: the core says what a press does (a selected cell's grip moved
                    // retimes it, following the finger until it lifts; held, a cell lifts; moved
                    // elsewhere, the frames scroll)
                    val grid = { p: Offset -> Pair(p.x / u + scroll, mapRowsY(p.y / u - latestRulerH + latestVs)) }
                    val (x, y) = grid(down.position)
                    s.gridPress(x, y, latestFrameWidth, latestWindow, nowSeconds())
                    down.consume()
                    gridPointer = down.position
                    gridClock = nowSeconds()
                    var ended = false
                    try {
                        while (true) {
                            val event = awaitPointerEvent()
                            val fingers = event.changes.filter { it.pressed }
                            // a second finger: the two pinch the frames (the press under the first
                            // is called off), until one lifts; then nothing until all have
                            if (fingers.size >= 2 && s.timelinePinchBegin()) {
                                event.changes.forEach { it.consume() }
                                gridPointer = null
                                val (ia, ib) = fingers[0].id to fingers[1].id
                                val spread = (fingers[0].position - fingers[1].position).getDistance().coerceAtLeast(1f)
                                while (true) {
                                    val e = awaitPointerEvent()
                                    e.changes.forEach { it.consume() }
                                    val a = e.changes.firstOrNull { it.id == ia }
                                    val b = e.changes.firstOrNull { it.id == ib }
                                    if (a == null || b == null || !a.pressed || !b.pressed) break
                                    val middle = (a.position.x + b.position.x) / 2f / u
                                    val scale = (a.position - b.position).getDistance() / spread
                                    scroll = kept(s.timelinePinch(scale, middle, scroll, nowSeconds()))
                                    vm.changed()
                                }
                                s.timelinePinchEnd()
                                s.gridCancel(nowSeconds())
                                ended = true
                                gridClock = nowSeconds()
                                vm.changed()
                                while (true) {
                                    val e = awaitPointerEvent()
                                    e.changes.forEach { it.consume() }
                                    if (e.changes.none { it.pressed }) break
                                }
                                break
                            }
                            val change = event.changes.firstOrNull { it.id == down.id } ?: break
                            change.consume()
                            gridPointer = change.position
                            val (mx, my) = grid(change.position)
                            // (a grip dragged retimes as the finger goes: the cells are read again)
                            val before = s.revision()
                            s.gridMove(mx, my, nowSeconds())
                            if (s.revision() != before) vm.changed()
                            val scrolling = s.gridView(nowSeconds())?.scrolling == true
                            if (scrolling) {
                                val dx = (change.position.x - change.previousPosition.x) / u
                                scroll = kept(scroll - dx)
                                s.gridScrolled(scroll)
                                scrollRows(-(change.position.y - change.previousPosition.y) / u)
                                speed.moved(change.uptimeMillis, -dx)
                            }
                            gridClock = nowSeconds()
                            if (!change.pressed) {
                                ended = true
                                if (scrolling) glideOn()
                                val menu = s.gridRelease(nowSeconds())
                                gridPointer = null
                                gridClock = nowSeconds()
                                vm.changed()
                                if (menu != null) {
                                    val fw = latestFrameWidth
                                    val cx = z.layerColumn + frameX(menu.frame, fw, scroll) + (fw - 1f) / 2f
                                    // a transform row's cell: its own menu; a property row: the key menu
                                    val row = menu.cellMenu
                                    val sourceRowPosition = sourceTops.indexOfLast { menu.y >= it }.coerceIn(0, sourceTl.rows.size)
                                    val sourceRowTop = sourceTops[sourceRowPosition]
                                    val displayRowPosition = if (sourceRowPosition < sourceTl.rows.size) {
                                        tl.rows.indexOfFirst { it.id == sourceTl.rows[sourceRowPosition].id }.takeIf { it >= 0 } ?: tl.rows.size
                                    } else tl.rows.size
                                    val my = rowsTop + tops[displayRowPosition] + (menu.y - sourceRowTop) - latestVs
                                    when {
                                        row != null -> onCellMenu(row.toInt(), cx, my)
                                        menu.keyMenu -> onSettings(Popover.KEY_MENU, cx, my)
                                        else -> onSettings(Popover.DRAWING_MENU, cx, my)
                                    }
                                }
                                break
                            }
                        }
                    } finally {
                        // the system took the press away
                        if (!ended) {
                            s.gridCancel(nowSeconds())
                            gridPointer = null
                            gridClock = nowSeconds()
                            vm.changed()
                        }
                    }
                }
            },
    ) {
        drawCells(s, tl, thumbs, measurer, scroll, vs, frameWidth, keys, gridView, rulerH, numbersTop, mapSourceY, hiddenTrackIndexes)
        drawMarkerStrip(markerViews, markerLooks, measurer)
    }

    BottomBar(s, vm, w, bottomTop, sourceTl, hierarchyOpen, curvesOpen, onAdd = { onSettings(Popover.ADD_ROW_MENU, 22f, bottomTop) }, onCurves = { x -> onSettings(Popover.EASING, x, bottomTop) }, onHierarchy = onHierarchy, onHierarchyButton = onHierarchyButton)
}

/** The lines keyframe mode's property rows take under row [i] (the paper's after the last). */
private fun linesUnder(tl: TimelineInfo, i: Int): Int = (tl.rows.getOrNull(i)?.keyLines ?: tl.paperKeyLines).toInt()

/** Each row's top (the paper's after the last): the rows above it and their property rows. */
private fun rowTops(tl: TimelineInfo, row: Float, keyRow: Float): List<Float> {
    var y = 0f
    return (0..tl.rows.size).map { i ->
        val top = y
        y += row + linesUnder(tl, i) * keyRow
        top
    }
}

/**
 * Row [i]'s header (the paper's after the last), inside a box its cell's size, and in keyframe mode
 * its property rows' labels under it (those of [keys] in its block); [live], its eye, name field and
 * labels work (else it is the lifted row or its picture).
 */
@Composable
private fun RowCell(
    s: Session,
    vm: CanvasViewModel,
    i: Int,
    tl: TimelineInfo,
    keys: List<KeyRowInfo>,
    indent: Float,
    live: Boolean,
    renamingRow: Pair<Int, String>?,
    onRenamed: () -> Unit,
    onKeyMenu: (Float) -> Unit = {},
    onPaperMenu: () -> Unit = {},
) {
    val t = Look.theme
    val z = Look.sizes
    val row = tl.rows.getOrNull(i)
    // (the paper's row at its place after the last)
    val index = row?.index ?: tl.paperIndex
    // the paper's row is selected as the rows are
    val selected = row?.selected ?: tl.paperSelected
    val ground = if (selected) t.rowSelected else if (row?.secondary == true) t.rowSecondary else t.row
    val under = rgb(ground)
    val ink = rgb(inkOn(ground))
    // the row's rounded box, on the third background, starts past its groups' indent; a masked
    // row's arrow, a group's triangle and folder go before its name
    var shift = indent
    // the paper's header: a tap selects its row, a second opens its menu (it can't be lifted; its
    // eye takes its own taps)
    val paperMenu by rememberUpdatedState(onPaperMenu)
    val paperTap = if (row == null && live) {
        Modifier.pointerInput(selected) {
            detectTapGestures {
                if (selected) {
                    paperMenu()
                } else {
                    s.selectPaper()
                    vm.changed()
                }
            }
        }
    } else {
        Modifier
    }
    Box(
        Modifier.size(z.layerColumn.dp, z.timelineRow.dp).then(paperTap).padding(start = indent.dp)
            .background(rgb(t.background3))
            .background(under, RoundedCornerShape(z.rowRadius.dp)),
    )
    if (row?.clipped == true) {
        ClipArrow(shift, 0f, z.timelineRow)
        shift += z.clipShift
    }
    if (row?.group == true) {
        Disclosure(shift, z.timelineRow, row.collapsed, ground, live) {
            s.setGroupCollapsed(LayerList.ROWS, row.index, !row.collapsed)
            vm.changed()
        }
        shift += z.groupShift
        At(14f + shift, (z.timelineRow - z.layerThumb) / 2f, z.layerThumb, z.layerThumb) {
            Canvas(Modifier.fillMaxSize()) { drawIcon(Icon.ACTION_GROUP, ink, under) }
        }
        shift += z.layerThumb + 6f
    }
    Box(
        Modifier.size(z.layerColumn.dp, z.timelineRow.dp).padding(start = (14f + shift).dp),
        contentAlignment = Alignment.CenterStart,
    ) {
        if (live && renamingRow != null && renamingRow.first == index.toInt()) {
            val focus = remember { androidx.compose.ui.focus.FocusRequester() }
            var text by remember { mutableStateOf(renamingRow.second) }
            EndCaretField(
                text,
                onValueChange = { text = it },
                singleLine = true,
                textStyle = TextStyle(color = ink, fontSize = units(15f), fontFamily = Look.family),
                cursorBrush = androidx.compose.ui.graphics.SolidColor(rgb(t.accent1)),
                keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(imeAction = androidx.compose.ui.text.input.ImeAction.Done),
                modifier = Modifier.focusRequester(focus),
                // kept when typing ends: Done, a press outside it
                onEnd = {
                    s.renameLayer(index, text)
                    onRenamed()
                    vm.changed()
                },
            )
            androidx.compose.runtime.LaunchedEffect(Unit) { focus.requestFocus() }
        } else {
            Label(row?.name ?: tl.paperName, 15f, ink)
        }
    }
    val visible = row?.visible ?: tl.backgroundVisible
    if (row != null) {
        RowMarkers(0f, 0f, z.timelineRow, row.locked, row.alphaLock, row.fillReference, row.guide, z.rowEyeX, row.visible, ground)
    } else {
        RowMarkers(0f, 0f, z.timelineRow, tl.paperLocked, false, false, false, z.rowEyeX, visible, ground)
    }
    // a sound row's speaker stands where the eye is
    val sound = row?.sound == true
    val eye = when {
        row != null && sound && row.muted -> Icon.SOUND_OFF
        sound -> Icon.SOUND_ON
        visible -> Icon.EYE
        else -> Icon.EYE_CLOSED
    }
    // the eye (or the speaker) is a quick button in the row's text colour
    val eyeColour = ink
    At(z.rowEyeX, (z.timelineRow - 38f) / 2f, 38f, 38f) {
        if (live) {
            RowIconButton(eye, eyeColour, under, Modifier.fillMaxSize()) {
                when {
                    row != null && sound -> s.setRowMuted(index, !row.muted)
                    row != null -> s.setLayerVisible(index, !visible)
                    else -> s.setBackgroundVisible(!visible)
                }
                vm.changed()
            }
        } else {
            Canvas(Modifier.fillMaxSize()) { drawIcon(eye, eyeColour, under) }
        }
    }
    if (keys.none { it.block == index }) return
    // a swipe on a property label: the label shown moved right while it follows the finger, and
    // going back after (frames kept coming meanwhile)
    var labelClock by remember { mutableDoubleStateOf(nowSeconds()) }
    val slide = remember(vm.version, labelClock) { s.keyLabelSlide(labelClock) }
    val sliding = slide != null
    LaunchedEffect(sliding) {
        while (sliding) {
            withFrameNanos { labelClock = it / 1e9 }
            if (s.keyLabelSlide(labelClock) == null) break
        }
    }
    // the property rows' labels (a tap picks the row, a second its menu; a swipe to the right puts
    // it among the selected rows or takes it out), each group's header on the line above its first
    // (a tap selects it with its rows, a second its menu; a swipe puts it alone among the selected
    // or takes it out)
    keys.forEachIndexed { k, key ->
        if (key.block != index) return@forEachIndexed
        val y = z.timelineRow + key.line.toInt() * z.keyRow
        key.header?.let { header ->
            val top = y - z.keyRow
            Box(Modifier.offset(0.dp, top.dp).size(z.keyInset.dp, z.keyRow.dp).background(rgb(t.keyStrip)))
            // swiped: the header moved right over the strip behind it
            val headerShift = slide?.takeIf { it.header && it.row.toInt() == k }?.offset ?: 0f
            if (headerShift > 0f) SwipeStrip(z.keyInset, top, headerShift, z.keyRow - 1f)
            val ground = when {
                key.headerSelected -> Modifier.background(rgb(t.rowSecondary), RoundedCornerShape(4.dp))
                headerShift > 0f -> Modifier.background(rgb(t.background2), RoundedCornerShape(4.dp))
                else -> Modifier
            }
            Box(
                Modifier.offset((z.keyInset + headerShift).dp, top.dp).size((z.layerColumn - z.keyInset).dp, (z.keyRow - 1f).dp)
                    .then(ground)
                    .then(if (live) Modifier.keyLabelInput(s, vm, k, true, top, onKeyMenu) else Modifier),
            )
            At(z.keyLabelX + headerShift, top, z.layerColumn - z.keyLabelX, z.keyRow) {
                Box(Modifier.fillMaxSize(), contentAlignment = Alignment.CenterStart) { Label(header, 13f, rgb(t.keyLabel), semibold = true) }
            }
        }
        Box(Modifier.offset(0.dp, y.dp).size(z.keyInset.dp, z.keyRow.dp).background(rgb(t.keyStrip)))
        // swiped: the label moved right over the strip behind it
        val shift = slide?.takeIf { !it.header && it.row.toInt() == k }?.offset ?: 0f
        if (shift > 0f) SwipeStrip(z.keyInset, y, shift, z.keyRow - 1f)
        Box(
            Modifier.offset((z.keyInset + shift).dp, y.dp).size((z.layerColumn - z.keyInset).dp, (z.keyRow - 1f).dp)
                .background(rgb(if (key.selected) t.rowSelected else t.row), RoundedCornerShape(4.dp))
                .then(if (live) Modifier.keyLabelInput(s, vm, k, false, y, onKeyMenu) else Modifier),
        )
        At(z.keyLabelX + shift, y, z.keyCrossX - z.keyLabelX, z.keyRow) {
            Box(Modifier.fillMaxSize(), contentAlignment = Alignment.CenterStart) { Label(key.label, 12f, rgb(if (key.selected) t.selectedForeground else t.keyLabel)) }
        }
        if (key.closable) {
            At(z.keyCrossX + shift, y, z.keyRow, z.keyRow - 1f) {
                Canvas(
                    Modifier.fillMaxSize().then(
                        if (live) {
                            Modifier.clickable {
                                s.hideKeyRow(k.toUInt())
                                vm.changed()
                            }
                        } else {
                            Modifier
                        },
                    ),
                ) { drawIcon(Icon.CROSS, rgb(t.keyLabel), rgb(t.row)) }
            }
        }
    }
}

private fun DrawScope.drawCells(s: Session, tl: TimelineInfo, thumbs: Thumbs, measurer: TextMeasurer, scroll: Float, vs: Float, fw: Float, keys: List<KeyRowInfo>, grid: GridView?, ruler: Float, numbersTop: Float, mapSourceY: (Float) -> Float, hiddenTrackIndexes: Set<UInt>) {
    val t = Look.theme
    val z = Look.sizes
    val u = density
    val rulerH = ruler * u
    val numbers = numbersTop * u
    val rowH = z.timelineRow * u
    // each row's top (the paper's after the last), its property rows pushing those below down
    val tops = rowTops(tl, z.timelineRow, z.keyRow)
    fun rowY(i: Int) = rulerH + tops.getOrElse(i) { 0f } * u
    drawRect(rgb(t.background0), topLeft = Offset(0f, rulerH), size = Size(size.width, size.height - rulerH))
    fun x(frame: UInt) = frameX(frame, fw, scroll) * u
    // the ruler: ticks at the boundaries (every fourth brighter; one band where they run together),
    // the numbers the core says centred (whole seconds on narrow frames, cut to their room), the
    // current tab with its own number
    // the loop's band over the numbers while it is on, behind them and the play cursor
    if (tl.looping) {
        val b = loopBand(tl.loopFirst, tl.loopLast, fw, scroll, tl.markers.isNotEmpty())
        drawRect(rgb(t.loopHighlight), topLeft = Offset(b.x * u, b.y * u), size = Size(b.width * u, b.height * u))
    }
    val marks = rulerMarks(fw, tl.fps, scroll, size.width / u)
    if (marks.band) drawRect(rgb(t.tick), topLeft = Offset(0f, rulerH - 10 * u), size = Size(size.width, 10 * u))
    for (f in marks.ticks) {
        // the current frame's tab covers its own tick and the next frame's
        if (f == tl.frame || f == tl.frame + 1u) continue
        val strong = (f - 1u) % 4u == 0u
        drawRoundRect(
            rgb(if (strong) t.tickStrong else t.tick),
            topLeft = Offset(x(f) - u, rulerH - 10 * u),
            size = Size(2 * u, 10 * u),
            cornerRadius = CornerRadius(u),
        )
    }
    // 14 interface units, whatever the system's font size
    fun measured(f: UInt, current: Boolean, room: Float?) = measurer.measure(
        f.toString(),
        TextStyle(
            color = rgb(if (current) t.background2 else t.icon),
            fontSize = (14f / fontScale).sp,
            fontFamily = Look.family,
            fontWeight = if (current) androidx.compose.ui.text.font.FontWeight.SemiBold else androidx.compose.ui.text.font.FontWeight.Normal,
        ),
        overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis,
        maxLines = 1,
        constraints = room?.let { androidx.compose.ui.unit.Constraints(maxWidth = (it * u).toInt().coerceIn(1, 100_000)) } ?: androidx.compose.ui.unit.Constraints(),
    )
    fun left(f: UInt, width: Int) = x(f) + fw * u / 2 - width / 2
    // the current frame's number, on its tab: the others keep clear of it
    val current = measured(tl.frame, true, null)
    val clearFrom = left(tl.frame, current.size.width) - labelGap() / 2 * u
    val clearTo = clearFrom + current.size.width + labelGap() * u
    for (f in marks.labels) {
        if (f == tl.frame) continue
        val text = measured(f, false, marks.labelRoom)
        val at = left(f, text.size.width)
        if (at < clearTo && at + text.size.width > clearFrom) continue
        drawText(text, topLeft = Offset(at, numbers + 15 * u - text.size.height / 2))
    }
    val tab = currentFrameBox(frameX(tl.frame, fw, scroll), fw, 0f)
    if (tab.x * u < size.width && (tab.x + tab.width) * u > 0f) {
        drawRoundRect(rgb(t.accent1), topLeft = Offset(tab.x * u, numbers), size = Size(tab.width * u, rulerH - numbers + 2 * u), cornerRadius = CornerRadius(4 * u))
        drawText(current, topLeft = Offset(left(tl.frame, current.size.width), numbers + 15 * u - current.size.height / 2))
    }
    val hidden = grid?.hidden.orEmpty()
    // the rows scrolled up by vs: what spans the area (the column, its tint) spans it scrolled too
    val shift = vs * u
    val areaTop = rulerH + shift
    val areaBottom = size.height + shift
    clipRect(0f, rulerH, size.width, size.height) { translate(top = -shift) {
        // the rows' cells (not those a drag shows elsewhere)
        tl.rows.forEachIndexed { i, row ->
            val y = rowY(i)
            if (row.camera) {
                // the camera's one cell over the scene, a camera in the middle of each frame
                val gx = x(1u)
                val gw = x(tl.length + 1u) - u - gx
                drawRoundRect(rgb(t.cameraCell), Offset(gx, y), Size(gw, rowH - u), CornerRadius(z.cellRadius * u))
                val box = z.cameraGlyphBox * u
                for (f in 0 until tl.length.toInt()) {
                    val cx = gx + (f + 0.5f) * fw * u
                    if (cx < -box || cx > size.width + box) continue
                    val cy = y + (rowH - u) / 2f - z.cameraGlyphRise * u
                    inset(cx - box / 2f, cy - box / 2f, size.width - cx - box / 2f, size.height - cy - box / 2f) {
                        drawIcon(Icon.CAMERA, rgb(t.cameraGlyph), rgb(t.cameraCell))
                    }
                }
            }
            if (row.transformLayer) {
                // a transform row's one cell over the scene, our pattern along it
                transformCell(x(1u), x(tl.length + 1u) - u, y, rowH - u)
            }
            if (row.video) {
                // a video row's one cell over its clip
                videoCell(x(1u), x(tl.length + 1u) - u, y, rowH - u, z.cellRadius * u, u, rgb(t.cameraCell), rgb(t.cameraGlyph))
            }
            if (row.group && row.id !in hidden) {
                // a group's one cell, over its frames (the scene's whole length unless bounded)
                val end = if (row.spanEnd == 0u) tl.length else row.spanEnd
                val gx = x(row.spanStart)
                val gw = x(maxOf(end, row.spanStart) + 1u) - u - gx
                drawRoundRect(rgb(t.foreground).copy(alpha = z.groupCellAlpha), Offset(gx, y), Size(gw, rowH - u), CornerRadius(z.cellRadius * u))
                stripPictures(thumbs.groupStrip(row, end, fw), gx, y, gw, rowH - u, 1f) { thumbs.group(s, row, it) }
            }
            for (cell in row.cells) {
                if (cell.id in hidden) continue
                if (row.sound) {
                    soundCell(s, cell.id, x(cell.start), y, cellWidth(cell.length, fw) * u, rowH - u)
                } else {
                    drawingCell(s, thumbs, row.index.toInt(), cell, x(cell.start), y, fw, 1f)
                }
            }
        }
        // a drag's cells: the dragged ones where they would land, those they push where they would go
        grid?.moved?.forEach { drawGridCell(s, tl, thumbs, it, x(it.start), rulerH + mapSourceY(it.top) * u, fw) }
        // the paper's row, to the clip's end
        // the property rows, each block's under its row: each selected one's band over the frames it
        // says, and the keys' diamonds (the selected ones tinted)
        run {
            val pressed = grid?.keyPress
            keys.forEachIndexed { k, row ->
                if (row.block in hiddenTrackIndexes) return@forEachIndexed
                val place = tl.rows.indexOfFirst { it.index == row.block }.takeIf { it >= 0 } ?: tl.rows.size
                val y = rowY(place) + rowH + row.line.toInt() * z.keyRow * u
                val bandX = x(row.spanStart)
                val bandW = cellWidth(row.spanLength, fw) * u
                // a selected header's band on its line, in the secondary accent
                if (row.headerSelected) {
                    drawRoundRect(rgb(t.rowSecondary), Offset(bandX, y - z.keyRow * u), Size(bandW, (z.keyRow - 1) * u), CornerRadius(4 * u))
                }
                if (row.selected) {
                    drawRoundRect(rgb(t.accent3), Offset(bandX, y), Size(bandW, (z.keyRow - 1) * u), CornerRadius(4 * u))
                }
                for (f in row.keys) {
                    val c = Offset(x(f) + (fw - 1) * u / 2, y + z.keyRow * u / 2)
                    // the key held down shrinks (and springs back), as the core says
                    val held = pressed?.takeIf { it.row.toInt() == k && it.frame == f }?.scale ?: 1f
                    val r = z.keyDiamond * u / 2 * held
                    val diamond = Path().apply {
                        moveTo(c.x, c.y - r)
                        lineTo(c.x + r, c.y)
                        lineTo(c.x, c.y + r)
                        lineTo(c.x - r, c.y)
                        close()
                    }
                    if (f in row.picked) {
                        drawPath(diamond, rgb(t.keyPicked))
                        drawPath(diamond, rgb(t.key), style = Stroke(1.5f * u))
                    } else {
                        drawPath(diamond, rgb(t.key))
                        drawPath(diamond, rgb(t.background2), style = Stroke(u))
                    }
                }
            }
        }
        // the paper: one rounded cell the row's height, to the clip's end
        if (tl.backgroundVisible) {
            val b = paperCell(frameX(1u, fw, scroll), tl.length, fw, 0f)
            drawRoundRect(rgb(tl.paperColour), Offset(b.x * u, rowY(tl.rows.size)), Size(b.width * u, b.height * u), CornerRadius(z.cellRadius * u))
        }
        // the current frame's column (the core's): accent sides down all of it, tinted between them
        // above and below the selected row, whose box is framed
        val col = currentFrameBox(frameX(tl.frame, fw, scroll), fw, 0f)
        val cx = col.x * u
        val cw = col.width * u
        val line = z.columnLine * u
        // the paper's row selected: framed as a row is
        val sel = tl.rows.indexOfFirst { it.selected }.takeIf { it >= 0 } ?: if (tl.paperSelected) tl.rows.size else -1
        val tint = { top: Float, bottom: Float ->
            if (bottom > top) {
                drawRect(Color.Black.copy(alpha = t.frameShade.toFloat() / 255f), Offset(cx + line, top), Size(cw - 2 * line, bottom - top))
                drawRect(rgb(t.accent1).copy(alpha = 0.4f), Offset(cx + line, top), Size(cw - 2 * line, bottom - top))
            }
        }
        if (sel >= 0) {
            val by = rowY(sel)
            tint(areaTop, by)
            tint(by + rowH, areaBottom)
            // the selected row's box: square, its sides the column's (the paper's row is framed
            // round its whole cell instead)
            if (!tl.paperSelected) {
                drawRect(rgb(t.accent1), Offset(cx + line / 2, by + line / 2), Size(cw - line, rowH - line), style = Stroke(line))
            }
        } else {
            tint(areaTop, areaBottom)
        }
        drawRect(rgb(t.accent1), Offset(cx, areaTop), Size(line, areaBottom - areaTop))
        drawRect(rgb(t.accent1), Offset(cx + cw - line, areaTop), Size(line, areaBottom - areaTop))
        if (tl.paperSelected) {
            val b = paperCell(frameX(1u, fw, scroll), tl.length, fw, 0f)
            drawRoundRect(
                rgb(t.accent1),
                Offset(b.x * u + line / 2, rowY(tl.rows.size) + line / 2),
                Size(b.width * u - line, b.height * u - line),
                CornerRadius(z.cellRadius * u - line / 2),
                style = Stroke(line),
            )
        }
        // the chosen drawing and those selected beside it: the core's marks (an accent outline round
        // the window its picture shows through, both edged dark, and grips on its ends to retime
        // them); a selected group of rows' cell: its grips
        for ((i, cell) in gripCells(tl).filter { it.second.id !in hidden }) {
            val by = rowY(i)
            if (cell.group) {
                val dx = x(cell.start)
                val dw = cellWidth(cell.length, fw) * u
                for (gx in listOf(dx + 4 * u, dx + dw - 8 * u)) {
                    drawRoundRect(rgb(t.retime), Offset(gx, by + rowH / 2 - 6.5f * u), Size(4 * u, 13 * u), CornerRadius(2 * u))
                }
                continue
            }
            drawingMarks(frameX(cell.start, fw, scroll), cellWidth(cell.length, fw), 0f).let { m ->
                val mLine = m.line * u
                val outer = CornerRadius((m.radius + m.line / 2) * u)
                fun box(b: Bounds) = Rect(b.x * u, by + b.y * u, (b.x + b.width) * u, by + (b.y + b.height) * u)
                val o = box(m.outline)
                val win = box(m.window)
                val band = Path().apply {
                    fillType = PathFillType.EvenOdd
                    addRoundRect(RoundRect(o, outer))
                    if (win.width > 0f) addRoundRect(RoundRect(win, outer))
                }
                drawPath(band, rgb(t.accent1))
                for (r in listOf(o, win).filter { it.width > mLine }) {
                    drawRoundRect(rgb(t.retime), Offset(r.left + mLine / 2, r.top + mLine / 2), Size(r.width - mLine, r.height - mLine), CornerRadius(m.radius * u), style = Stroke(mLine))
                }
                for (g in m.grips) drawRoundRect(rgb(t.retime), Offset(g.x * u, by + g.y * u), Size(g.width * u, g.height * u), CornerRadius(m.gripRadius * u))
            }
        }
        // the held cell grown in its place
        grid?.lifted?.let { c ->
            val cx = x(c.start)
            val cy = rulerH + mapSourceY(c.top) * u
            scale(c.scale, pivot = Offset(cx + cellWidth(c.length, fw) * u / 2, cy + rowH / 2)) {
                drawGridCell(s, tl, thumbs, c, cx, cy, fw)
            }
        }
        // the rectangle selecting drawings, in front of the cells
        grid?.selecting?.let { r ->
            val looks = gridLooks()
            drawRoundRect(
                rgb(t.accent1).copy(alpha = looks.boxAlpha),
                Offset((r.x - scroll) * u, rulerH + mapSourceY(r.y) * u),
                Size(r.width * u, (mapSourceY(r.y + r.height) - mapSourceY(r.y)) * u),
                CornerRadius(looks.boxRadius * u),
            )
        }
    } }
    // the picture following the pointer, past the cells too, with how many are dragged
    grid?.picture?.let { p ->
        val cw = cellWidth(p.cell.length, fw) * u
        val left = (p.x - scroll) * u - cw / 2
        val top = rulerH + mapSourceY(p.y) * u - rowH / 2 - shift
        drawGridCell(s, tl, thumbs, p.cell, left, top, fw)
        if (grid.count > 1u && p.cell.alpha > 0f) {
            val l = listLooks()
            drawCircle(rgb(l.countFill).copy(alpha = p.cell.alpha), l.countBadge * u / 2, Offset(left + cw, top))
            val style = TextStyle(color = Color.White.copy(alpha = p.cell.alpha), fontSize = (l.countText / fontScale).sp, fontFamily = Look.family)
            val text = measurer.measure(grid.count.toString(), style)
            drawText(text, topLeft = Offset(left + cw - text.size.width / 2, top - text.size.height / 2))
        }
    }
}

/** Drawing [cell] of row [row] with its top left at [x], [y] (pixels), at [alpha]: one rounded grey cell over its frames, the paper (the checker) under its first picture, and its pictures along it (an empty drawing's paper with nothing on it). */
private fun DrawScope.drawingCell(s: Session, thumbs: Thumbs, row: Int, cell: CellInfo, x: Float, y: Float, fw: Float, alpha: Float) {
    val u = density
    val rowH = Look.sizes.timelineRow * u
    val w = cellWidth(cell.length, fw) * u
    if (x > size.width || x + w < 0f) return
    drawRoundRect(rgb(Look.theme.cellHold), Offset(x, y), Size(w, rowH), CornerRadius(Look.sizes.cellRadius * u), alpha = alpha)
    val strip = thumbs.strip(cell, fw)
    val first = minOf((strip.firstOrNull()?.width ?: (fw - 1)) * u, w)
    checker(x, y, first, rowH, alpha)
    stripPictures(strip, x, y, w, rowH, alpha) { thumbs.drawing(s, row, cell, it) }
}

/** The pictures [strip] lays along a cell at [x], [y] (pixels), [w] × [h] (each place from the cell's left, its full height), each [image] gives for its frame fitted into its place, centred, cut at the cell's end, at [alpha]; those off the screen are skipped. */
private fun DrawScope.stripPictures(strip: List<StripPicture>, x: Float, y: Float, w: Float, h: Float, alpha: Float, image: (UInt) -> ImageBitmap?) {
    val u = density
    clipRect(x, y, x + w, y + h) {
        for (pic in strip) {
            val px = x + pic.x * u
            val pw = pic.width * u
            if (px > size.width || px + pw < 0f) continue
            val picture = image(pic.frame) ?: continue
            val fit = fitPicture(picture.width.toFloat(), picture.height.toFloat(), pw, h)
            if (fit.size < 4 || fit[2] < 1f || fit[3] < 1f) continue
            drawImage(
                picture,
                dstOffset = IntOffset((px + fit[0]).toInt(), (y + fit[1]).toInt()),
                dstSize = IntSize(fit[2].toInt(), fit[3].toInt()),
                alpha = alpha,
            )
        }
    }
}

/** A cell the grid draws away from its place (moved, lifted or following the pointer), its top left at [x], [y] (pixels). */
private fun DrawScope.drawGridCell(s: Session, tl: TimelineInfo, thumbs: Thumbs, cell: GridCell, x: Float, y: Float, fw: Float) {
    val u = density
    if (cell.group) {
        val z = Look.sizes
        val w = cellWidth(cell.length, fw) * u
        val h = (z.timelineRow - 1) * u
        drawRoundRect(rgb(Look.theme.foreground).copy(alpha = z.groupCellAlpha * cell.alpha), Offset(x, y), Size(w, h), CornerRadius(z.cellRadius * u))
        // its pictures go with it
        val row = tl.rows.firstOrNull { it.index == cell.row && it.group } ?: return
        val end = if (row.spanEnd == 0u) tl.length else row.spanEnd
        stripPictures(thumbs.groupStrip(row, end, fw), x, y, w, h, cell.alpha) { thumbs.group(s, row, it) }
        return
    }
    val row = tl.rows.firstOrNull { it.index == cell.row }
    if (row?.sound == true) {
        soundCell(s, cell.id, x, y, cellWidth(cell.length, fw) * u, (Look.sizes.timelineRow - 1) * u, cell.alpha)
        return
    }
    val info = row?.cells?.firstOrNull { it.id == cell.id } ?: return
    drawingCell(s, thumbs, cell.row.toInt(), info.copy(length = cell.length), x, y, fw, cell.alpha)
}

/** The paper under a drawing's first picture: a 5-unit checker of the light and dark squares (the light one first), its corners rounded as the cell's, at [alpha]. */
private fun DrawScope.checker(x: Float, y: Float, w: Float, h: Float, alpha: Float = 1f) {
    val t = Look.theme
    val sq = 5 * density
    val r = minOf(Look.sizes.cellRadius * density, w / 2, h / 2)
    // Settings' Checker Pattern in Thumbnails off: the plain paper
    if (!Look.checkerThumbnails) {
        drawRoundRect(rgb(t.thumbnailPaper), Offset(x, y), Size(w, h), CornerRadius(r), alpha = alpha)
        return
    }
    val rounded = Path().apply { addRoundRect(RoundRect(x, y, x + w, y + h, CornerRadius(r))) }
    drawRoundRect(rgb(t.checkerLight), Offset(x, y), Size(w, h), CornerRadius(r), alpha = alpha)
    clipPath(rounded) {
        var j = 0
        while (j * sq < h) {
            var i = (j + 1) % 2
            while (i * sq < w) {
                drawRect(rgb(t.checkerDark), Offset(x + i * sq, y + j * sq), Size(sq, sq), alpha = alpha)
                i += 2
            }
            j++
        }
    }
}

/**
 * A bar at ([x], [y]), [w] by [h], holding things [content] wide: when they don't fit it scrolls
 * sideways by [scroll]; [items] are placed from the content's left. [modifier] takes presses
 * before (and taps after) the items.
 */
@Composable
private fun ScrolledBar(x: Float, y: Float, w: Float, h: Float, content: Float, scroll: ScrollState, modifier: Modifier = Modifier, items: @Composable () -> Unit) {
    Box(Modifier.offset(x.dp, y.dp).size(w.dp, h.dp).then(modifier).horizontalScroll(scroll)) {
        Box(Modifier.size(maxOf(content, w).dp, h.dp)) { items() }
    }
}

/**
 * A press on the header handed to the core, which decides whether it drags the timeline's height:
 * held a tenth of a second beside the buttons, the timeline's top edge follows it (a press
 * [onButton] is the button's). [lift] keeps what the last press let go did (a press held opens no
 * menu). Places are the editor's: the header's [top] and the timeline's [bottom].
 */
private fun Modifier.headerDrag(
    s: Session,
    vm: CanvasViewModel,
    top: () -> Float,
    bottom: () -> Float,
    onButton: (Float) -> Boolean,
    lift: (HeaderLift) -> Unit,
): Modifier =
    pointerInput(s) {
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
            val d = density
            val at = { p: Offset -> p.x / d to top() + p.y / d }
            val (x0, y0) = at(down.position)
            s.timelineHeaderDown(x0, y0, top(), bottom(), down.uptimeMillis / 1000.0, onButton(x0))
            var dragging = false
            var done = false
            try {
                while (true) {
                    val e = awaitPointerEvent(PointerEventPass.Initial)
                    val c = e.changes.firstOrNull { it.id == down.id } ?: break
                    val (x, y) = at(c.position)
                    val time = c.uptimeMillis / 1000.0
                    if (!c.pressed) {
                        val l = s.timelineHeaderUp(x, y, time)
                        done = true
                        lift(l)
                        if (l.dragged || dragging) c.consume()
                        vm.changed()
                        break
                    }
                    if (s.timelineHeaderMove(x, y, time)) dragging = true
                    if (dragging) c.consume()
                    vm.changed()
                }
            } finally {
                if (!done) s.timelineHeaderCancel()
            }
        }
    }

@Composable
private fun Header(s: Session, vm: CanvasViewModel, w: Float, top: Float, height: Float, tl: TimelineInfo, onFps: () -> Unit, onSettings: (Popover, Float, Float) -> Unit) {
    val t = Look.theme
    val z = Look.sizes
    // the scene button as wide as its title (as drawn here) and the core's padding
    val measurer = rememberTextMeasurer()
    val titleStyle = TextStyle(fontSize = units(17f), fontFamily = Look.family)
    val titleW = measurer.measure(tl.sceneName, titleStyle).size.width / LocalDensity.current.density
    val sceneW = sceneButtonWidth(titleW)
    // left-handed, its ends change places
    val leftHanded = remember(vm.version) { s.appearance().leftHanded }
    val laid = remember(w, tl.hasEffects, titleW, leftHanded) { timelineHeaderSided(w, tl.hasEffects, titleW, leftHanded) }
    val xs = laid.xs
    // too narrow for its buttons, the header scrolls; popovers point at the buttons where they show
    val scroll = rememberScrollState()
    val density = LocalDensity.current.density
    val shown = { x: Float -> x - scroll.value / density }
    val b = z.headerButton
    // held, a press drags the timeline's height (the places it reads as they are now: the header
    // moves as the timeline grows); a quick tap beside the buttons opens the header's menu while the
    // timeline has a dragged height
    val latestTop by rememberUpdatedState(top)
    val latestBottom by rememberUpdatedState(top + height)
    var lastLift by remember { mutableStateOf<HeaderLift?>(null) }
    val openMenu by rememberUpdatedState(onSettings)
    // whether a press at x (as the header shows, scrolled) lands on one of its buttons
    val onButton by rememberUpdatedState { x: Float ->
        timelineHeaderOnButton(x + scroll.value / density, w, tl.hasEffects, titleW, leftHanded)
    }
    val pressed = Modifier
        .headerDrag(s, vm, { latestTop }, { latestBottom }, { x -> onButton(x) }) { lastLift = it }
        .pointerInput(s) {
            detectTapGestures { p ->
                // the tap's place on the header as it shows (outside its scroll)
                val x = p.x / density
                if (lastLift?.held != true && s.timelineHeaderMenu()) openMenu(Popover.TIMELINE_HEIGHT, x, latestTop + p.y / density)
            }
        }
    val items = listOf(
        Triple(Icon.PREVIOUS_FRAME, false) { s.previousFrame() },
        Triple(Icon.NEXT_FRAME, false) { s.nextFrame() },
        Triple(Icon.ONION, tl.onionSkin) { s.setOnionSkin(!tl.onionSkin) },
        Triple(Icon.LOOP, tl.looping) { s.setLooping(!tl.looping) },
        Triple(Icon.FAST_REVERSE, false) { s.fastReverse() },
        Triple(if (tl.playing) Icon.PAUSE else Icon.PLAY, false) { s.playPause() },
        Triple(Icon.FAST_FORWARD, false) { s.fastForward() },
    )
    ScrolledBar(0f, top, w, z.timelineHeader, laid.content, scroll, pressed) {
        items.forEachIndexed { i, (icon, on, action) ->
            // a long press on the onion skin or loop button opens its settings
            val settings: (() -> Unit)? = when (i) {
                2 -> { { onSettings(Popover.ONION, shown(xs[i] + b / 2f), top) } }
                3 -> { { onSettings(Popover.LOOP, shown(xs[i] + b / 2f), top) } }
                else -> null
            }
            At(xs[i], 0f, b, z.timelineHeader) {
                // the loop button lit in the loop's own highlight; the onion skin's in the
                // destructive red with a neighbour out of its pegs
                val lit = when {
                    i == 3 -> t.loopHighlight
                    i == 2 && tl.onionPegs -> Look.projects.alertDestructive
                    else -> t.highlight
                }
                IconButton(icon, on = on, modifier = Modifier.fillMaxSize(), lit = lit, onLongClick = settings) {
                    action()
                    vm.changed()
                }
            }
        }
        At(xs[7], 0f, sceneW, z.timelineHeader) {
            Box(Modifier.fillMaxSize().clickable { onSettings(Popover.SCENES, shown(xs[7] + sceneW / 2f), top) }, contentAlignment = Alignment.Center) {
                // a title past the button's most is cut in its middle
                Text(tl.sceneName, color = rgb(t.icon), fontSize = units(17f), fontFamily = Look.family, maxLines = 1, overflow = TextOverflow.MiddleEllipsis, softWrap = false)
            }
        }
        At(xs[8], 0f, z.fpsWidth, z.timelineHeader) {
            Box(Modifier.fillMaxSize().clickable(onClick = onFps), contentAlignment = Alignment.Center) { Label("${tl.fps} fps", 16.5f, rgb(t.icon)) }
        }
        // the eject: floating windows (a pen's shortcut button) are asked to keep off it
        At(xs[9], 0f, b, z.timelineHeader) {
            IconButton(if (tl.expanded) Icon.UN_EJECT else Icon.EJECT, modifier = Modifier.fillMaxSize().preferKeepClear()) {
                s.setTimelineExpanded(!tl.expanded)
                vm.changed()
            }
        }
        // FX: effects shown or not, once a layer has some (lit only while they show)
        if (tl.hasEffects && xs.size > 10) {
            At(xs[10], 0f, b, z.timelineHeader) {
                Box(
                    Modifier.fillMaxSize().clickable {
                        s.tapEffects()
                        vm.changed()
                    },
                    contentAlignment = Alignment.Center,
                ) {
                    if (tl.effectsLit) {
                        Box(Modifier.size(z.highlight.dp).background(rgb(t.highlight), RoundedCornerShape(z.highlightRadius.dp)))
                    }
                    Label("FX", 20f, rgb(if (tl.effectsLit) t.selectedForeground else t.icon), semibold = true)
                }
            }
        }
    }
}

@Composable
private fun BottomBar(
    s: Session,
    vm: CanvasViewModel,
    w: Float,
    top: Float,
    tl: TimelineInfo,
    hierarchyOpen: Boolean,
    curvesOpen: Boolean,
    onAdd: () -> Unit,
    onCurves: (Float) -> Unit,
    onHierarchy: () -> Unit,
    onHierarchyButton: (Offset) -> Unit,
) {
    val t = Look.theme
    val z = Look.sizes
    At(0f, top, 44f, 44f) {
        IconButton(Icon.ADD, modifier = Modifier.fillMaxSize()) { onAdd() }
    }
    // a key picked: the curves and the keyframe buttons; none while the camera, a transform row or
    // a video row is selected (they have no drawings); a sound row: Split Audio Clip where
    // Duplicate is, and Extend
    val picked = remember(vm.version, tl.keyframeMode) { tl.keyframeMode && s.keyPicked() }
    val noTexts = tl.paperSelected || tl.rows.any { it.selected && (it.camera || it.transformLayer || it.video) }
    val sound = tl.rows.any { it.selected && it.sound }
    val canSplit = remember(vm.version, sound) { sound && s.canSplitSound() }
    val fromRight = when {
        picked -> z.deleteKeyWidth + 20f + 40f + z.addKeyWidth
        noTexts -> 0f
        sound -> if (canSplit) 246f else 87f
        else -> 349f
    }
    // right of the layer column the bar scrolls when the texts at its right end would run into
    // its icons
    val fit = bottomBarFit(w, fromRight, z.barIconsEnd + if (picked) 44f else 0f)
    val scroll = rememberScrollState()
    val density = LocalDensity.current.density
    val left = z.layerColumn
    ScrolledBar(left, top, w - left, 44f, fit.content - left, scroll) {
        // places along the bar from the timeline's left; the texts from its right edge, moved clear
        val at = { x: Float -> x - left }
        val right = w + fit.shift - left
        At(at(220f), 0f, 44f, 44f) {
            IconButton(Icon.MAGNET, on = tl.magnetic, modifier = Modifier.fillMaxSize()) {
                s.setMagnetic(!tl.magnetic)
                vm.changed()
            }
        }
        // the Transform Hierarchy popover, pointing at its button where the bar shows it (told as the
        // bar scrolls, not read while composing)
        val barTop by rememberUpdatedState(top)
        val tell by rememberUpdatedState(onHierarchyButton)
        LaunchedEffect(scroll, density) {
            androidx.compose.runtime.snapshotFlow { scroll.value to barTop }.collect { (v, y) -> tell(Offset(264f + 22f - v / density, y)) }
        }
        At(at(264f), 0f, 44f, 44f) { IconButton(Icon.HIERARCHY, on = hierarchyOpen, modifier = Modifier.fillMaxSize()) { onHierarchy() } }
        At(at(308f), 0f, 44f, 44f) {
            IconButton(Icon.KEYFRAME, on = tl.keyframeMode, modifier = Modifier.fillMaxSize()) {
                s.setKeyframeMode(!tl.keyframeMode)
                vm.changed()
            }
        }
        val texts: List<Pair<Triple<String, Float, Float>, () -> Unit>> = when {
            picked -> {
                At(at(z.curvesX), 0f, 44f, 44f) {
                    IconButton(Icon.CURVES, on = curvesOpen, modifier = Modifier.fillMaxSize()) {
                        // the popover, or (no key to show) the core's alert
                        if (s.openCurves()) onCurves(z.curvesX + 22f - scroll.value / density) else vm.changed()
                    }
                }
                val deleteX = right - z.deleteKeyWidth - 20f
                listOf(
                    Triple("Add Keyframe", deleteX - 40f - z.addKeyWidth, z.addKeyWidth) to { s.addKeyframe() },
                    Triple("Delete Keyframe", deleteX, z.deleteKeyWidth) to { s.deleteKeyframe() },
                )
            }
            noTexts -> emptyList()
            sound -> listOfNotNull(
                if (canSplit) Triple("Split Audio Clip", right - 246f, 130f) to { s.splitSound() } else null,
                Triple("Extend", right - 87f, 63f) to { s.extendDrawing() },
            )
            else -> listOf(
                Triple("Add Drawing", right - 349f, 106f) to { s.addDrawing() },
                Triple("Duplicate", right - 206f, 82f) to { s.duplicateDrawing() },
                Triple("Extend", right - 87f, 63f) to { s.extendDrawing() },
            )
        }
        for ((place, action) in texts) {
            val (text, x, width) = place
            // Add Drawing, Duplicate and Extend the same size (the measured capitals 11 high on each)
            val size = when (text) {
                "Add Keyframe", "Delete Keyframe" -> 16.5f
                else -> 16f
            }
            At(x, 0f, width, 44f) {
                Box(
                    Modifier.fillMaxSize().clickable {
                        action()
                        vm.changed()
                    },
                    contentAlignment = Alignment.Center,
                ) { Label(text, size, rgb(t.icon), overflow = true) }
            }
        }
    }
}

/**
 * A press on property row [k]'s label (or, [header], the header's over it) given to the core: a tap
 * picks it (on a picked one its menu, opened at [menuY]); a swipe to the right puts it among the
 * selected or takes it out, the press kept so the list doesn't scroll under it.
 */
private fun Modifier.keyLabelInput(
    s: Session,
    vm: CanvasViewModel,
    k: Int,
    header: Boolean,
    menuY: Float,
    onKeyMenu: (Float) -> Unit,
): Modifier = pointerInput(k, header) {
    awaitEachGesture {
        val down = awaitFirstDown()
        val u = density
        val x = down.position.x / u
        val y = down.position.y / u
        val took = if (header) s.keyHeaderPress(k.toUInt(), x, y) else s.keyLabelPress(k.toUInt(), x, y)
        if (!took) return@awaitEachGesture
        var released = false
        while (!released) {
            val event = awaitPointerEvent()
            val change = event.changes.firstOrNull { it.id == down.id } ?: break
            s.keyLabelMove(change.position.x / u, change.position.y / u, nowSeconds())
            if (s.keyLabelSlide(nowSeconds()) != null) change.consume()
            vm.changed()
            released = !change.pressed
        }
        if (!released) {
            s.keyLabelCancel(nowSeconds())
        } else {
            val outcome = s.keyLabelRelease(nowSeconds())
            if (outcome is KeyLabelRelease.Tap && outcome.menu) onKeyMenu(menuY)
        }
        vm.changed()
    }
}
