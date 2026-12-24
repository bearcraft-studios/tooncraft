package io.github.artcraftandroid.tooncraft.ui

import android.graphics.Bitmap
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.produceState
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.unit.dp
import io.github.artcraftandroid.tooncraft.canvas.CanvasViewModel
import io.github.artcraftandroid.tooncraft.core.BlendPicker
import io.github.artcraftandroid.tooncraft.core.scrollWithin
import io.github.artcraftandroid.tooncraft.core.BindingState
import io.github.artcraftandroid.tooncraft.core.BoneBindingRow
import io.github.artcraftandroid.tooncraft.core.BoneHierarchyRow
import io.github.artcraftandroid.tooncraft.core.EffectControl
import io.github.artcraftandroid.tooncraft.core.LayerList
import io.github.artcraftandroid.tooncraft.core.listIndent
import io.github.artcraftandroid.tooncraft.core.Icon
import io.github.artcraftandroid.tooncraft.core.RowAction
import io.github.artcraftandroid.tooncraft.core.Session
import io.github.artcraftandroid.tooncraft.core.brushSizes
import io.github.artcraftandroid.tooncraft.core.nextCardTop
import io.github.artcraftandroid.tooncraft.core.timeCardHeight
import io.github.artcraftandroid.tooncraft.core.firstCardTop
import io.github.artcraftandroid.tooncraft.core.firstCardTopUntabbed
import io.github.artcraftandroid.tooncraft.core.cardHeight
import io.github.artcraftandroid.tooncraft.core.fontImportTypes
import io.github.artcraftandroid.tooncraft.core.typefaceLabel
import io.github.artcraftandroid.tooncraft.core.typefaceLooks
import io.github.artcraftandroid.tooncraft.core.ValueUnit
import java.nio.ByteBuffer
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** The opacity row of a card at [x], [y], [w] wide: its caption and percentage over a slider. */
@Composable
private fun OpacityRow(x: Float, y: Float, w: Float, value: Float, onValue: (Float) -> Unit) {
    SliderRow(x, y, w, "Opacity", "${kotlin.math.round(value * 100f).toInt()}%", value.coerceIn(0f, 1f), unit = ValueUnit.PERCENT, onValue = onValue)
}

/** A slider of whole numbers from [min] to [max], its caption and value over it, as the opacity row. */
@Composable
private fun NumberRow(x: Float, y: Float, w: Float, label: String, value: UInt, min: UInt, max: UInt, onValue: (UInt) -> Unit) {
    val span = (max - min).toFloat().coerceAtLeast(1f)
    val at = (value.coerceIn(min, max) - min).toFloat() / span
    SliderRow(x, y, w, label, "$value", at, unit = ValueUnit.PLAIN, min = min.toFloat(), max = maxOf(min, max).toFloat()) {
        onValue(min + kotlin.math.round(it * span).toUInt())
    }
}

/**
 * The Properties panel from [top] to [bottom]: the drawing layer or its animation layer ([tab],
 * changed by [onTab]), the Effects card with the selected effect's settings (and the Add Effect
 * page over the panel), Blending (opacity, blend mode), the drawing layer's Transform and, for the
 * animation layer, Playback. A group of rows shows alone, with no tabs: its Effects, Blending and
 * Transform. A colour well opens the colour picker at the point [onColourWell] gets.
 */
