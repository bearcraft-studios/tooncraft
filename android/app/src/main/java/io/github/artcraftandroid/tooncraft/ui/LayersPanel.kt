package io.github.artcraftandroid.tooncraft.ui

import android.graphics.Bitmap
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.key
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import io.github.artcraftandroid.tooncraft.canvas.CanvasViewModel
import io.github.artcraftandroid.tooncraft.core.scrollWithin
import io.github.artcraftandroid.tooncraft.core.ArrowPoints
import io.github.artcraftandroid.tooncraft.core.Bounds
import io.github.artcraftandroid.tooncraft.core.DrawingLayerInfo
import io.github.artcraftandroid.tooncraft.core.Icon
import io.github.artcraftandroid.tooncraft.core.LayerAction
import io.github.artcraftandroid.tooncraft.core.LayerList
import io.github.artcraftandroid.tooncraft.core.PanelMenuKind
import io.github.artcraftandroid.tooncraft.core.Session
import io.github.artcraftandroid.tooncraft.core.badgeColours
import io.github.artcraftandroid.tooncraft.core.editorSides
import io.github.artcraftandroid.tooncraft.core.layerActionIcon
import io.github.artcraftandroid.tooncraft.core.layerActionLabel
import io.github.artcraftandroid.tooncraft.core.listIndent
import io.github.artcraftandroid.tooncraft.core.panelMenu
import io.github.artcraftandroid.tooncraft.core.rowMarkers
import java.nio.ByteBuffer

/** The layers' thumbnails as bitmaps, made again only when a layer changes. */
private class LayerThumbs {
    private val kept = HashMap<ULong, Pair<ULong, ImageBitmap>>()

    fun get(s: Session, index: Int, layer: DrawingLayerInfo, side: Int): ImageBitmap? {
        kept[layer.id]?.let { (version, image) -> if (version == layer.version) return image }
        val t = s.drawingLayerThumbnail(index.toUInt(), side.toUInt(), side.toUInt()) ?: return null
        val bitmap = Bitmap.createBitmap(t.width.toInt(), t.height.toInt(), Bitmap.Config.ARGB_8888)
        bitmap.copyPixelsFromBuffer(ByteBuffer.wrap(t.pixels))
        return bitmap.asImageBitmap().also { kept[layer.id] = layer.version to it }
    }
}

/**
 * The Layers panel: the current drawing's layers, docked beside the right bar from [top] to
 * [bottom] on a screen [w] wide, with its add menu, each layer's menu and renaming in place; on an
 * empty frame, a tap on the empty list offers Paste when layers are copied.
 */
