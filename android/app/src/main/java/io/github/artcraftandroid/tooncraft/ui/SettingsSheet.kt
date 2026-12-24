package io.github.artcraftandroid.tooncraft.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.gestures.drag
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import io.github.artcraftandroid.tooncraft.canvas.CanvasViewModel
import io.github.artcraftandroid.tooncraft.canvas.FileWork
import io.github.artcraftandroid.tooncraft.core.Icon
import io.github.artcraftandroid.tooncraft.core.Session
import io.github.artcraftandroid.tooncraft.core.SettingsButton
import io.github.artcraftandroid.tooncraft.core.SettingsCard
import io.github.artcraftandroid.tooncraft.core.SettingsControl
import io.github.artcraftandroid.tooncraft.core.SettingsItem
import io.github.artcraftandroid.tooncraft.core.SettingsKind
import io.github.artcraftandroid.tooncraft.core.SettingsOutcome
import io.github.artcraftandroid.tooncraft.core.SettingsTab
import io.github.artcraftandroid.tooncraft.core.settingsSizes
import io.github.artcraftandroid.tooncraft.core.settingsSheetPlace
import io.github.artcraftandroid.tooncraft.core.settingsTabs
import io.github.artcraftandroid.tooncraft.core.SliderDrag
import io.github.artcraftandroid.tooncraft.core.sliderDrag

/** The sheet's colours, the theme's; its places, measured on the reference. */
private object SettingsLook {
    private val t get() = Look.theme
    val label get() = rgb(t.settingsLabel)
    val card get() = rgb(t.settingsCard)
    val track get() = rgb(t.settingsTrack)
    val toggleOff get() = rgb(t.toggleOff)
    val separator get() = rgb(t.settingsSeparator)
    val tabOff get() = rgb(t.tabText)
    val tabChip get() = rgb(t.chosen)
    val pickerSelected get() = rgb(t.accent3)
    val segmentTrack get() = rgb(t.segmentTrack)
    val segmentChip get() = rgb(t.segmentSelected)
    val value get() = rgb(t.value)
    val field get() = rgb(t.text)
    val button get() = rgb(t.button)
    val buttonText get() = rgb(t.buttonText)
    val clear get() = rgb(t.settingsTrack)
    val back get() = rgb(t.secondaryLabel)
    val page get() = rgb(t.background4)
    val graphEdge get() = rgb(t.graphEdge)
    val graphGrid get() = rgb(t.graphGrid)
    val graphMiddle get() = rgb(t.graphMiddle)
    val curve get() = rgb(t.curve)
    val curvePoint get() = rgb(t.curvePoint)
    val curveReset get() = rgb(t.curveReset)
    const val TABS_TOP = 65f
    const val TAB_ROW = 50f
    const val CONTENT_X = 214f
    const val CARD_X = 221f
    const val CARD_RIGHT_GAP = 7.25f
    const val CARD_TOP = 11f
    const val INSET = 11.25f
    const val PICKER_ROW = 43f
    const val THUMB = 6f
    const val CURVE_BACK_Y = 26f
    const val CURVE_TITLE_X = 60.5f
    const val CURVE_TITLE_Y = 74.75f
    const val CURVE_MARGIN = 58.75f
    const val CURVE_TOP = 114f
    const val CURVE_RESET_GAP = 22f
    const val CURVE_RESET_OUT = 5.5f
    const val CURVE_REACH = 14f
}

/** Text in the interface font, sized in interface units. */
@Composable
private fun S(text: String, size: Float, colour: Color, weight: FontWeight = FontWeight.Normal, align: TextAlign = TextAlign.Start, modifier: Modifier = Modifier) {
    Text(text, modifier, color = colour, fontSize = units(size), fontFamily = Look.family, fontWeight = weight, textAlign = align, maxLines = 1)
}

/** A row's label: medium, sized so Inter's widths match the reference's; whole beside what follows it. */
@Composable
private fun RowLabel(text: String, height: Float = nameSizes.row) = FitName(text, 14f, SettingsLook.label, height = height)

