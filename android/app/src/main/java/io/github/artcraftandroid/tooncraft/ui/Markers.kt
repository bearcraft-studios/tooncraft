package io.github.artcraftandroid.tooncraft.ui

import android.graphics.Bitmap
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.artcraftandroid.tooncraft.canvas.CanvasViewModel
import io.github.artcraftandroid.tooncraft.core.CursorAction
import io.github.artcraftandroid.tooncraft.core.Icon
import io.github.artcraftandroid.tooncraft.core.MadePicture
import io.github.artcraftandroid.tooncraft.core.MarkerEdit
import io.github.artcraftandroid.tooncraft.core.MarkerInfo
import io.github.artcraftandroid.tooncraft.core.MarkerLooks
import io.github.artcraftandroid.tooncraft.core.MarkerView
import io.github.artcraftandroid.tooncraft.core.PictureKey
import io.github.artcraftandroid.tooncraft.core.Session
import io.github.artcraftandroid.tooncraft.core.cursorMenuLayout
import io.github.artcraftandroid.tooncraft.core.markerInfoLayout
import io.github.artcraftandroid.tooncraft.core.markerLooks
import io.github.artcraftandroid.tooncraft.core.markerPickerCells
import io.github.artcraftandroid.tooncraft.core.markerPickerHeight
import io.github.artcraftandroid.tooncraft.core.markerStripSizes
import io.github.artcraftandroid.tooncraft.core.projectsSizes
import kotlinx.coroutines.delay

/** The pill's comment style (medium, the core's size), whatever the system's font size. */
private fun pillStyle(fontScale: Float, colour: Color) = TextStyle(
    color = colour,
    fontSize = (markerStripSizes().pillText / fontScale).sp,
    fontFamily = Look.family,
    fontWeight = FontWeight.Medium,
)

/** Each marker's comment's width (interface units) in the pill's font, in the timeline's order. */
fun markerTextWidths(measurer: TextMeasurer, markers: List<MarkerInfo>, density: Float, fontScale: Float): List<Float> {
    val style = pillStyle(fontScale, Color.White)
    return markers.map { measurer.measure(it.comment, style).size.width / density }
}

/**
 * The ruler's strip of [views] (places from the cells' left and the ruler's top, scaled by the
 * density): each marker's pill with its comment (centred for one frame, else from its left, cut
 * at the room's end), its pin or bracket over it, later markers over earlier ones.
 */
fun DrawScope.drawMarkerStrip(views: List<MarkerView>, looks: MarkerLooks, measurer: TextMeasurer) {
    val u = density
    val z = markerStripSizes()
    for (v in views) {
        val pill = v.pill
        drawRoundRect(rgb(looks.pill), Offset(pill.x * u, pill.y * u), Size(pill.width * u, pill.height * u), CornerRadius(z.pillRadius * u))
        val e = z.edge * u
        drawRoundRect(
            rgb(looks.edge),
            Offset(pill.x * u + e / 2, pill.y * u + e / 2),
            Size(pill.width * u - e, pill.height * u - e),
            CornerRadius(z.pillRadius * u - e / 2),
            style = Stroke(e),
        )
        if (v.comment.isNotEmpty() && v.textRight > v.textLeft) {
            val text = measurer.measure(v.comment, pillStyle(fontScale, rgb(looks.text)))
            val room = v.textRight - v.textLeft
            val x = if (v.centred) v.textLeft + room / 2f - text.size.width / u / 2f else v.textLeft
            clipRect(v.textLeft * u, pill.y * u, v.textRight * u, (pill.y + pill.height) * u) {
                drawText(text, topLeft = Offset(x * u, z.pillTextMiddle * u - text.size.height / 2f))
            }
        }
        val path = Path().apply {
            v.outline.chunked(2).forEachIndexed { i, (px, py) -> if (i == 0) moveTo(px * u, py * u) else lineTo(px * u, py * u) }
            close()
        }
        drawPath(path, rgb(v.colour))
        drawPath(path, rgb(looks.edge), style = Stroke(z.edge * u))
    }
}

/**
 * The play cursor's menu above ([ax], [ay]): Start Loop / Reset Start, Set Marker / Delete Marker,
 * End Loop / Reset End; a marker Set Marker makes calls [onInfo] with it (and whether it is the
 * scene's first).
 */