@Composable
fun LayersPanel(s: Session, vm: CanvasViewModel, w: Float, h: Float, top: Float, bottom: Float) {
    val t = Look.theme
    val z = Look.sizes
    val layers = remember(vm.version) { s.drawingLayers() }
    val deepest = layers.maxOfOrNull { it.depth } ?: 0u
    val indentOf = { layer: DrawingLayerInfo -> listIndent(layer.depth, deepest, z.panelWidth) }
    val thumbs = remember { LayerThumbs() }
    var addMenu by remember { mutableStateOf<Float?>(null) }
    // a layer's menu and the layer being renamed, by its id: another drawing's come to its place as it
    // plays is neither
    var layerMenu by remember { mutableStateOf<Pair<ULong, Float>?>(null) }
    var pasteMenu by remember { mutableStateOf<Offset?>(null) }
    var renaming by remember { mutableStateOf<Pair<ULong, String>?>(null) }
    val left = w - z.sideBar - z.panelWidth
    // the panel is drawn here as on the right and moved where the sides put it (left-handed, on the
    // left); its menus open beside it where it really is, on the screen
    val sides = remember(vm.version, w) { editorSides(w, s.appearance().leftHanded) }
    val menuAt = MenuPlace(sides.panelX - left, w, h, sides.panelFromLeft)

    Box(Modifier.offset(left.dp, top.dp).size(z.panelWidth.dp, (bottom - top).dp).background(rgb(t.background1)).blockTouches())
    At(left + 15.5f, top, 200f, z.panelHeader) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.CenterStart) { Label("Drawing Layers", 20.5f, rgb(t.panelTitle), semibold = true) }
    }
    At(left + z.panelAddX, top, z.button, z.button) {
        IconButton(Icon.ADD, modifier = Modifier.fillMaxSize()) {
            addMenu = top + z.button / 2f
            layerMenu = null
        }
    }
    // the rows, where a drag puts them; a press held on one lifts it to drag it elsewhere (the eyes
    // and a name being typed take their own presses, over the list's)
    val listTop = top + z.panelHeader
    val drag = rememberListDrag(s, LayerList.DRAWING_LAYERS)
    val view = drag.view()
    val out = drag.swipes()
    val rowTop = { i: Int -> drag.top(view, i, i * z.panelRow) }
    val latestTops by rememberUpdatedState(List(layers.size) { rowTop(it) })
    val latestLayers by rememberUpdatedState(layers)
    val latestRenaming by rememberUpdatedState(renaming?.first?.let { r -> layers.indexOfFirst { it.id == r } })
    val latestBottom by rememberUpdatedState(bottom)
    val latestListTop by rememberUpdatedState(listTop)
    // the rows scroll up and down once they don't fit (and under a drag held near the list's top
    // or bottom, as far as the core says, kept after)
    var listScroll by remember { mutableFloatStateOf(0f) }
    val listVisible = (bottom - listTop).coerceAtLeast(0f)
    val ls = scrollWithin(view?.scrolled ?: listScroll, layers.size * z.panelRow, listVisible)
    SideEffect { view?.scrolled?.let { listScroll = it } }
    val latestLs by rememberUpdatedState(ls)
    val latestListSpan by rememberUpdatedState(layers.size * z.panelRow to listVisible)
    val scrollList = { d: Float -> listScroll = scrollWithin(latestLs + d, latestListSpan.first, latestListSpan.second) }
    Box(
        Modifier.offset(left.dp, listTop.dp).size(z.panelWidth.dp, (bottom - listTop).coerceAtLeast(0f).dp).pointerInput(Unit) {
            listGestures(
                s,
                drag,
                z.panelWidth,
                visible = { latestBottom - latestListTop },
                pick = { _, y -> latestTops.indexOfFirst { y >= it && y < it + z.panelRow }.takeIf { it >= 0 && it != latestRenaming } },
                onChange = { vm.changed() },
                scrolled = { latestLs },
                onScroll = scrollList,
            ) { i ->
                // a tap: the selected layer's menu, or another layer selected
                val layer = latestLayers.getOrNull(i) ?: return@listGestures
                if (layer.selected) {
                    layerMenu = layer.id to (latestListTop + (latestTops.getOrNull(i) ?: 0f) - latestLs + z.panelRow / 2f)
                    addMenu = null
                } else {
                    s.selectDrawingLayer(layer.index)
                }
                vm.changed()
            }
        },
    )
    // an empty list (an empty frame): a tap offers Paste for copied layers
    if (layers.isEmpty()) {
        Box(
            Modifier.offset(left.dp, listTop.dp).size(z.panelWidth.dp, (bottom - listTop).coerceAtLeast(0f).dp).pointerInput(Unit) {
                detectTapGestures { at ->
                    if (s.layersPasteOffered()) {
                        pasteMenu = Offset(left + at.x / density, latestListTop + at.y / density)
                        addMenu = null
                    }
                }
            },
        )
    }
    Window(left, listTop, z.panelWidth, listVisible) {
        layers.forEachIndexed { i, layer ->
            val y = listTop + rowTop(i) - ls
            if (y >= bottom || y + z.panelRow <= listTop) return@forEachIndexed
            // what is inside a dragged group rides along unseen
            if (view?.riding?.contains(i.toUInt()) == true) return@forEachIndexed
            val held = view?.takeIf { it.index.toInt() == i }
            // its place stays empty while its picture is dragged
            if (held != null && !held.inPlace) return@forEachIndexed
            // swiped: the row moved right over the strip behind it, or left off its actions
            val (swipe, actions) = drag.shift(view, out, i)
            if (swipe > 0f) SwipeStrip(left + indentOf(layer), y, swipe, z.panelRow)
            ActionStrip(left, y, z.panelWidth, z.panelRow, swipe, actions)
            key(layer.id) {
                MovedRow(left + swipe, y, z.panelWidth, z.panelRow, held?.scale ?: 1f, 1f) {
                    LayerRow(s, vm, layer, indentOf(layer), thumbs, live = held == null || (held.scale == 1f && swipe == 0f), renaming = renaming, onRenamed = { renaming = null })
                }
            }
        }
    }
    view?.preview?.let { p ->
        val layer = layers.getOrNull(view.index.toInt()) ?: return@let
        // shrinking into a group's row: the row at its size, scaled down
        val k = (p.width / z.panelWidth).coerceIn(0.001f, 1f)
        MovedRow(left + p.x - z.panelWidth / 2f, listTop + p.y - ls - p.height / k / 2f, z.panelWidth, p.height / k, k, p.alpha) {
            LayerRow(s, vm, layer, indentOf(layer), thumbs, live = false, renaming = null, onRenamed = {})
        }
        CountBadge(left + p.x + p.width / 2f, listTop + p.y - ls - p.height / 2f, view.count)
    }

    addMenu?.let { _ ->
        val add = Bounds(left + z.panelAddX, top, z.button, z.button)
        Menu(menuAt, PanelMenuKind.ADD, add, listOf(listOf(0 to "Layer", 1 to "Group")), onClose = { addMenu = null }, icon = { if (it == 0) Icon.LAYERS else Icon.ACTION_GROUP }) { item ->
            addMenu = null
            if (item == 0) s.addDrawingLayer() else s.addLayerGroup()
            vm.changed()
        }
    }
    pasteMenu?.let { at ->
        Menu(menuAt, PanelMenuKind.PASTE, Bounds(at.x, at.y, 0f, 0f), listOf(listOf(0 to "Paste")), onClose = { pasteMenu = null }, icon = { Icon.ACTION_PASTE }) { _ ->
            pasteMenu = null
            s.pasteLayers()
            vm.changed()
        }
    }
    layerMenu?.let { (id, y) ->
        val layer = layers.firstOrNull { it.id == id }
        if (layer == null) {
            layerMenu = null
            return@let
        }
        // the plugins' rows after the app's own
        val groups: List<List<Pair<Any, String>>> = s.layerMenu(layer.index).map { g -> g.map { it as Any to layerActionLabel(it) } } + pluginGroup(vm, io.github.artcraftandroid.tooncraft.core.PluginPlace.LAYER)
        val row = Bounds(left, y - z.panelRow / 2f, z.panelWidth, z.panelRow)
        Menu(menuAt, PanelMenuKind.LAYER, row, groups, onClose = { layerMenu = null }, icon = { if (it is LayerAction) layerActionIcon(it) else Icon.SETTINGS_PLUGINS }) { action ->
            layerMenu = null
            if (action is io.github.artcraftandroid.tooncraft.core.PluginAction) {
                // run on the layer its menu is of
                s.selectDrawingLayer(layer.index)
                vm.plugins.runAction(action.key)
                vm.pluginsChanged()
            } else if (action == LayerAction.RENAME) {
                renaming = id to layer.name
            } else if (action is LayerAction) {
                s.layerActionOn(id, action)
                vm.changed()
            }
        }
    }
}