private val quiet = MutableInteractionSource()

private fun Modifier.tap(onTap: () -> Unit): Modifier = clickable(interactionSource = quiet, indication = null, onClick = onTap)

/** After a setting changes: the theme it may have switched, then the session read again. */
private fun CanvasViewModel.settingsChanged(s: Session) {
    Look.follow(s)
    changed()
}

/**
 * The Settings sheet: the tabs on the left and the chosen tab's cards, a choice row's pushed list,
 * the pressure curve page. Opened from the menu (on the tab last shown) or the fill tool's More
 * (Tools, at the Fill card). Pulled down by its header (or Back), it closes. What each row shows
 * and does is the core's.
 */
@Composable
fun SettingsSheet(s: Session, vm: CanvasViewModel, screenW: Float, screenH: Float, startTab: SettingsTab, toFill: Boolean, onClose: () -> Unit) {
    val t = Look.theme
    val k = SettingsLook
    // a sheet from under the top, or on a wide screen a card in the middle (a tap beside it closes it)
    val place = remember(screenW, screenH) { settingsSheetPlace(screenW, screenH) }
    val w = place.width
    val h = place.y + place.height
    var pull by remember { mutableFloatStateOf(0f) }
    var tab by remember { mutableStateOf(startTab) }
    var picker by remember { mutableStateOf<SettingsControl?>(null) }
    var curve by remember { mutableStateOf(false) }
    var alert by remember { mutableStateOf<Pair<String, String>?>(null) }
    // an alert without buttons (title, message, seconds), a progress sheet (its title; the button
    // whose work it is, none for Clean Up's) and an alert asking before a button's work
    var notice by remember { mutableStateOf<Triple<String, String, Float>?>(null) }
    var working by remember { mutableStateOf<String?>(null) }
    var work by remember { mutableStateOf<SettingsButton?>(null) }
    var confirm by remember { mutableStateOf<SettingsOutcome.Confirm?>(null) }
    val onOutcome: (SettingsOutcome) -> Unit = { outcome ->
        when (outcome) {
            is SettingsOutcome.Alert -> alert = outcome.title to outcome.message
            is SettingsOutcome.Notice -> notice = Triple(outcome.title, outcome.message, outcome.seconds)
            is SettingsOutcome.CleanUp -> {
                work = null
                working = outcome.title
            }
            is SettingsOutcome.Working -> {
                work = outcome.button
                working = outcome.title
            }
            is SettingsOutcome.Confirm -> confirm = outcome
            is SettingsOutcome.Close -> onClose()
            else -> {}
        }
    }
    // keys pressed for a shortcut that another one has: refused, with an alert
    LaunchedEffect(vm.version) { onOutcome(s.settingsKeysRefused()) }
    // the work runs off the main thread while its sheet shows; then what it tells, the page anew
    LaunchedEffect(working) {
        if (working != null) {
            val button = work
            val result = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.Default) {
                if (button != null) s.settingsWork(button) else s.cleanUpStorage()
            }
            working = null
            work = null
            onOutcome(result)
            vm.settingsChanged(s)
        }
    }
    BackHandler {
        s.noteBack("Back")
        when {
            s.settingsRecording() != null -> {
                s.settingsStopRecording()
                vm.settingsChanged(s)
            }
            picker != null -> picker = null
            curve -> curve = false
            else -> {
                s.settingsStopRecording()
                onClose()
            }
        }
    }
    val top = place.y + if (place.card) 0f else pull.coerceAtLeast(0f)
    val dim = Modifier.fillMaxSize().background(Color.Black.copy(alpha = t.dim.toFloat() / 255f))
    if (place.card) {
        Box(dim.pointerInput(Unit) {
            detectTapGestures {
                s.settingsStopRecording()
                onClose()
            }
        })
    } else {
        Box(dim.blockTouches())
    }
    Box(Modifier.offset(place.x.dp, 0.dp).fillMaxSize()) {
    val corners = if (place.card) RoundedCornerShape(place.radius.dp) else RoundedCornerShape(topStart = place.radius.dp, topEnd = place.radius.dp)
    Box(
        Modifier.offset(0.dp, top.dp).size(w.dp, (h - top).coerceAtLeast(0f).dp)
            .background(rgb(t.background3), corners).blockTouches(),
    )
    // the header: pulled down far enough, the sheet closes (a card closes by a tap beside it)
    if (!place.card) Box(
        Modifier.offset(0.dp, top.dp).size(k.CONTENT_X.dp, 60.dp).pointerInput(Unit) {
            detectVerticalDragGestures(
                onDragEnd = {
                    if (pull > 80f) {
                        s.settingsStopRecording()
                        onClose()
                    } else {
                        pull = 0f
                    }
                },
                onDragCancel = { pull = 0f },
            ) { change, dy ->
                change.consume()
                pull += dy / density
            }
        },
    )
    Box(Modifier.offset(20.dp, (top + 32.5f - 22f).dp).size(300.dp, 44.dp), contentAlignment = Alignment.CenterStart) {
        S("Settings", 34f, rgb(t.foreground), FontWeight.Bold)
    }
    // the tabs, in a column that scrolls when a short screen has less room than they take (10
    // left under the last)
    val tabsTop = top + k.TABS_TOP
    Box(Modifier.offset(0.dp, tabsTop.dp).size(k.CONTENT_X.dp, (h - tabsTop).coerceAtLeast(0f).dp)) {
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
            settingsTabs().forEach { info ->
                val on = info.tab == tab
                Box(Modifier.size(k.CONTENT_X.dp, k.TAB_ROW.dp)) {
                    Box(
                        Modifier.offset(19.dp, 0.dp).size(176.dp, k.TAB_ROW.dp)
                            .background(if (on) k.tabChip else Color.Transparent, RoundedCornerShape(8.dp))
                            .tap {
                                if (!on) {
                                    s.setSettingsTab(info.tab)
                                    tab = info.tab
                                    picker = null
                                    curve = false
                                    vm.settingsChanged(s)
                                }
                            },
                    )
                    val colour = if (on) rgb(t.selectedForeground) else k.tabOff
                    At(44f - 20f, k.TAB_ROW / 2f - 20f, 40f, 40f) {
                        Canvas(Modifier.fillMaxSize()) { drawIcon(info.icon, colour, if (on) k.tabChip else rgb(t.background3)) }
                    }
                    Box(Modifier.offset(74.5f.dp, 0.dp).size(140.dp, k.TAB_ROW.dp), contentAlignment = Alignment.CenterStart) {
                        S(info.label, 19f, colour, FontWeight.SemiBold)
                    }
                }
            }
            Box(Modifier.height(10.dp))
        }
    }
    if (curve) {
        CurvePage(s, vm, k.CONTENT_X, top, w - k.CONTENT_X, h - top) { curve = false }
    } else {
        val cardW = w - k.CARD_X - k.CARD_RIGHT_GAP
        val contentTop = top + k.CARD_TOP
        val contentH = (h - contentTop).coerceAtLeast(0f)
        val shown = picker
        if (shown != null) {
            Picker(s, vm, shown, k.CARD_X, contentTop, cardW, contentH) { picker = null }
        } else if (tab == SettingsTab.PLUGINS) {
            // the plugins' own cards
            PluginsPage(vm, k.CARD_X, contentTop, cardW, contentH, w, h)
        } else {
            // Info's sizes read from the disk off the main thread, the page built again once they change
            if (tab == SettingsTab.INFO) {
                LaunchedEffect(vm.version) {
                    if (FileWork.off { s.settingsMeasure() }) vm.settingsChanged(s)
                }
            }
            val page = remember(vm.version, tab) { s.settingsPage(tab) }
            val scroll = rememberScrollState()
            val density = LocalDensity.current.density
            LaunchedEffect(tab) {
                val fill = page.fillTop
                if (toFill && tab == SettingsTab.TOOLS && fill != null) scroll.scrollTo((fill * density).toInt())
            }
            val gap = settingsSizes().cardGap
            Box(Modifier.offset(k.CARD_X.dp, contentTop.dp).size(cardW.dp, contentH.dp)) {
                Column(Modifier.fillMaxSize().verticalScroll(scroll)) {
                    page.cards.forEachIndexed { n, card ->
                        if (n > 0) Box(Modifier.height(gap.dp))
                        Card(s, vm, card, onPicker = { picker = it }, onCurve = { curve = true }, onOutcome = onOutcome, canScroll = { scroll.maxValue > 0 })
                    }
                    Box(Modifier.height(20.dp))
                }
            }
        }
    }
    }
    // an alert without buttons (a backup's end, a cleanup's) goes by itself
    val shownNotice = notice
    val shownAlert = alert
    if (shownNotice != null) {
        TitleNotice(screenW, screenH, shownNotice.first, shownNotice.third, shownNotice.second) { notice = null }
    } else if (shownAlert != null) {
        Alert(screenW, screenH, shownAlert.first, shownAlert.second, listOf("OK" to false)) { alert = null }
    }
    confirm?.let { ask ->
        Alert(screenW, screenH, ask.title, ask.message, listOf("Cancel" to false, ask.confirm to ask.destructive)) { choice ->
            confirm = null
            if (choice == 1) onOutcome(s.settingsConfirmed(ask.button))
        }
    }
    working?.let { ProgressOverlay(screenW, screenH, it, null, null) }
}