@Composable
fun CursorMenuPopover(s: Session, vm: CanvasViewModel, screenW: Float, ax: Float, ay: Float, onInfo: (UInt, Boolean) -> Unit, onClose: () -> Unit) {
    val t = Look.theme
    val menu = remember(vm.version) { s.cursorMenu() }
    val l = remember { cursorMenuLayout() }
    CardAbove(screenW, ax, ay, l.width, l.height, onClose) { left, top ->
        for (line in l.lines) {
            Box(Modifier.offset((left + line.x).dp, (top + line.y).dp).size(line.width.dp, line.height.dp).background(rgb(t.background4), RoundedCornerShape(l.lineRadius.dp)))
        }
        listOf(Triple(CursorAction.START, menu.start, l.start), Triple(CursorAction.MARKER, menu.marker, l.marker), Triple(CursorAction.END, menu.end, l.end)).forEach { (action, title, b) ->
            At(left + b.x, top + b.y, b.width, b.height) {
                Box(
                    Modifier.fillMaxSize().clickable {
                        val first = s.timeline().markers.isEmpty()
                        val made = s.cursorAction(action)
                        vm.changed()
                        if (made != null) onInfo(made, first) else onClose()
                    },
                    contentAlignment = Alignment.Center,
                ) { Label(title, l.title, rgb(t.foreground).copy(alpha = l.titleAlpha)) }
            }
        }
    }
}

/**
 * Marker [index]'s info above ([ax], [ay]): From and To (typed), the colour swatch ([onColour] with
 * its top middle), the loop button (more than one frame), the comment (kept when typing ends or the
 * info closes) and delete.
 */
@Composable
fun MarkerInfoPopover(s: Session, vm: CanvasViewModel, screenW: Float, ax: Float, ay: Float, index: UInt, onColour: (Float, Float) -> Unit, onClose: () -> Unit) {
    val t = Look.theme
    val l = remember { markerInfoLayout() }
    val looks = remember(Look.light) { markerLooks(Look.light) }
    val m = remember(vm.version) { s.timeline().markers.firstOrNull { it.index == index } }
    if (m == null) {
        onClose()
        return
    }
    var comment by remember(index) { mutableStateOf(m.comment) }
    // the comment is kept when the info goes
    DisposableEffect(index) {
        onDispose {
            if (s.editMarker(index, MarkerEdit.Comment(comment))) vm.changed()
        }
    }
    CardAbove(screenW, ax, ay, l.width, l.height, onClose) { left, top ->
        listOf(Triple(true, "From", l.from) to m.start, Triple(false, "To", l.to) to m.end).forEach { (field, value) ->
            val (from, caption, b) = field
            var typed by remember(index, from, value) { mutableStateOf(value.toString()) }
            At(left + b.x, top + b.y, b.width, b.height) {
                Box(
                    Modifier.fillMaxSize().background(rgb(t.field), RoundedCornerShape(l.fieldRadius.dp))
                        .border(1.dp, rgb(t.fieldBorder), RoundedCornerShape(l.fieldRadius.dp))
                        .padding(horizontal = l.fieldPad.dp),
                    contentAlignment = Alignment.CenterStart,
                ) {
                    Label(caption, l.fieldLabel, rgb(t.label))
                    fun keep() {
                        val n = typed.trim().toUIntOrNull()
                        if (n != null && s.editMarker(index, if (from) MarkerEdit.From(n) else MarkerEdit.To(n))) vm.changed() else typed = value.toString()
                    }
                    EndCaretField(
                        typed,
                        onValueChange = { typed = it.filter(Char::isDigit) },
                        singleLine = true,
                        textStyle = TextStyle(color = rgb(looks.value), fontSize = units(l.fieldValue), fontFamily = Look.family, textAlign = TextAlign.End),
                        cursorBrush = SolidColor(rgb(t.accent1)),
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number, imeAction = ImeAction.Done),
                        keyboardActions = KeyboardActions(onDone = { keep() }),
                        modifier = Modifier.fillMaxSize().padding(start = 40.dp).wrapContentHeightCenter().onFocusChanged { if (!it.isFocused) keep() },
                    )
                }
            }
        }
        // the colour swatch, a white rim inside it
        val sw = l.swatch
        At(left + sw.x, top + sw.y, sw.width, sw.height) {
            Canvas(Modifier.fillMaxSize().clickable { onColour(left + sw.x + sw.width / 2f, top + sw.y) }) {
                val r = size.width / 2f
                drawCircle(rgb(m.colour), r)
                val rim = l.swatchRim * density
                drawCircle(Color.White.copy(alpha = l.swatchRimAlpha), r - rim / 2f, style = Stroke(rim))
            }
        }
        // the loop button, lit while it loops; none for a one-frame marker
        if (m.end > m.start) {
            val b = l.loopButton
            At(left + b.x, top + b.y, b.width, b.height) {
                Canvas(Modifier.fillMaxSize().clickable {
                    if (s.editMarker(index, MarkerEdit.Looped(!m.looped))) vm.changed()
                }) { drawIcon(Icon.LOOP, rgb(t.foreground).copy(alpha = if (m.looped) 1f else l.loopOffAlpha), rgb(t.background3)) }
            }
        }
        // the comment
        val c = l.comment
        At(left + c.x, top + c.y, c.width, c.height) {
            EndCaretField(
                comment,
                onValueChange = { comment = it },
                textStyle = TextStyle(color = rgb(t.foreground).copy(alpha = l.commentAlpha), fontSize = units(l.commentText), fontFamily = Look.family),
                cursorBrush = SolidColor(rgb(t.accent1)),
                modifier = Modifier.fillMaxSize().background(rgb(t.background1), RoundedCornerShape(l.commentRadius.dp))
                    .padding(horizontal = l.commentInsetX.dp, vertical = l.commentInsetY.dp)
                    .onFocusChanged { if (!it.isFocused && s.editMarker(index, MarkerEdit.Comment(comment))) vm.changed() },
            )
        }
        // delete
        val d = l.delete
        At(left + d.x, top + d.y, d.width, d.height) {
            Canvas(Modifier.fillMaxSize().clickable {
                comment = m.comment
                s.editMarker(index, MarkerEdit.Delete)
                vm.changed()
                onClose()
            }) { drawIcon(Icon.TRASH, rgb(t.foreground).copy(alpha = l.deleteAlpha), rgb(t.background3)) }
        }
    }
}