/**
 * A layer's row, inside a box the row's size, moved [indent] right for its groups: its thumbnail,
 * badge, name (a field while [renaming] it), markers and eye, and a group's folding triangle;
 * [live], its eye, triangle and field work (else it is the lifted row or its picture).
 */
@Composable
private fun LayerRow(
    s: Session,
    vm: CanvasViewModel,
    layer: DrawingLayerInfo,
    indent: Float,
    thumbs: LayerThumbs,
    live: Boolean,
    renaming: Pair<ULong, String>?,
    onRenamed: () -> Unit,
) {
    val t = Look.theme
    val z = Look.sizes
    val i = layer.index.toInt()
    val ground = if (layer.selected) t.rowSelected else if (layer.secondary) t.rowSecondary else t.row
    val under = rgb(ground)
    val ink = rgb(inkOn(ground))
    // the row's rounded box, on the third background
    Box(Modifier.fillMaxSize().padding(start = indent.dp).background(rgb(t.background3)).background(under, RoundedCornerShape(z.rowRadius.dp)))
    // a masked layer: the mask's arrow first; a group: its triangle; the rest moved along
    var shift = indent
    if (layer.clipped) {
        ClipArrow(shift, 0f, z.panelRow)
        shift += z.clipShift
    }
    if (layer.group) {
        Disclosure(shift, z.panelRow, layer.collapsed, ground, live) {
            s.setGroupCollapsed(LayerList.DRAWING_LAYERS, layer.index, !layer.collapsed)
            vm.changed()
        }
        shift += z.groupShift
    }
    // the thumbnail over the checker, its corners rounded
    At(z.layerThumbX + shift, z.layerThumbY, z.layerThumb, z.layerThumb) {
        Canvas(Modifier.fillMaxSize().clip(RoundedCornerShape(z.thumbRadius.dp))) {
            checkerIn(0f, 0f, size.width, size.height)
            thumbs.get(s, i, layer, size.width.toInt())?.let { drawImage(it, dstOffset = IntOffset.Zero, dstSize = IntSize(size.width.toInt(), size.height.toInt())) }
        }
    }
    // the type badge: its kind's glyph (the core's) on a disc tinted over the row; none on a layer
    // of no kind yet, whose name comes closer
    val badge = badgeColours(Look.light, ground)
    if (!layer.untyped) {
        At(z.layerBadgeX + shift, (z.panelRow - z.layerBadge) / 2f, z.layerBadge, z.layerBadge) {
            Canvas(Modifier.fillMaxSize()) {
                drawCircle(rgb(badge.disc))
                drawIcon(layer.badge, rgb(badge.glyph), rgb(badge.disc))
            }
        }
    }
    val nameX = if (layer.untyped) z.layerNameXBare else z.layerNameX
    At(nameX + shift, 0f, 146f + z.layerNameX - nameX - shift, z.panelRow) {
        if (live && renaming != null && renaming.first == layer.id) {
            val focus = remember { FocusRequester() }
            var text by remember { mutableStateOf(renaming.second) }
            EndCaretField(
                text,
                onValueChange = { text = it },
                singleLine = true,
                textStyle = TextStyle(color = ink, fontSize = units(15f), fontFamily = Look.family),
                cursorBrush = SolidColor(rgb(t.accent1)),
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                modifier = Modifier.fillMaxWidth().focusRequester(focus),
                // kept when typing ends: Done, a press outside it
                onEnd = {
                    s.renameLayerOn(layer.id, text)
                    onRenamed()
                    vm.changed()
                },
            )
            LaunchedEffect(Unit) { focus.requestFocus() }
        } else {
            Box(Modifier.fillMaxSize(), contentAlignment = Alignment.CenterStart) { Label(layer.name, 15f, ink, shorten = true) }
        }
    }
    RowMarkers(0f, 0f, z.panelRow, layer.locked, layer.alphaLock, layer.fillReference, layer.guide, z.layerEyeX, layer.visible, ground)
    val eye = if (layer.visible) Icon.EYE else Icon.EYE_CLOSED
    // the eye is a quick button in the row's text colour
    val eyeColour = ink
    At(z.layerEyeX, (z.panelRow - 38f) / 2f, 38f, 38f) {
        if (live) {
            RowIconButton(eye, eyeColour, under, Modifier.fillMaxSize()) {
                s.setDrawingLayerVisible(i.toUInt(), !layer.visible)
                vm.changed()
            }
        } else {
            Canvas(Modifier.fillMaxSize()) { drawIcon(eye, eyeColour, under) }
        }
    }
}