@Composable
fun PropertiesPanel(
    s: Session,
    vm: CanvasViewModel,
    w: Float,
    top: Float,
    bottom: Float,
    tab: Int,
    onTab: (Int) -> Unit,
    onEffectMenu: (Boolean, Boolean, Float, Float) -> Unit = { _, _, _, _ -> },
    onColourWell: (Float, Float) -> Unit,
) {
    val t = Look.theme
    val z = Look.sizes
    var adding by remember { mutableStateOf(false) }
    var markerPicking by remember { mutableStateOf(false) }
    var blending by remember { mutableStateOf(false) }
    var looping by remember { mutableStateOf(false) }
    var symbolLooping by remember { mutableStateOf(false) }
    var clips by remember { mutableStateOf(false) }
    var typefacing by remember { mutableStateOf(false) }
    var hierarchy by remember { mutableStateOf(false) }
    var bindings by remember { mutableStateOf(false) }
    // the page a settings card's list row pushed: the card's row flag and id, and the row
    var choosing by remember { mutableStateOf<Triple<Boolean, ULong, EffectControl>?>(null) }
    val onChoice = { r: Boolean, id: ULong, c: EffectControl -> choosing = Triple(r, id, c) }
    var propScroll by remember { mutableFloatStateOf(0f) }
    var propContent by remember { mutableFloatStateOf(0f) }
    val version = vm.version
    val left = w - z.sideBar - z.panelWidth
    val cw = z.panelWidth - 14f
    Box(Modifier.offset(left.dp, top.dp).size(z.panelWidth.dp, (bottom - top).dp).background(rgb(t.background1)).blockTouches())
    At(left + 15.5f, top, 200f, z.panelHeader) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.CenterStart) { Label("Properties", 20.6f, rgb(t.panelTitle), semibold = true) }
    }
    // a settings card's list row's page (the Liquify popover's goes in the popover)
    choosing?.let { key ->
        val (r, id, control) = key
        PickerPage(vm, left, top, z.panelWidth, bottom - top, key, load = { s.choicePicker(r, id, control) }, pick = { s.chooseEffectOption(r, id, control, it) }) { choosing = null }
        return
    }
    // the Edit Guides page takes the column while it is open
    if (GuidesPage(s, vm, left, top, z.panelWidth, bottom, onColourWell, onChoice)) return
    // so does the crop tool's while it is in hand
    if (remember(version) { s.cropping() }) {
        CropPage(s, vm, left, top, z.panelWidth, bottom, onColourWell, onChoice)
        return
    }
    // a row with no drawing on the frame: the header alone
    if (remember(version) { s.propertiesBlank() }) return
    // the drawing layer's tab is named by its kind; a group of rows shows alone, with no tabs
    val labels = remember(version) { s.propertyTabs() }
    val alone = labels.isEmpty()
    val row = alone || tab == 1
    if (!alone) {
        At(left + 7f, top + 50f, cw, 32f) {
            Row(Modifier.fillMaxSize().background(rgb(t.segmentTrack), RoundedCornerShape(8.dp)).padding(2.dp)) {
                labels.forEachIndexed { i, text ->
                    Box(
                        Modifier.weight(1f).fillMaxHeight().background(if (i == tab) rgb(t.segmentSelected) else Color.Transparent, RoundedCornerShape(7.dp)).clickable { onTab(i) },
                        contentAlignment = Alignment.Center,
                    ) { SegmentLabel(text, rgb(t.text)) }
                }
            }
        }
    }
    if (adding) {
        AddEffectPage(s, vm, left, top, z.panelWidth, bottom - top, row) { adding = false }
        return
    }
    if (blending) {
        PickerPage(vm, left, top, z.panelWidth, bottom - top, row, load = { s.blendPicker(row) }, pick = { s.chooseBlend(row, it) }) { blending = false }
        return
    }
    if (looping) {
        PickerPage(vm, left, top, z.panelWidth, bottom - top, "loop", load = { s.loopPicker() }, pick = { s.chooseLoop(it) }) { looping = false }
        return
    }
    if (symbolLooping) {
        PickerPage(vm, left, top, z.panelWidth, bottom - top, "symbol loop", load = { s.symbolLoopPicker() }, pick = { s.chooseSymbolLoop(it) }) { symbolLooping = false }
        return
    }
    if (clips) {
        PickerPage(vm, left, top, z.panelWidth, bottom - top, "symbol clip", load = { s.symbolClipPicker() }, pick = { s.chooseSymbolClip(it) }) { clips = false }
        return
    }
    if (markerPicking) {
        // the symbol let go (or its clip's last marker gone): the page goes with it
        if (remember(version) { s.symbolCard()?.markers == true }) {
            MarkerPickerPage(s, vm, left, top, z.panelWidth, bottom - top) { markerPicking = false }
            return
        }
        markerPicking = false
    }
    if (typefacing) {
        TypefacePage(s, vm, left, top, z.panelWidth, bottom - top, w, bottom) { typefacing = false }
        return
    }
    if (hierarchy) {
        BoneHierarchyPage(s, vm, left, top, z.panelWidth, bottom - top) { hierarchy = false }
        return
    }
    if (bindings) {
        BoneBindingsPage(s, vm, left, top, z.panelWidth, bottom - top) {
            bindings = false
            s.closeBoneBindings()
            vm.changed()
        }
        return
    }
    // a layer of no kind yet: its tab shows no cards
    if (!row && remember(version) { s.propertiesUntyped() }) return
    // the cards below the tabs scroll up and down in the column (all of them drawn, the window
    // showing its part)
    val camera = remember(version) { s.cameraSelected() }
    val windowTop = if (camera || alone) firstCardTopUntabbed(top + 50f) else firstCardTop(top + 82f)
    val visible = (bottom - windowTop).coerceAtLeast(0f)
    val ps = scrollWithin(propScroll, propContent, visible)
    Window(left, windowTop, z.panelWidth, visible, onScroll = { d -> propScroll = scrollWithin(ps + d, propContent, visible) }, canScroll = propContent > visible) {
        val top0 = windowTop - ps
        val limit = Float.POSITIVE_INFINITY
        var far = top0
        // how far the cards reach, a card's gap below the last
        SideEffect { propContent = far - top0 + 7f }
        val k = cardMetrics
        val transformH = cardHeight(k.transformRow)
        // the paper: its Effects card, then its two untitled cards (Color; Infinite Background and
        // Include in Symbols)
        if (remember(version) { s.paperSelected() }) {
            val effectsEnd = EffectsCards(s, vm, left + 7f, top0, cw, true, onAdd = { adding = true }, onColourWell = onColourWell, onMenu = onEffectMenu, onChoice = onChoice)
            far = maxOf(far, effectsEnd)
            // a picked effect: its own cards close the panel
            if (remember(version) { s.effectPicked(true) }) return@Window
            val paperCards = remember(version) { s.paperCards() }
            var cy = nextCardTop(effectsEnd)
            paperCards.forEach { card ->
                if (cy + settingsCardHeight(card) <= limit) SettingsCard(s, vm, left + 7f, cy, cw, true, card, onColourWell, onChoice = onChoice)
                far = maxOf(far, cy + settingsCardHeight(card))
                cy = nextCardTop(cy + settingsCardHeight(card))
            }
            return@Window
        }
        // the camera: its Effects card, its Transform card, then Resolution, Outside Darkening and
        // (with a parallax in the scene) Parallax
        if (camera) {
            val effectsEnd = EffectsCards(s, vm, left + 7f, top0, cw, true, onAdd = { adding = true }, onColourWell = onColourWell, onMenu = onEffectMenu, onChoice = onChoice)
            far = maxOf(far, effectsEnd)
            var cy = nextCardTop(effectsEnd)
            // a picked effect: its own cards close the panel
            if (remember(version) { s.effectPicked(true) }) return@Window
            if (cy + transformH <= limit) TransformCard(s, vm, left + 7f, cy, cw)
            far = maxOf(far, cy + transformH)
            cy = nextCardTop(cy + transformH)
            val cards = remember(version) { s.cameraCards() }
            cards.forEach { card ->
                if (cy + settingsCardHeight(card) <= limit) SettingsCard(s, vm, left + 7f, cy, cw, true, card, onColourWell, onChoice = onChoice)
                far = maxOf(far, cy + settingsCardHeight(card))
                cy = nextCardTop(cy + settingsCardHeight(card))
            }
            return@Window
        }
        val cardsTop = top0
        // a sound row's piece: its Audio card alone (Volume −30 "Muted" … +10 dB, Offset in frames)
        val sound = remember(version) { s.soundCard() }
        if (sound != null) {
            val audioH = cardHeight(2f * k.sliderRow)
            if (cardsTop + audioH > limit) return@Window
            CardBack(left + 7f, cardsTop, cw, audioH, "Audio")
            far = maxOf(far, cardsTop + audioH)
            val span = sound.volumeMax - sound.volumeMin
            val volumeAt = (sound.volume - sound.volumeMin) / span
            SliderRow(left + 7f, cardsTop + k.header, cw, "Volume", sound.volumeLabel, volumeAt, 0f, ValueUnit.DECIBELS, sound.volumeMin, sound.volumeMax) {
                s.setSoundVolume(sound.volumeMin + it * span)
                vm.changed()
            }
            val most = sound.offsetMax.toFloat().coerceAtLeast(1f)
            val offsetTop = cardsTop + k.header + k.sliderRow
            SliderRow(left + 7f, offsetTop, cw, "Offset", sound.offset.toString(), sound.offset.toFloat() / most, 0f, ValueUnit.PLAIN, 0f, most) {
                s.setSoundOffset(it * most)
                vm.changed()
            }
            return@Window
        }
        val onLink = { c: EffectControl ->
            when (c) {
                EffectControl.BONE_HIERARCHY -> hierarchy = true
                EffectControl.BONE_BINDINGS -> {
                    bindings = true
                    s.openBoneBindings()
                    vm.changed()
                }
                else -> {}
            }
        }
        val effectsEnd = EffectsCards(s, vm, left + 7f, cardsTop, cw, row, onAdd = { adding = true }, onColourWell = onColourWell, onLink = onLink, onMenu = onEffectMenu, onChoice = onChoice)
        far = maxOf(far, effectsEnd)
        var y = nextCardTop(effectsEnd)
        // a picked effect: its own cards close the panel (Blending and Transform come back without)
        if (remember(version, row) { s.effectPicked(row) }) return@Window
        val blendingH = cardHeight(k.sliderRow + k.row)
        if (y + blendingH > limit) return@Window
        CardBack(left + 7f, y, cw, blendingH, "Blending")
        far = maxOf(far, y + blendingH)
        if (row) {
            val o = remember(version) { s.layerOpacity() }
            OpacityRow(left + 7f, y + k.header, cw, o) {
                s.setLayerOpacity(it)
                vm.changed()
            }
        } else {
            val o = remember(version) { s.drawingLayerOpacity() }
            if (o != null) {
                OpacityRow(left + 7f, y + k.header, cw, o) {
                    s.setDrawingLayerOpacity(it)
                    vm.changed()
                }
            }
        }
        val blend = remember(version, row) { s.blendPicker(row) }
        if (blend != null) ChoiceRow(left + 7f, y + k.header + k.sliderRow, cw, "Blend Mode", blend.label) { blending = true }
        y = nextCardTop(y + blendingH)
        if ((!row || alone) && y + transformH <= limit) {
            TransformCard(s, vm, left + 7f, y, cw)
            far = maxOf(far, y + transformH)
        }
        val under = nextCardTop(y + transformH)
        // a group of rows: the Group card, its Loop Mode
        val loop = remember(version) { if (alone) s.loopPicker() else null }
        val groupH = cardHeight(k.row)
        if (loop != null && under + groupH <= limit) {
            CardBack(left + 7f, under, cw, groupH, "Group")
            far = maxOf(far, under + groupH)
            ChoiceRow(left + 7f, under + k.header, cw, "Loop Mode", loop.label) { looping = true }
        }
        // a path layer: its Corner Radius, Path Style and Trim cards; a text layer: its Font, Style,
        // Layout and Trim cards
        val pathCards = remember(version) { if (!row) s.pathCards() + s.textCards() else emptyList() }
        var py = under
        pathCards.forEach { card ->
            if (py + settingsCardHeight(card) <= limit) SettingsCard(s, vm, left + 7f, py, cw, false, card, onColourWell, onTypeface = { typefacing = true }, onChoice = onChoice)
            far = maxOf(far, py + settingsCardHeight(card))
            py = nextCardTop(py + settingsCardHeight(card))
        }
        // a symbol layer: the Symbol card (its clip, loop and rate) and the Time card
        val symbol = remember(version) { if (!row) s.symbolCard() else null }
        val symbolH = cardHeight(4f * k.row)
        if (symbol != null && under + symbolH <= limit) {
            val sy = under
            CardBack(left + 7f, sy, cw, symbolH, "Symbol")
            far = maxOf(far, sy + symbolH)
            ChoiceRow(left + 7f, sy + k.header, cw, "Clip", symbol.clipName) { clips = true }
            ChoiceRow(left + 7f, sy + k.header + k.row, cw, "Loop Mode", symbol.loopLabel) { symbolLooping = true }
            listOf("Use own Frame Rate" to symbol.ownRate, "Muted" to symbol.muted).forEachIndexed { n, (label, on) ->
                ToggleRow(left + 7f, sy + k.header + (2 + n) * k.row, cw, label, on) {
                    if (n == 0) s.setSymbolOwnRate(!on) else s.setSymbolMuted(!on)
                    vm.changed()
                }
            }
            val ty = nextCardTop(sy + symbolH)
            val timeH = timeCardHeight(symbol.markers)
            if (ty + timeH <= limit) {
                CardBack(left + 7f, ty, cw, timeH, "Time")
                far = maxOf(far, ty + timeH)
                // while the clip has frame markers: Select From Markers first, opening its picker
                var sliderTop = ty + k.header
                if (symbol.markers) {
                    PickerRow(left + 7f, sliderTop, cw, "Select From Markers") { markerPicking = true }
                    sliderTop += k.pickerRow
                }
                NumberRow(left + 7f, sliderTop, cw, "Time", symbol.time, symbol.timeMin, symbol.timeMax) {
                    if (it != symbol.time && s.setSymbolTime(it)) vm.changed()
                }
            }
        }
        val playbackH = cardHeight(2f * k.row)
        if (!row || alone || y + playbackH > limit) return@Window
        CardBack(left + 7f, y, cw, playbackH, "Playback")
        far = maxOf(far, y + playbackH)
        val tl = remember(version) { s.timeline() }
        val sel = tl.rows.firstOrNull { it.selected }?.index ?: 0u
        val onion = tl.rows.firstOrNull { it.selected }?.onionSkin == true
        listOf("Onion Skin Enabled" to onion, "Muted" to false).forEachIndexed { n, (label, on) ->
            ToggleRow(left + 7f, y + k.header + n * k.row, cw, label, on) {
                if (n == 0) {
                    s.rowAction(sel, if (onion) RowAction.DISABLE_ONION_SKIN else RowAction.ENABLE_ONION_SKIN)
                    vm.changed()
                }
            }
        }
    }
}