/** One card: its parts (a title, or a line and a title) and rows. */
@Composable
private fun Card(s: Session, vm: CanvasViewModel, card: SettingsCard, onPicker: (SettingsControl) -> Unit, onCurve: () -> Unit, onOutcome: (SettingsOutcome) -> Unit, canScroll: () -> Boolean) {
    val k = SettingsLook
    val sizes = settingsSizes()
    Column(Modifier.fillMaxWidth().height(card.height.dp).background(k.card, RoundedCornerShape(10.dp))) {
        card.groups.forEach { group ->
            Box(Modifier.fillMaxWidth().height(group.top.dp)) {
                if (group.line) {
                    Box(Modifier.offset(0.dp, sizes.lineY.dp).padding(horizontal = k.INSET.dp).fillMaxWidth().height(2.dp).background(k.separator))
                }
                val title = group.title
                if (title != null) {
                    Box(Modifier.offset(k.INSET.dp, (group.titleY - 12f).dp).height(24.dp), contentAlignment = Alignment.CenterStart) {
                        S(title, 16f, k.label, FontWeight.SemiBold)
                    }
                }
            }
            group.rows.forEach { row -> RowView(s, vm, row, onPicker, onCurve, onOutcome, canScroll) }
        }
    }
}

/** One row of a card. */
@Composable
private fun RowView(s: Session, vm: CanvasViewModel, row: SettingsItem, onPicker: (SettingsControl) -> Unit, onCurve: () -> Unit, onOutcome: (SettingsOutcome) -> Unit, canScroll: () -> Boolean) {
    val t = Look.theme
    val k = SettingsLook
    val inset = k.INSET
    val rowModifier = Modifier.fillMaxWidth().height(row.height.dp)
    val control by rememberUpdatedState(row.control)
    val scrolls by rememberUpdatedState(canScroll)
    when (val kind = row.kind) {
        is SettingsKind.Slider -> {
            var dragging by remember { mutableStateOf(false) }
            Box(rowModifier) {
                NameAndValue(row.label, kind.text, 14f, k.label, k.label, Modifier.padding(horizontal = inset.dp), height = nameSizes.slider, nameBox = 46f, valueBox = 42.5f)
                Canvas(
                    Modifier.fillMaxSize().pointerInput(Unit) {
                        val x0 = (inset + k.THUMB) * density
                        fun at(x: Float) = ((x - x0) / (size.width - 2 * x0).coerceAtLeast(1f)).coerceIn(0f, 1f)
                        fun set(x: Float) {
                            s.settingsSlider(control, at(x))
                            vm.settingsChanged(s)
                        }
                        // a press waits for the way it goes (the core's rule, as the Properties
                        // cards' sliders): up or down, the cards scroll (it is left to them, the
                        // value kept); across, the knob follows the finger; let go before either,
                        // a tap: the knob goes there
                        awaitEachGesture {
                            val down = awaitFirstDown()
                            var way = SliderDrag.UNDECIDED
                            try {
                                while (true) {
                                    val change = awaitPointerEvent().changes.firstOrNull { it.id == down.id } ?: break
                                    if (!change.pressed) {
                                        if (way == SliderDrag.UNDECIDED) set(down.position.x)
                                        break
                                    }
                                    if (way == SliderDrag.UNDECIDED) {
                                        val d = change.position - down.position
                                        way = sliderDrag(d.x / density, d.y / density, scrolls())
                                        if (way == SliderDrag.SCROLL) break
                                    }
                                    if (way == SliderDrag.SLIDER) {
                                        dragging = true
                                        set(change.position.x)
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
                    val x0 = inset * u
                    val x1 = size.width - inset * u
                    val y = 43.5f * u
                    val x = x0 + k.THUMB * u + (x1 - x0 - 2 * k.THUMB * u) * kind.position.coerceIn(0f, 1f)
                    drawRoundRect(k.track, Offset(x0, y - 2 * u), Size(x1 - x0, 4 * u), CornerRadius(2 * u))
                    drawRoundRect(rgb(t.sliderFill), Offset(x0, y - 2 * u), Size(x - x0, 4 * u), CornerRadius(2 * u))
                    drawCircle(rgb(t.thumb), (if (dragging) 15f else k.THUMB) * u, Offset(x, y))
                }
            }
        }
        is SettingsKind.Toggle -> Row(
            rowModifier.tap {
                s.settingsToggle(row.control, !kind.on)
                vm.settingsChanged(s)
            }.padding(horizontal = inset.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(Modifier.weight(1f)) { RowLabel(row.label) }
            Canvas(Modifier.size(51.dp, 31.dp)) {
                drawRoundRect(if (kind.on) rgb(t.accent1) else k.toggleOff, cornerRadius = CornerRadius(size.height / 2))
                val x = if (kind.on) size.width - size.height / 2 else size.height / 2
                drawCircle(Color.White, 13.5f * density, Offset(x, size.height / 2))
            }
        }
        is SettingsKind.Choice -> Row(
            rowModifier.tap { onPicker(row.control) }.padding(start = inset.dp, end = (inset - 5.75f).dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            NameAndValue(row.label, kind.value, 16.1f, k.label, rgb(t.foreground), Modifier.weight(1f))
            Canvas(Modifier.size(25.dp)) { drawIcon(Icon.CHEVRON, rgb(t.foreground), k.card) }
        }
        is SettingsKind.Disclosure -> Row(
            rowModifier.tap { if (row.control is SettingsControl.PressureCurve) onCurve() }.padding(start = inset.dp, end = (inset - 5.75f).dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(Modifier.weight(1f)) { RowLabel(row.label) }
            Canvas(Modifier.size(25.dp)) { drawIcon(Icon.CHEVRON, rgb(t.foreground), k.card) }
        }
        is SettingsKind.Segments -> Column(rowModifier.padding(horizontal = inset.dp)) {
            Box(Modifier.height(36.25f.dp).padding(bottom = 3f.dp), contentAlignment = Alignment.CenterStart) { RowLabel(row.label, nameSizes.segments) }
            Row(Modifier.fillMaxWidth().height(32.dp).background(k.segmentTrack, RoundedCornerShape(8.dp)).padding(2.dp)) {
                kind.labels.forEachIndexed { i, label ->
                    val on = i.toUInt() == kind.chosen
                    Box(
                        Modifier.weight(1f).fillMaxHeight().background(if (on) k.segmentChip else Color.Transparent, RoundedCornerShape(6.dp))
                            .tap {
                                s.settingsSegment(row.control, i.toUInt())
                                vm.settingsChanged(s)
                            },
                        contentAlignment = Alignment.Center,
                    ) { FitSegment(label, 13.3f, rgb(t.text)) }
                }
            }
        }
        is SettingsKind.Value -> Row(rowModifier.padding(horizontal = inset.dp), verticalAlignment = Alignment.CenterVertically) {
            NameAndValue(row.label, kind.text, 14f, k.label, k.value)
        }
        is SettingsKind.Field -> FieldRow(s, vm, row, kind, rowModifier)
        is SettingsKind.Colour -> Row(rowModifier.padding(horizontal = inset.dp), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.weight(1f)) { RowLabel(row.label) }
            Canvas(Modifier.size(29.5f.dp)) { drawCircle(rgb(kind.rgb)) }
        }
        is SettingsKind.Button -> Box(rowModifier.padding(start = inset.dp, end = inset.dp, top = 3.dp, bottom = 3.dp)) {
            Row(
                Modifier.fillMaxSize().background(k.button, RoundedCornerShape(8.dp)).clickable {
                    onOutcome(s.settingsButton(row.control))
                    vm.settingsChanged(s)
                },
                horizontalArrangement = androidx.compose.foundation.layout.Arrangement.Center,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                val icon = kind.icon
                if (icon != null) {
                    Canvas(Modifier.size(36.dp).padding(end = 6.dp)) { drawIcon(icon, k.buttonText, k.button) }
                }
                FitName(row.label, 16f, k.buttonText, FontWeight.Normal, height = 44f, align = TextAlign.Center)
            }
        }
        is SettingsKind.Keys -> {
            val shortcut = (row.control as? SettingsControl.Shortcut)?.shortcut
            Row(rowModifier.padding(horizontal = inset.dp), verticalAlignment = Alignment.CenterVertically) {
                Box(
                    Modifier.weight(1f).fillMaxHeight().tap {
                        if (shortcut != null) s.settingsRecordKeys(shortcut)
                        vm.settingsChanged(s)
                    },
                    contentAlignment = Alignment.CenterStart,
                ) {
                    NameAndValue(row.label, kind.text ?: "", 14f, k.label, if (kind.recording) rgb(t.accent1) else k.label, Modifier.padding(end = 8.dp))
                }
                Box(Modifier.width(23.dp).fillMaxHeight(), contentAlignment = Alignment.Center) {
                    if (kind.clear && !kind.recording && shortcut != null) {
                        Canvas(Modifier.size(25.8f.dp).tap {
                            onOutcome(s.settingsClearKeys(shortcut))
                            vm.settingsChanged(s)
                        }) { drawIcon(Icon.CLEAR_KEYS, k.clear, k.card) }
                    }
                }
            }
        }
    }
}

/** How wide a row's field is while typed in, where there is room. */
private const val FIELD = 240f

/** A value typed into the row: a whole number, or the project's name. */
@Composable
private fun FieldRow(s: Session, vm: CanvasViewModel, row: SettingsItem, kind: SettingsKind.Field, modifier: Modifier) {
    val k = SettingsLook
    var editing by remember { mutableStateOf<String?>(null) }
    val focus = remember { FocusRequester() }
    fun commit() {
        val typed = editing ?: return
        editing = null
        s.settingsText(row.control, typed)
        vm.settingsChanged(s)
    }
    Row(modifier.padding(horizontal = k.INSET.dp).tap { if (editing == null) editing = kind.text }, verticalAlignment = Alignment.CenterVertically) {
        val typed = editing
        if (typed == null) {
            NameAndValue(row.label, kind.text, 14f, k.label, k.field)
        } else {
            BoxWithConstraints(Modifier.weight(1f)) {
                // (the field takes half of a row too narrow for it and the name)
                val inner = maxWidth.value
                val field = if (labelWidth(row.label, 14f, FontWeight.Medium) + FIELD <= inner) FIELD else minOf(FIELD, inner / 2f)
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    Box(Modifier.weight(1f)) { RowLabel(row.label) }
                    EndCaretField(
                        typed,
                        onValueChange = { editing = it },
                        modifier = Modifier.width(field.dp).focusRequester(focus).onFocusChanged { if (!it.isFocused && editing != null) commit() },
                        singleLine = true,
                        textStyle = TextStyle(color = k.field, fontSize = units(14f), fontFamily = Look.family, textAlign = TextAlign.End),
                        keyboardOptions = KeyboardOptions(keyboardType = if (kind.number) KeyboardType.Number else KeyboardType.Text, imeAction = ImeAction.Done),
                        keyboardActions = KeyboardActions(onDone = { commit() }),
                    )
                }
            }
            LaunchedEffect(Unit) { focus.requestFocus() }
        }
    }
}

/** A choice row's list pushed over the cards: a way back, then its items. */
@Composable
private fun Picker(s: Session, vm: CanvasViewModel, control: SettingsControl, left: Float, top: Float, width: Float, height: Float, onBack: () -> Unit) {
    val t = Look.theme
    val k = SettingsLook
    val choices = remember(vm.version, control) { s.settingsChoices(control) }
    // the way back and the items scroll together when the list is longer than the room
    Box(Modifier.offset(left.dp, top.dp).size(width.dp, height.coerceAtLeast(0f).dp)) {
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
            Row(Modifier.size(120.dp, 44.dp).tap(onBack), verticalAlignment = Alignment.CenterVertically) {
                Canvas(Modifier.size(24.dp, 40.dp)) { drawIcon(Icon.BACK, k.back, rgb(t.background3)) }
                S(choices.back, 17f, k.back)
            }
            choices.items.forEachIndexed { i, item ->
                val on = choices.chosen == i.toUInt()
                Box(
                    Modifier.size(width.dp, k.PICKER_ROW.dp).background(if (on) k.pickerSelected else rgb(t.background3))
                        .clickable {
                            s.settingsChoose(control, i.toUInt())
                            vm.settingsChanged(s)
                            onBack()
                        },
                    contentAlignment = Alignment.CenterStart,
                ) { Box(Modifier.padding(start = 16.dp)) { S(item, 16f, rgb(t.text)) } }
                Box(Modifier.size(width.dp, 1.dp).background(rgb(t.background4)))
            }
            Box(Modifier.height(10.dp))
        }
    }
}

/**
 * The pressure curve page: the way back, the title, the square with its grid, the line through
 * its points, and Reset. A press adds a point (or takes the one under it) to drag; a tap on an
 * inner point opens its menu with Delete.
 */
@Composable
private fun CurvePage(s: Session, vm: CanvasViewModel, left: Float, top: Float, width: Float, height: Float, onBack: () -> Unit) {
    val t = Look.theme
    val k = SettingsLook
    var menu by remember { mutableStateOf<Pair<UInt, Offset>?>(null) }
    val view = remember(vm.version) { s.pressureCurve() }
    Box(Modifier.offset(left.dp, top.dp).size(width.dp, height.dp).background(k.page, RoundedCornerShape(topEnd = 10.dp)).blockTouches())
    Row(Modifier.offset(left.dp, (top + k.CURVE_BACK_Y - 22f).dp).size(140.dp, 44.dp).tap(onBack), verticalAlignment = Alignment.CenterVertically) {
        Canvas(Modifier.size(40.dp, 54.dp)) { drawIcon(Icon.BACK, k.back, k.page) }
        S("Properties", 17f, k.back)
    }
    Box(Modifier.offset((left + k.CURVE_TITLE_X).dp, (top + k.CURVE_TITLE_Y - 12f).dp).height(24.dp), contentAlignment = Alignment.CenterStart) {
        S("Pressure Curve", 17.5f, rgb(t.foreground), FontWeight.SemiBold)
    }
    val room = (height - k.CURVE_TOP - k.CURVE_RESET_GAP - 44f - 20f).coerceAtLeast(80f)
    val side = (width - 2 * k.CURVE_MARGIN).coerceAtMost(room).coerceAtLeast(80f)
    val sqLeft = left + width / 2f - side / 2f
    val sqTop = top + k.CURVE_TOP
    // a point's reach, grown on a screen where small targets grow
    val reach = k.CURVE_REACH / side * LocalTouchGrowth.current
    Canvas(
        Modifier.offset(sqLeft.dp, sqTop.dp).size(side.dp, side.dp).pointerInput(Unit) {
            fun unit(p: Offset) = Pair(p.x / size.width, 1f - p.y / size.height)
            awaitEachGesture {
                val down = awaitFirstDown()
                if (menu != null) {
                    menu = null
                    return@awaitEachGesture
                }
                val (ux, uy) = unit(down.position)
                val existed = s.pressureCurvePointAt(ux, uy, reach) != null
                val index = s.pressureCurvePress(ux, uy, reach) ?: return@awaitEachGesture
                vm.settingsChanged(s)
                var moved = false
                drag(down.id) {
                    val (mx, my) = unit(it.position)
                    s.pressureCurveMove(index, mx, my)
                    vm.settingsChanged(s)
                    moved = true
                    it.consume()
                }
                if (!moved && existed && s.pressureCurveCanDelete(index)) {
                    menu = index to Offset(sqLeft + down.position.x / density, sqTop + down.position.y / density)
                }
            }
        },
    ) {
        val u = density
        val sw = size.width
        for (n in 1..3) {
            val f = n / 4f
            val colour = if (n == 2) k.graphMiddle else k.graphGrid
            drawLine(colour, Offset(sw * f, 0f), Offset(sw * f, sw), u)
            drawLine(colour, Offset(0f, sw * f), Offset(sw, sw * f), u)
        }
        drawRect(k.graphEdge, style = Stroke(u))
        val steps = (view.line.size - 1).coerceAtLeast(1)
        val path = Path()
        view.line.forEachIndexed { i, y ->
            val px = sw * i / steps
            val py = sw * (1f - y)
            if (i == 0) path.moveTo(px, py) else path.lineTo(px, py)
        }
        drawPath(path, k.curve, style = Stroke(u))
        view.xs.zip(view.ys).forEach { (px, py) ->
            val c = Offset(sw * px, sw * (1f - py))
            val d = 5f * u
            val diamond = Path().apply {
                moveTo(c.x, c.y - d)
                lineTo(c.x + d, c.y)
                lineTo(c.x, c.y + d)
                lineTo(c.x - d, c.y)
                close()
            }
            drawPath(diamond, k.curvePoint)
        }
    }
    val resetTop = sqTop + side + k.CURVE_RESET_GAP
    Box(
        Modifier.offset((sqLeft - k.CURVE_RESET_OUT).dp, resetTop.dp).size((side + 2 * k.CURVE_RESET_OUT).dp, 44.dp)
            .background(k.curveReset, RoundedCornerShape(8.dp)).clickable {
                s.pressureCurveReset()
                menu = null
                vm.settingsChanged(s)
            },
        contentAlignment = Alignment.Center,
    ) { S("Reset", 17f, Color.White) }
    val open = menu
    if (open != null) {
        MenuAbove(left + width, open.second.x, open.second.y, 150f, listOf(listOf(open.first to "Delete")), onClose = { menu = null }) { index ->
            s.pressureCurveDelete(index)
            menu = null
            vm.settingsChanged(s)
        }
    }
}