/**
 * A group's folding triangle on a row [rowH] tall whose ground is [under], past [left] (pointing down
 * while open); [live], a tap folds or opens it.
 */
@Composable
fun Disclosure(left: Float, rowH: Float, collapsed: Boolean, under: UInt, live: Boolean, onTap: () -> Unit) {
    val z = Look.sizes
    val icon = if (collapsed) Icon.DISCLOSURE_CLOSED else Icon.DISCLOSURE_OPEN
    At(left + z.disclosureX, 0f, z.disclosureWidth, rowH) {
        val tap = if (live) Modifier.clickable(interactionSource = remember { MutableInteractionSource() }, indication = null, onClick = onTap) else Modifier
        Box(Modifier.fillMaxSize().then(tap), contentAlignment = Alignment.Center) {
            Canvas(Modifier.requiredSize(z.disclosureWidth.dp)) { drawIcon(icon, rgb(inkOn(under)), rgb(under)) }
        }
    }
}

/**
 * The arrow a row masked by the one under it shows at its left (a row [rowH] tall at [left], [top]):
 * the arrow's icon cut to its narrow column, in the foreground's colour faded.
 */
@Composable
fun ClipArrow(left: Float, top: Float, rowH: Float) {
    val z = Look.sizes
    val colour = rgb(Look.theme.foreground).copy(alpha = z.clipArrowAlpha)
    At(left + z.clipArrowX, top + (rowH - z.clipArrowHeight) / 2f, z.clipArrowWidth, z.clipArrowHeight) {
        Box(Modifier.fillMaxSize().clipToBounds(), contentAlignment = Alignment.Center) {
            Canvas(Modifier.requiredSize(z.clipArrowHeight.dp)) { drawIcon(Icon.CLIPPING_MASK, colour, colour) }
        }
    }
}