/**
 * A list pushed over the panel ([left], [top], [width] by [height]), the Blend Mode's, a Loop Mode's or a settings
 * card's list row's ([load], for [key]): back to Properties, then the list (see [PickerList]); a pick ([pick], its
 * place counted through the groups) takes at once and the page stays. It goes back when [load] has none.
 */
@Composable
private fun PickerPage(
    vm: CanvasViewModel,
    left: Float,
    top: Float,
    width: Float,
    height: Float,
    key: Any,
    load: () -> BlendPicker?,
    pick: (UInt) -> Unit,
    onBack: () -> Unit,
) {
    val t = Look.theme
    val z = remember { brushSizes() }
    val picker = remember(vm.version, key) { load() }
    if (picker == null) {
        androidx.compose.runtime.SideEffect { onBack() }
        return
    }
    val quiet = remember { MutableInteractionSource() }
    Column(Modifier.offset(left.dp, top.dp).size(width.dp, height.dp).background(rgb(t.background2)).blockTouches()) {
        Row(
            Modifier.fillMaxWidth().height(z.editorHeader.dp).background(rgb(t.background3))
                .clickable(interactionSource = quiet, indication = null, onClick = onBack),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Canvas(Modifier.padding(start = 1.dp).size(40.dp)) { drawIcon(Icon.BACK, rgb(t.secondaryLabel), rgb(t.background3)) }
            Label("Properties", z.pickerBackSize, rgb(t.secondaryLabel))
        }
        PickerList(vm, picker, key, height - z.editorHeader, pick)
    }
}