/** A text field's box with its one line centred up and down. */
private fun Modifier.wrapContentHeightCenter(): Modifier = this.then(Modifier.padding(top = 6.dp))

/**
 * Select From Markers' cell pictures. Each draws the symbol's clip (a face's dozens of mouths take
 * seconds), so the core makes them away from this thread: the cells on the screen lacking theirs
 * (or showing an older one) ask for them and show what they had meanwhile; [keep] takes those made.
 */
private class MarkerThumbs {
    /** Moves on as pictures come: the cells read it, so they draw again. */
    var arrived by mutableIntStateOf(0)

    /** By marker: the picker's version made at, the size and the picture (none: nothing shows). */
    private val kept = HashMap<UInt, Triple<ULong, UInt, ImageBitmap?>>()

    /**
     * Asks for the pictures of [cells] (marker and size, top first) missing or older than
     * [version]: the bottom first, as the latest asked is made first.
     */
    fun ask(s: Session, version: ULong, cells: List<Pair<UInt, UInt>>) {
        if (arrived < 0) return
        for ((index, size) in cells.asReversed()) {
            val had = kept[index]
            if (had == null || had.first != version || had.second != size) s.wantPicture(PictureKey.Marker(index, size, size), version)
        }
    }

    /** Marker [index]'s picture as kept. */
    fun get(index: UInt): ImageBitmap? = if (arrived < 0) null else kept[index]?.third

    /** Keeps the pictures the core made. */
    fun keep(made: List<MadePicture>) {
        if (made.isEmpty()) return
        for (m in made) {
            val key = m.key as? PictureKey.Marker ?: continue
            val image = m.picture?.let { t ->
                val bitmap = Bitmap.createBitmap(t.width.toInt(), t.height.toInt(), Bitmap.Config.ARGB_8888)
                bitmap.copyPixelsFromBuffer(java.nio.ByteBuffer.wrap(t.pixels))
                bitmap.asImageBitmap()
            }
            kept[key.index] = Triple(m.version, key.width, image)
        }
        arrived++
    }
}

/**
 * Select From Markers' page over the Properties panel ([left], [top], [width] by [height]), on the
 * menus' ground: back to Properties, the title, the search field, then the symbol's clip's markers
 * as a grid of cells (the clip at the marker's first frame, its comment under it). A tap keys the
 * symbol's Time to play that marker; the page stays.
 */