/** A 5-unit checker over the given box, the light square first (a layer's thumbnail's). */
fun androidx.compose.ui.graphics.drawscope.DrawScope.checkerIn(x: Float, y: Float, w: Float, h: Float) {
    val t = Look.theme
    val sq = 5 * density
    // Settings' Checker Pattern in Thumbnails off: the plain paper
    if (!Look.checkerThumbnails) {
        drawRect(rgb(t.thumbnailPaper), Offset(x, y), androidx.compose.ui.geometry.Size(w, h))
        return
    }
    drawRect(rgb(t.checkerLight), Offset(x, y), androidx.compose.ui.geometry.Size(w, h))
    var j = 0
    while (j * sq < h) {
        var i = (j + 1) % 2
        while (i * sq < w) {
            val cw = minOf(sq, w - i * sq)
            val ch = minOf(sq, h - j * sq)
            drawRect(rgb(t.checkerDark), Offset(x + i * sq, y + j * sq), androidx.compose.ui.geometry.Size(cw, ch))
            i += 2
        }
        j++
    }
}

/**
 * Where the panel's menus open: how far the panel is drawn moved from where it lays itself out
 * [shift] (left-handed, it docks on the left), the screen's size, and whether it docks on the left.
 */
private class MenuPlace(val shift: Float, val screenW: Float, val screenH: Float, val fromLeft: Boolean)

/**
 * A menu of [kind] from [source] (in this panel's own place: the "+" button, the layer's row, the
 * point tapped), its card where the core lays it on the screen with its arrow at the source;
 * [groups] of items and their labels, separated by lines.
 */