/**
 * A pushed page's list, [room] tall: the items in their groups (headings in capitals), each with its picture first
 * when its group has them, the current one lit and brought into view as the page opens (for [key]); a pick ([pick],
 * its place counted through the groups) takes at once.
 */
@Composable
internal fun PickerList(vm: CanvasViewModel, picker: BlendPicker, key: Any, room: Float, pick: (UInt) -> Unit) {
    val t = Look.theme
    val z = remember { brushSizes() }
    val quiet = remember { MutableInteractionSource() }
    // the current item's row brought into view as the page opens
    val heading = 40.5f
    val step = z.pickerRow + 1f
    var length = 0f
    var chosenEnd = 0f
    var n = 0u
    for (group in picker.groups) {
        if (group.title != null) length += heading
        for (item in group.items) {
            length += step
            if (picker.chosen == n) chosenEnd = length
            n++
        }
    }
    val scroll = rememberScrollState()
    val density = androidx.compose.ui.platform.LocalDensity.current.density
    androidx.compose.runtime.LaunchedEffect(key) {
        scroll.scrollTo(((chosenEnd - room).coerceIn(0f, (length - room).coerceAtLeast(0f)) * density).toInt())
    }
    Column(Modifier.fillMaxWidth().height(room.coerceAtLeast(0f).dp).verticalScroll(scroll)) {
        var index = 0u
        for (group in picker.groups) {
            group.title?.let {
                Box(Modifier.fillMaxWidth().height(39.5.dp).padding(start = 17.dp, top = 12.dp), contentAlignment = Alignment.CenterStart) {
                    Label(it, 13.5f, rgb(t.sheetLabel))
                }
                Box(Modifier.fillMaxWidth().height(1.dp).background(rgb(t.background4)))
            }
            group.items.forEachIndexed { k, item ->
                val i = index
                val on = picker.chosen == i
                val under = if (on) rgb(t.accent3) else rgb(t.background3)
                val icon = group.icons.getOrNull(k)
                Row(
                    Modifier.fillMaxWidth().height(z.pickerRow.dp).background(under)
                        .clickable(interactionSource = quiet, indication = null) {
                            pick(i)
                            vm.changed()
                        }.padding(start = z.pickerInset.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    // a picture first, in a square as tall as the row, then the name after it
                    if (icon != null) {
                        Box(Modifier.size(z.pickerIconBox.dp), contentAlignment = Alignment.Center) {
                            Canvas(Modifier.size(z.pickerIcon.dp)) { drawIcon(icon, rgb(t.text), under) }
                        }
                        Box(Modifier.size(z.pickerIconGap.dp))
                    }
                    Label(item, z.pickerLabelSize, rgb(t.text))
                }
                Box(Modifier.fillMaxWidth().height(1.dp).background(rgb(t.background4)))
                index++
            }
        }
    }
}

/**
 * The rig's Bone Hierarchy page pushed over the panel ([left], [top], [width] by [height]) by its
 * Edit Bone Hierarchy row: back to Properties, then the bones as they nest (each moved right for
 * the bones it sits under, a hook arrow and its name, the selected one lit). A tap selects a bone;
 * one held and dragged goes under another bone or beside one, with the bones under it (where is
 * the core's).
 */
@Composable
private fun BoneHierarchyPage(s: Session, vm: CanvasViewModel, left: Float, top: Float, width: Float, height: Float, onBack: () -> Unit) {
    val t = Look.theme
    val z = Look.sizes
    val head = remember { brushSizes() }.editorHeader
    val version = vm.version
    // the rig let go: the page goes with it
    val rig = remember(version) { s.boneBar() != null }
    if (!rig) {
        androidx.compose.runtime.SideEffect { onBack() }
        return
    }
    val rows = remember(version) { s.boneHierarchy() }
    val deepest = rows.maxOfOrNull { it.depth } ?: 0u
    val indentOf = { r: BoneHierarchyRow -> listIndent(r.depth, deepest, width) }
    val quiet = remember { MutableInteractionSource() }
    Box(Modifier.offset(left.dp, top.dp).size(width.dp, height.dp).background(rgb(t.background2)).blockTouches())
    Row(
        Modifier.offset(left.dp, top.dp).size(width.dp, head.dp).background(rgb(t.background3))
            .clickable(interactionSource = quiet, indication = null, onClick = onBack),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Canvas(Modifier.padding(start = 1.dp).size(40.dp)) { drawIcon(Icon.BACK, rgb(t.secondaryLabel), rgb(t.background3)) }
        Label("Properties", remember { brushSizes() }.pickerBackSize, rgb(t.secondaryLabel))
    }
    val listTop = top + head
    val drag = rememberListDrag(s, LayerList.BONES)
    val view = drag.view()
    val rowTop = { i: Int -> drag.top(view, i, i * z.panelRow) }
    val latestTops by rememberUpdatedState(List(rows.size) { rowTop(it) })
    val latestRows by rememberUpdatedState(rows)
    // the bones scroll up and down once they don't fit: a press moved up or down before the hold
    // lifts its row
    val listVisible = (height - head).coerceAtLeast(0f)
    var listScroll by remember { mutableFloatStateOf(0f) }
    val ls = scrollWithin(listScroll, rows.size * z.panelRow, listVisible)
    val latestLs by rememberUpdatedState(ls)
    val latestSpan by rememberUpdatedState(rows.size * z.panelRow to listVisible)
    val scrollList = { d: Float -> listScroll = scrollWithin(latestLs + d, latestSpan.first, latestSpan.second) }
    Box(
        Modifier.offset(left.dp, listTop.dp).size(width.dp, listVisible.dp).pointerInput(Unit) {
            listGestures(
                s,
                drag,
                width,
                visible = { listVisible },
                pick = { _, y -> latestTops.indexOfFirst { y >= it && y < it + z.panelRow }.takeIf { it >= 0 } },
                onChange = { vm.changed() },
                scrolled = { latestLs },
                onScroll = scrollList,
            ) { i ->
                latestRows.getOrNull(i)?.let { s.selectHierarchyBone(it.bone) }
                vm.changed()
            }
        },
    )
    Window(left, listTop, width, listVisible) {
        rows.forEachIndexed { i, r ->
            val y = listTop + rowTop(i) - ls
            if (y >= listTop + listVisible || y + z.panelRow <= listTop) return@forEachIndexed
            if (view?.riding?.contains(i.toUInt()) == true) return@forEachIndexed
            val held = view?.takeIf { it.index.toInt() == i }
            if (held != null && !held.inPlace) return@forEachIndexed
            key(r.bone) {
                MovedRow(left, y, width, z.panelRow, held?.scale ?: 1f, 1f) { BoneRow(r, indentOf(r), width) }
            }
        }
    }
    view?.preview?.let { p ->
        val r = rows.getOrNull(view.index.toInt()) ?: return@let
        val k = (p.width / width).coerceIn(0.001f, 1f)
        MovedRow(left + p.x - width / 2f, listTop + p.y - ls - p.height / k / 2f, width, p.height / k, k, p.alpha) { BoneRow(r, indentOf(r), width) }
    }
}

/**
 * The rig's Bone Bindings page pushed over the panel ([left], [top], [width] by [height]) by its Edit
 * Bone Bindings row: back to Properties, the title and Reset on one line, the selected bone's name
 * (or the words asking for one), then the rig's layer and what it holds, each lit by how the bone
 * stands with it (bound: the selected colour; bent through a layer round it: the colour of rows
 * selected beside). A tap binds or lets go, a triangle folds on the page alone. While it is open the
 * canvas outlines the bone's bound layers (the core's).
 */
@Composable
private fun BoneBindingsPage(s: Session, vm: CanvasViewModel, left: Float, top: Float, width: Float, height: Float, onBack: () -> Unit) {
    val t = Look.theme
    val z = Look.sizes
    val head = remember { brushSizes() }.editorHeader
    val version = vm.version
    // the rig let go (or the tool put down): the page goes with it
    val page = remember(version) { s.boneBindingsPage() }
    if (page == null) {
        androidx.compose.runtime.SideEffect { onBack() }
        return
    }
    val quiet = remember { MutableInteractionSource() }
    Box(Modifier.offset(left.dp, top.dp).size(width.dp, height.dp).background(rgb(t.background2)).blockTouches())
    Row(
        Modifier.offset(left.dp, top.dp).size(width.dp, head.dp).background(rgb(t.background3))
            .clickable(interactionSource = quiet, indication = null, onClick = onBack),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Canvas(Modifier.padding(start = 1.dp).size(40.dp)) { drawIcon(Icon.BACK, rgb(t.secondaryLabel), rgb(t.background3)) }
        Label("Properties", remember { brushSizes() }.pickerBackSize, rgb(t.secondaryLabel))
    }
    val y0 = top + head
    val fg = rgb(t.foreground)
    // (as wide as Reset's letters leave it, not its whole box)
    At(left + 16f, y0 + 16f, width - 32f - 60f, 20f) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.CenterStart) { Label("Bone Bindings", 20f, fg, semibold = true) }
    }
    // Reset: 120 × 50, its label at its right, centred on the title's line
    At(left + width - 16f - 120f, y0 + 26f - 25f, 120f, 50f) {
        val tap = if (page.reset) {
            Modifier.clickable(interactionSource = remember { MutableInteractionSource() }, indication = null) {
                s.resetBoneBindings()
                vm.changed()
            }
        } else Modifier
        Box(Modifier.fillMaxSize().then(tap), contentAlignment = Alignment.CenterEnd) {
            Label("Reset", 17f, if (page.reset) fg else fg.copy(alpha = 0.35f))
        }
    }
    val titleBottom = y0 + 16f + 20f
    val bone = page.bone
    if (bone == null) {
        // the words asking for a bone, wrapped across the page
        At(left + 16f, titleBottom + 14f, width - 32f, 120f) {
            androidx.compose.material3.Text(page.prompt, color = fg, fontSize = units(16f), fontFamily = Look.family)
        }
        return
    }
    At(left + 16f, titleBottom + 12f, width - 32f, 24f) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.CenterStart) { Label(bone, 20f, fg, semibold = true, shorten = true) }
    }
    val listTop = titleBottom + 12f + 24f + 16f
    val deepest = page.rows.maxOfOrNull { it.depth } ?: 0u
    // the layers scroll up and down (with a glide) once they don't fit
    val visible = (top + height - listTop).coerceAtLeast(0f)
    val content = page.rows.size * z.panelRow
    var scroll by remember { mutableFloatStateOf(0f) }
    val shown = scrollWithin(scroll, content, visible)
    val latestShown by rememberUpdatedState(shown)
    val latestSpan by rememberUpdatedState(content to visible)
    Window(left, listTop, width, visible, onScroll = { d -> scroll = scrollWithin(latestShown + d, latestSpan.first, latestSpan.second) }, canScroll = content > visible) {
        page.rows.forEachIndexed { i, r ->
            val y = listTop + i * z.panelRow - shown
            if (y >= listTop + visible || y + z.panelRow <= listTop) return@forEachIndexed
            key(r.id) {
                At(left, y, width, z.panelRow) { BindingRow(s, vm, r, listIndent(r.depth, deepest, width), width) }
            }
        }
    }
}