@Composable
fun MarkerPickerPage(s: Session, vm: CanvasViewModel, left: Float, top: Float, width: Float, height: Float, onBack: () -> Unit) {
    val t = Look.theme
    val p = Look.projects
    val z = markerStripSizes()
    val pj = remember { projectsSizes() }
    var search by remember { mutableStateOf("") }
    Box(Modifier.offset(left.dp, top.dp).size(width.dp, height.dp).background(rgb(t.background3)).blockTouches())
    // back to Properties, as the other pages
    At(left, top, 150f, 2f * z.pickerBackMiddle) {
        Box(Modifier.fillMaxSize().clickable(onClick = onBack)) {
            At(1f, z.pickerBackMiddle - 20f, 40f, 40f) { Canvas(Modifier.fillMaxSize()) { drawIcon(Icon.BACK, rgb(t.secondaryLabel), rgb(t.background3)) } }
            At(36f, 0f, 114f, 2f * z.pickerBackMiddle) {
                Box(Modifier.fillMaxSize(), contentAlignment = Alignment.CenterStart) { Label("Properties", 17f, rgb(t.secondaryLabel)) }
            }
        }
    }
    At(left + z.pickerTitleX, top + pj.titleMid - 24f, width - z.pickerTitleX, 48f) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.CenterStart) {
            androidx.compose.material3.Text("Markers", color = rgb(p.title), fontSize = units(pj.titleSize), fontFamily = Look.family, fontWeight = FontWeight.Bold, maxLines = 1)
        }
    }
    val sx = left + z.pickerSearchInset
    val sw = width - 2f * z.pickerSearchInset
    At(sx, top + pj.searchTop, sw, pj.searchHeight) {
        Box(Modifier.fillMaxSize().background(rgb(p.searchFill), RoundedCornerShape(pj.searchRadius.dp)), contentAlignment = Alignment.CenterStart) {
            At(pj.searchGlyphX + 8.25f - 25f, pj.searchHeight / 2f - 25f, 50f, 50f) { Canvas(Modifier.fillMaxSize()) { drawIcon(Icon.SEARCH, rgb(p.searchGlyph), rgb(p.searchFill)) } }
            EndCaretField(
                search,
                onValueChange = { search = it },
                singleLine = true,
                textStyle = TextStyle(color = rgb(p.name), fontSize = units(16f), fontFamily = Look.family),
                cursorBrush = SolidColor(rgb(t.accent1)),
                modifier = Modifier.fillMaxSize().padding(start = 34.dp, top = 8.dp),
            )
        }
    }
    val list = remember(vm.version, search) { s.markerPickerMatching(search) }
    // the cells' pictures change with the symbol's clip alone: not with each frame played, a pick
    // or an edit elsewhere (each picture draws the clip, so they're asked for again only then)
    val pictures = remember(vm.version) { s.markerPickerVersion() }
    val thumbs = remember { MarkerThumbs() }
    // the pictures the core makes away from this thread, taken as they come
    LaunchedEffect(s) {
        while (true) {
            thumbs.keep(s.takeMarkerPictures())
            delay(if (s.markerPicturesPending()) 16L else 100L)
        }
    }
    val gridTop = top + pj.gridTop - z.pickerInsetTop
    val cells = remember(list.size, width) { markerPickerCells(list.size.toUInt(), width) }
    val full = markerPickerHeight(list.size.toUInt(), width)
    val scroll = rememberScrollState()
    val density = LocalDensity.current.density
    // the cells whose pictures are asked for: those on the screen, and half a screen round them
    // (read in steps of half a screen, so a scroll doesn't draw every cell again)
    val areaH = (top + height - gridTop).coerceAtLeast(1f)
    val step by remember(areaH, density) { derivedStateOf { (scroll.value / density / (areaH / 2f)).toInt() } }
    val shownTop = (step - 1) * areaH / 2f
    val shownBottom = shownTop + areaH * 2f
    val px = { w: Float -> (w * density).toInt().coerceAtLeast(1).toUInt() }
    thumbs.ask(s, pictures, list.zip(cells).filter { (_, c) -> c.picture.y + c.picture.height >= shownTop && c.picture.y <= shownBottom }.map { (m, c) -> m.index to px(c.picture.width) })
    Box(Modifier.offset(left.dp, gridTop.dp).size(width.dp, (top + height - gridTop).coerceAtLeast(0f).dp).verticalScroll(scroll)) {
        Box(Modifier.size(width.dp, full.dp)) {
            list.zip(cells).forEach { (m, cell) ->
                val pic = cell.picture
                val picture = thumbs.get(m.index)
                Box(
                    Modifier.offset(pic.x.dp, pic.y.dp).size(pic.width.dp, pic.height.dp).clip(RoundedCornerShape(pj.thumbRadius.dp)).background(Color.White)
                        .clickable { if (s.pickMarker(m.index)) vm.changed() },
                ) {
                    if (picture != null) Image(picture, null, Modifier.fillMaxSize(), contentScale = ContentScale.FillBounds)
                }
                val name = cell.name
                At(name.x, pic.y + pic.height + z.pickerNameMiddle - 14f, name.width, 28f) {
                    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.CenterStart) {
                        androidx.compose.material3.Text(m.comment, color = rgb(p.name), fontSize = units(pj.nameSize), fontFamily = Look.family, fontWeight = FontWeight.Medium, maxLines = 1, softWrap = false)
                    }
                }
            }
        }
    }
}