@Composable
private fun <T> Menu(at: MenuPlace, kind: PanelMenuKind, source: Bounds, groups: List<List<Pair<T, String>>>, onClose: () -> Unit, icon: (T) -> Icon, onPick: (T) -> Unit) {
    val t = Look.theme
    val z = Look.sizes
    val rows = groups.sumOf { it.size }
    val height = 2 * z.menuPad + rows * z.menuRow + (groups.size - 1).coerceAtLeast(0) * (2 * z.menuGap + 1)
    val onScreen = Bounds(source.x + at.shift, source.y, source.width, source.height)
    val m = panelMenu(kind, onScreen, height, at.screenW, at.screenH, at.fromLeft)
    val top = m.card.y
    val left = m.card.x - at.shift
    val width = m.card.width
    val source2 = remember { MutableInteractionSource() }
    Box(Modifier.offset((-at.shift).dp, 0.dp).fillMaxSize().clickable(interactionSource = source2, indication = null, onClick = onClose))
    // the arrow, its base on the card's side facing the source
    val half = 13f
    val tipX = m.tipX - at.shift
    val tipY = m.tipY
    if (m.arrow != ArrowPoints.NOWHERE) {
        val boxLeft = minOf(tipX, left) - 1f
        val boxTop = minOf(tipY, top) - 1f
        At(boxLeft, boxTop, maxOf(tipX, left + width) - boxLeft + 1f, maxOf(tipY, top + height) - boxTop + 1f) {
            Canvas(Modifier.fillMaxSize()) {
                val u = density
                fun pt(x: Float, y: Float) = Offset((x - boxLeft) * u, (y - boxTop) * u)
                val (a, b) = when (m.arrow) {
                    ArrowPoints.RIGHT -> pt(left + width - 1f, tipY - half) to pt(left + width - 1f, tipY + half)
                    ArrowPoints.LEFT -> pt(left + 1f, tipY - half) to pt(left + 1f, tipY + half)
                    ArrowPoints.UP -> pt(tipX - half, top + 1f) to pt(tipX + half, top + 1f)
                    else -> pt(tipX - half, top + height - 1f) to pt(tipX + half, top + height - 1f)
                }
                val tip = pt(tipX, tipY)
                drawPath(Path().apply {
                    moveTo(a.x, a.y)
                    lineTo(tip.x, tip.y)
                    lineTo(b.x, b.y)
                    close()
                }, rgb(t.background3))
            }
        }
    }
    Column(Modifier.offset(left.dp, top.dp).size(width.dp, height.dp).popoverCard().blockTouches().padding(vertical = z.menuPad.dp)) {
        groups.forEachIndexed { g, items ->
            if (g > 0) Box(Modifier.padding(vertical = z.menuGap.dp).fillMaxWidth().height(1.dp).background(rgb(t.separator)))
            for ((item, text) in items) {
                Box(Modifier.fillMaxWidth().height(z.menuRow.dp).clickable { onPick(item) }) {
                    // its icon in its box before the label, as the editor menu's rows
                    val side = z.editorMenuIcon
                    Box(Modifier.offset((z.editorMenuIconX - side / 2f).dp, ((z.menuRow - side) / 2f).dp).size(side.dp)) {
                        Canvas(Modifier.fillMaxSize()) { drawIcon(icon(item), rgb(t.menuLabel), rgb(t.background3)) }
                    }
                    Box(Modifier.fillMaxSize().padding(start = z.menuLabelX.dp), contentAlignment = Alignment.CenterStart) {
                        Label(text, 16.5f, rgb(t.menuLabel))
                    }
                }
            }
        }
    }
}

/**
 * A row's markers (a locked row's padlock, a locked transparency's, a fill reference's bucket, a guide's lines) before its eye at
 * [eyeX], on the row's ground [under]; faded while it is hidden.
 */
@Composable
fun RowMarkers(
    left: Float,
    top: Float,
    rowH: Float,
    locked: Boolean,
    alphaLock: Boolean,
    fillReference: Boolean,
    guide: Boolean,
    eyeX: Float,
    visible: Boolean,
    under: UInt,
) {
    val ink = rgb(inkOn(under))
    val colour = if (visible) ink else ink.copy(alpha = 0.4f)
    val ground = rgb(under)
    val side = Look.sizes.marker
    for (m in rowMarkers(locked, alphaLock, fillReference, guide, eyeX)) {
        At(left + m.x, top + (rowH - side) / 2f, side, side) {
            Canvas(Modifier.fillMaxSize()) { drawIcon(m.icon, colour, ground) }
        }
    }
}