/**
 * A row of the Bone Bindings page, [width] wide, inside a box the row's size, its ground starting
 * [indent] in. Its pieces are laid from the row's left in a box of their own: the box round it
 * would put each in its middle, the thumbnail over the name.
 */
@Composable
private fun BindingRow(s: Session, vm: CanvasViewModel, r: BoneBindingRow, indent: Float, width: Float) = Box(Modifier.fillMaxSize()) {
    val t = Look.theme
    val z = Look.sizes
    val ground = when (r.state) {
        BindingState.BOUND -> t.rowSelected
        BindingState.PULLED -> t.rowSecondary
        BindingState.FREE -> t.row
    }
    val ink = rgb(inkOn(ground))
    val tap = remember { MutableInteractionSource() }
    Box(
        Modifier.fillMaxSize().padding(start = indent.dp).background(rgb(ground), RoundedCornerShape(2.dp))
            .clickable(interactionSource = tap, indication = null) {
                s.toggleBoneBinding(r.id)
                vm.changed()
            },
    )
    if (r.holds) {
        Disclosure(indent, z.panelRow, r.folded, ground, true) {
            s.foldBoneBindingRow(r.id, !r.folded)
            vm.changed()
        }
    }
    val shift = if (r.holds) z.groupShift else 0f
    // a drawing's layer as the Layers panel shows it: its thumbnail over the checker, then its name;
    // a row only its name
    val version = r.thumbnail
    if (version != null) {
        At(indent + z.layerThumbX + shift, z.layerThumbY, z.layerThumb, z.layerThumb) {
            Canvas(Modifier.fillMaxSize().clip(RoundedCornerShape(z.thumbRadius.dp))) {
                checkerIn(0f, 0f, size.width, size.height)
                val side = size.width.toInt()
                val image = bindingThumbs.getOrPut(r.id to version) {
                    s.boneBindingThumbnail(r.id, side.toUInt(), side.toUInt())?.let { t ->
                        val bitmap = Bitmap.createBitmap(t.width.toInt(), t.height.toInt(), Bitmap.Config.ARGB_8888)
                        bitmap.copyPixelsFromBuffer(java.nio.ByteBuffer.wrap(t.pixels))
                        bitmap.asImageBitmap()
                    }
                }
                image?.let {
                    drawImage(
                        it,
                        dstOffset = androidx.compose.ui.unit.IntOffset.Zero,
                        dstSize = androidx.compose.ui.unit.IntSize(size.width.toInt(), size.height.toInt()),
                    )
                }
            }
        }
    }
    val nameX = if (version != null) indent + z.layerNameX + shift else indent + z.disclosureX + shift + 8f
    At(nameX, 0f, (width - nameX - ROW_END).coerceAtLeast(0f), z.panelRow) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.CenterStart) { Label(r.name, 15f, ink, shorten = true) }
    }
}

/** How far before a page's right edge its rows' names end. */
private const val ROW_END = 8f

/** The Bone Bindings page's thumbnails, by layer and version (kept small: the last page's). */
private val bindingThumbs = object : LinkedHashMap<Pair<ULong, ULong>, ImageBitmap?>(16, 0.75f, true) {
    override fun removeEldestEntry(eldest: MutableMap.MutableEntry<Pair<ULong, ULong>, ImageBitmap?>?) = size > 64
}

/** A row of the Bone Hierarchy page, [width] wide, inside a box the row's size, its ground starting [indent] in. */
@Composable
private fun BoneRow(r: BoneHierarchyRow, indent: Float, width: Float) {
    val t = Look.theme
    val z = Look.sizes
    val ground = if (r.selected) t.rowSelected else t.row
    val ink = rgb(inkOn(ground))
    Box(Modifier.fillMaxSize().padding(start = indent.dp).background(rgb(ground), RoundedCornerShape(2.dp)))
    Canvas(Modifier.offset((indent + 31.5f - 19f).dp, (z.panelRow / 2f - 3.5f - 19f).dp).size(38.dp)) {
        drawIcon(Icon.HIERARCHY_ARROW, ink, rgb(ground))
    }
    At(indent + 68.5f, 0f, (width - indent - 68.5f - ROW_END).coerceAtLeast(0f), z.panelRow) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.CenterStart) { Label(r.name, 15f, ink, shorten = true) }
    }
}

/** Typeface rows' names drawn in their own fonts by the core, kept by name and scale. */
private object TypefaceLabels {
    val kept = java.util.concurrent.ConcurrentHashMap<Pair<String, Float>, ImageBitmap>()

    fun clear() = kept.clear()
}

/**
 * The Typeface list pushed over the panel ([left], [top], [width] by [height]) by the Font card's
 * Typeface row: back to Properties, the Import Font button (the system's document picker, several
 * files, copied into the Fonts folder by the core), then every typeface, each name drawn in its
 * own font (made off the main thread), the selected text's lit and scrolled to; a pick takes at
 * once and the page stays. What an import couldn't take is told in an alert over the screen
 * ([screenW] by [screenH]).
 */
@Composable
private fun TypefacePage(
    s: Session,
    vm: CanvasViewModel,
    left: Float,
    top: Float,
    width: Float,
    height: Float,
    screenW: Float,
    screenH: Float,
    onBack: () -> Unit,
) {
    val t = Look.theme
    val z = remember { brushSizes() }
    val k = remember { typefaceLooks() }
    val page = remember(vm.version) { s.typefacePage() }
    if (page == null) {
        androidx.compose.runtime.SideEffect { onBack() }
        return
    }
    val context = LocalContext.current.applicationContext
    var message by remember { mutableStateOf<String?>(null) }
    var imported by remember { mutableStateOf(0) }
    val importer = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        if (uris.isEmpty()) return@rememberLauncherForActivityResult
        Thread {
            val (files, failed) = readPicked(context, uris)
            val report = s.importFonts(files)
            val lines = failed + report.failed
            android.os.Handler(android.os.Looper.getMainLooper()).post {
                TypefaceLabels.clear()
                imported++
                if (lines.isNotEmpty()) message = lines.joinToString("\n")
                vm.changed()
            }
        }.start()
    }
    val quiet = remember { MutableInteractionSource() }
    val density = LocalDensity.current.density
    val step = k.row + 1f
    val room = height - k.listTop
    val list = rememberLazyListState()
    // the chosen row brought into view as the page opens
    LaunchedEffect(Unit) {
        val chosen = page.chosen?.toInt() ?: return@LaunchedEffect
        val rows = (room / step).toInt().coerceAtLeast(1)
        list.scrollToItem((chosen - rows + 1).coerceIn(0, (page.names.size - 1).coerceAtLeast(0)))
    }
    Box(Modifier.offset(left.dp, top.dp).size(width.dp, height.dp).background(rgb(t.background2)).blockTouches()) {
        Row(
            Modifier.fillMaxWidth().height(z.editorHeader.dp).background(rgb(t.background3))
                .clickable(interactionSource = quiet, indication = null, onClick = onBack),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Canvas(Modifier.padding(start = 1.dp).size(40.dp)) { drawIcon(Icon.BACK, rgb(t.secondaryLabel), rgb(t.background3)) }
            Label("Properties", z.pickerBackSize, rgb(t.secondaryLabel))
        }
        val fg = rgb(t.foreground)
        Box(
            Modifier.offset(k.buttonInset.dp, k.buttonTop.dp).size((width - 2f * k.buttonInset).dp, k.buttonHeight.dp)
                .background(fg.copy(alpha = k.buttonFillAlpha), RoundedCornerShape(k.buttonRadius.dp))
                .clickable(interactionSource = quiet, indication = null) { importer.launch(fontImportTypes().toTypedArray()) },
            contentAlignment = Alignment.Center,
        ) { Label("Import Font", k.buttonLabelSize, fg.copy(alpha = k.buttonLabelAlpha)) }
        LazyColumn(Modifier.offset(0.dp, k.listTop.dp).size(width.dp, room.coerceAtLeast(0f).dp), state = list) {
            itemsIndexed(page.names, key = { _, name -> name }) { i, name ->
                val on = page.chosen == i.toUInt()
                Box(
                    Modifier.fillMaxWidth().height(k.row.dp).background(if (on) rgb(t.accent3) else rgb(t.background3))
                        .clickable(interactionSource = quiet, indication = null) {
                            s.chooseTypeface(i.toUInt())
                            vm.changed()
                        }.padding(start = 16.dp),
                    contentAlignment = Alignment.CenterStart,
                ) {
                    val label by produceState(TypefaceLabels.kept[name to density], name, density, imported) {
                        if (value == null) {
                            value = withContext(Dispatchers.Default) {
                                typefaceLabel(name, density)?.let { p ->
                                    val bitmap = Bitmap.createBitmap(p.width.toInt(), p.height.toInt(), Bitmap.Config.ARGB_8888)
                                    bitmap.copyPixelsFromBuffer(ByteBuffer.wrap(p.pixels))
                                    bitmap.asImageBitmap().also { TypefaceLabels.kept[name to density] = it }
                                }
                            }
                        }
                    }
                    label?.let { image ->
                        Image(
                            image,
                            contentDescription = name,
                            modifier = Modifier.size((image.width / density).dp, (image.height / density).dp),
                            colorFilter = ColorFilter.tint(rgb(t.text)),
                        )
                    }
                }
                Box(Modifier.fillMaxWidth().height(1.dp).background(rgb(t.background4)))
            }
        }
    }
    message?.let { m -> Alert(screenW, screenH, "Not Everything Was Imported", m, listOf("OK" to false)) { message = null } }
}
