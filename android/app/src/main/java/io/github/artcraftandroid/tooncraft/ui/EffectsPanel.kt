package io.github.artcraftandroid.tooncraft.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import io.github.artcraftandroid.tooncraft.canvas.CanvasViewModel
import io.github.artcraftandroid.tooncraft.core.EffectCard
import io.github.artcraftandroid.tooncraft.core.EffectControl
import io.github.artcraftandroid.tooncraft.core.EffectInfo
import io.github.artcraftandroid.tooncraft.core.EffectRow
import io.github.artcraftandroid.tooncraft.core.EffectRowKind
import io.github.artcraftandroid.tooncraft.core.Icon
import io.github.artcraftandroid.tooncraft.core.LayerList
import io.github.artcraftandroid.tooncraft.core.Session
import io.github.artcraftandroid.tooncraft.core.effectIcon
import io.github.artcraftandroid.tooncraft.core.effectListTop
import io.github.artcraftandroid.tooncraft.core.effectPageSizes
import io.github.artcraftandroid.tooncraft.core.fieldLeft
import io.github.artcraftandroid.tooncraft.core.fieldWidth
import io.github.artcraftandroid.tooncraft.core.nextCardTop
import io.github.artcraftandroid.tooncraft.core.scrollWithin

/** The Effects card's header and its rows' height. */
private val HEADER get() = cardMetrics.header
private val ROW get() = cardMetrics.effectRow

/** An effect's row: inset from the card's sides, its corners rounded. */
private const val ROW_INSET = 2f
private const val ROW_RADIUS = 8f

/** How tall the Effects card is with [count] effects. */
fun effectsCardHeight(count: Int): Float = io.github.artcraftandroid.tooncraft.core.effectsCardHeight(count.toUInt())

/** An effect's badge: a round disc with its kind's icon (our own drawings) in it. */
@Composable
private fun Badge(x: Float, y: Float, kind: Long) {
    val accent = rgb(Look.theme.accent1)
    val disc = rgb(Look.theme.effectDisc)
    val z = remember { effectPageSizes() }
    val icon = remember(kind) { effectIcon(kind) }
    val r = z.badge / 2f
    At(x - r, y - r, z.badge, z.badge) { Canvas(Modifier.fillMaxSize()) { drawCircle(disc, r * density) } }
    if (icon != null) {
        val g = z.badgeIcon
        At(x - g / 2f, y - g / 2f, g, g) { Canvas(Modifier.fillMaxSize()) { drawIcon(icon, accent, disc) } }
    }
}

/** The room at a row's right its eye takes (presses there are the eye's). */
private const val EYE_ROOM = 50f

/**
 * Effect [e]'s row [w] wide, from its own top left: a rounded strip inset from the card's sides (the
 * selected one in the accent, those selected beside it in the second selection colour), the badge,
 * the name (or the field renaming it) and the eye.
 */
@Composable
private fun EffectListRow(s: Session, vm: CanvasViewModel, row: Boolean, e: EffectInfo, w: Float) {
    val t = Look.theme
    val ground = when {
        e.selected -> t.rowSelected
        e.secondary -> t.rowSecondary
        else -> t.effectRow
    }
    val ink = rgb(inkOn(ground))
    Box(Modifier.offset(ROW_INSET.dp, 0.dp).size((w - 2 * ROW_INSET).dp, ROW.dp).background(rgb(ground), RoundedCornerShape(ROW_RADIUS.dp)))
    Badge(26f, ROW / 2f, e.kind)
    At(cardMetrics.effectNameX, 0f, w - 104f, ROW) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.CenterStart) {
            if (vm.renamingEffect == (row to e.id)) {
                // Rename: typed in place, kept when typing ends
                var typed by remember(e.id) { mutableStateOf(e.name) }
                var wasFocused by remember(e.id) { mutableStateOf(false) }
                val focus = remember { androidx.compose.ui.focus.FocusRequester() }
                fun keep() {
                    if (vm.renamingEffect == (row to e.id)) {
                        vm.renamingEffect = null
                        if (s.renameEffect(row, e.id, typed)) vm.changed()
                    }
                }
                EndCaretField(
                    typed,
                    onValueChange = { typed = it },
                    singleLine = true,
                    textStyle = TextStyle(color = ink, fontSize = units(15f), fontFamily = Look.family),
                    cursorBrush = SolidColor(ink),
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                    keyboardActions = KeyboardActions(onDone = { keep() }),
                    modifier = Modifier.fillMaxWidth().focusRequester(focus).onFocusChanged { if (it.isFocused) wasFocused = true else if (wasFocused) keep() },
                )
                androidx.compose.runtime.LaunchedEffect(e.id) { focus.requestFocus() }
            } else {
                Label(e.name, 15f, if (e.visible) ink else ink.copy(alpha = 0.5f))
            }
        }
    }
    At(w - 44f, 1f, 38f, 38f) {
        RowIconButton(if (e.visible) Icon.EYE else Icon.EYE_CLOSED, ink, rgb(ground), Modifier.fillMaxSize()) {
            s.setEffectVisible(row, e.id, !e.visible)
            vm.changed()
        }
    }
}

/**
 * The Effects card from [y] and, under it, the selected effect's settings card: rows to select
 * (a tap; swiped to the right, beside the selected one), show or hide (the eye), delete (swiped to
 * the left) and reorder (held, then dragged), "+" for [onAdd]; a colour well calls [onColourWell]
 * with the point under it. Returns the bottom of what it drew.
 */
@Composable
fun EffectsCards(
    s: Session,
    vm: CanvasViewModel,
    x: Float,
    y: Float,
    w: Float,
    row: Boolean,
    onAdd: () -> Unit,
    onColourWell: (Float, Float) -> Unit,
    onLink: (EffectControl) -> Unit = {},
    onMenu: (Boolean, Boolean, Float, Float) -> Unit = { _, _, _, _ -> },
    onChoice: (Boolean, ULong, EffectControl) -> Unit = { _, _, _ -> },
): Float {
    val t = Look.theme
    val version = vm.version
    val list = remember(version, row) { s.effects(row) }
    val height = effectsCardHeight(list.size)
    CardBack(x, y, w, height, "Effects")
    val k = cardMetrics
    // a tap on the header (beside the "+"): its menu, pointing at the title
    Box(Modifier.offset(x.dp, y.dp).size((w - k.addRight - k.addBox / 2f).dp, HEADER.dp).clickable { onMenu(row, true, x + effectMenuHeaderX, y + HEADER / 2f) })
    At(x + w - k.addRight - k.addBox / 2f, y + HEADER / 2f - k.addBox / 2f, k.addBox, k.addBox) {
        Canvas(Modifier.fillMaxSize().clickable(onClick = onAdd)) { drawIcon(Icon.ADD, rgb(t.cardGlyph), rgb(t.card)) }
    }
    // the rows, where a drag puts them: a tap selects one (the selected one: its menu), one swiped
    // to the right joins the selected ones (or leaves them), to the left uncovers Delete, and one
    // held lifts to be dragged elsewhere (the eyes and a name being typed take their own presses)
    val listTop = y + HEADER
    val drag = rememberListDrag(s, if (row) LayerList.ROW_EFFECTS else LayerList.EFFECTS)
    val view = drag.view()
    val out = drag.swipes()
    val latestList by rememberUpdatedState(list)
    val latestRenaming by rememberUpdatedState(vm.renamingEffect)
    val latestOut by rememberUpdatedState(out)
    val latestTop by rememberUpdatedState(listTop)
    val panel by rememberUpdatedState(LocalPanelScroll.current)
    Box(
        Modifier.offset(x.dp, listTop.dp).size(w.dp, (ROW * list.size).dp).pointerInput(row) {
            listGestures(
                s,
                drag,
                w,
                visible = { ROW * latestList.size },
                pick = { px, py ->
                    val i = (py / ROW).toInt()
                    val e = latestList.getOrNull(i)
                    // the eye's corner is the eye's, unless the row's Delete shows there
                    val clear = px < w - EYE_ROOM || latestOut.any { it.index.toInt() == i && it.offset < 0f }
                    i.takeIf { py >= 0f && clear && e != null && latestRenaming != (row to e.id) }
                },
                onChange = { vm.changed() },
                onScroll = { d -> panel?.scroll?.invoke(d) },
            ) { i ->
                val e = latestList.getOrNull(i) ?: return@listGestures
                // a tap on the selected effect opens its menu, pointing at the row's left edge
                if (e.selected) {
                    onMenu(row, false, x, latestTop + ROW * i + ROW / 2f)
                } else {
                    s.selectEffect(e.id)
                    vm.changed()
                }
            }
        },
    )
    list.forEachIndexed { i, e ->
        val held = view?.takeIf { it.index.toInt() == i }
        // its place stays empty while its picture is dragged
        if (held != null && !held.inPlace) return@forEachIndexed
        val ry = listTop + drag.top(view, i, i * ROW)
        // swiped: the row moved right over the strip behind it, or left off its Delete
        val (swipe, actions) = drag.shift(view, out, i)
        if (swipe > 0f) SwipeStrip(x + ROW_INSET, ry, swipe, ROW)
        ActionStrip(x, ry, w, ROW, swipe, actions)
        key(e.id) {
            MovedRow(x + swipe, ry, w, ROW, held?.scale ?: 1f, 1f) { EffectListRow(s, vm, row, e, w) }
        }
    }
    view?.preview?.let { p ->
        val e = list.getOrNull(view.index.toInt()) ?: return@let
        MovedRow(x + p.x - w / 2f, listTop + p.y - p.height / 2f, w, p.height, 1f, p.alpha) { EffectListRow(s, vm, row, e, w) }
        CountBadge(x + p.x + p.width / 2f, listTop + p.y - p.height / 2f, view.count)
    }
    var bottom = y + height
    val cards = remember(version, row) { s.effectCards(row) }
    cards.forEach { card -> bottom = SettingsCard(s, vm, x, nextCardTop(bottom), w, row, card, onColourWell, onLink = onLink, onChoice = onChoice) }
    return bottom
}

/** The Effects card's menu's measures, the core's. */
private val effectMenuHeaderX get() = io.github.artcraftandroid.tooncraft.core.effectMenuSizes().headerX

/**
 * The Effects card's menu left of the Properties panel, its arrow's tip at ([ax], [ay]): Rename,
 * Copy, Paste, Deselect | Delete | Rasterize Effects from the selected effect's row ([header]
 * false), Paste | Rasterize Effects from the header (what applies, the core's), each with its icon.
 */
@Composable
fun EffectMenuPopover(s: Session, vm: CanvasViewModel, screenH: Float, row: Boolean, header: Boolean, ax: Float, ay: Float, onClose: () -> Unit) {
    val t = Look.theme
    val z = Look.sizes
    val groups = remember(vm.version, row, header) { s.effectMenu(row, header) }
    val rows = groups.sumOf { it.size }
    if (rows == 0) {
        onClose()
        return
    }
    val m = io.github.artcraftandroid.tooncraft.core.effectMenuSizes()
    val card = io.github.artcraftandroid.tooncraft.core.effectMenuCard(ax, ay, groups.size.toUInt(), rows.toUInt(), 0f, screenH)
    val source = remember { androidx.compose.foundation.interaction.MutableInteractionSource() }
    Box(Modifier.fillMaxSize().clickable(interactionSource = source, indication = null, onClick = onClose))
    Box(Modifier.offset(card.x.dp, card.y.dp).size(card.width.dp, card.height.dp).popoverCard().blockTouches())
    // the arrow, pointing right at the row
    val tipY = ay.coerceIn(card.y + 20f, card.y + card.height - 20f)
    At(card.x + card.width - 1f, tipY - 13f, ax - (card.x + card.width - 1f), 26f) {
        Canvas(Modifier.fillMaxSize()) {
            drawPath(androidx.compose.ui.graphics.Path().apply {
                moveTo(0f, 0f)
                lineTo(size.width, size.height / 2f)
                lineTo(0f, size.height)
                close()
            }, rgb(t.background3))
        }
    }
    var y = card.y + z.menuPad
    groups.forEachIndexed { g, group ->
        if (g > 0) {
            Box(Modifier.offset(card.x.dp, (y + z.menuGap).dp).size(card.width.dp, 1.dp).background(rgb(t.separator)))
            y += 2f * z.menuGap + 1f
        }
        for (action in group) {
            At(card.x, y, card.width, m.row) {
                Box(
                    Modifier.fillMaxSize().clickable {
                        onClose()
                        if (action == io.github.artcraftandroid.tooncraft.core.EffectAction.RENAME) {
                            vm.renamingEffect = s.effects(row).firstOrNull { it.selected }?.let { row to it.id }
                        } else if (s.effectAction(row, action)) {
                            vm.changed()
                        }
                    },
                ) {
                    At(z.editorMenuIconX - m.icon / 2f, (m.row - m.icon) / 2f, m.icon, m.icon) {
                        Canvas(Modifier.fillMaxSize()) { drawIcon(io.github.artcraftandroid.tooncraft.core.effectActionIcon(action), rgb(t.menuLabel), rgb(t.background3)) }
                    }
                    At(z.menuLabelX, 0f, card.width - z.menuLabelX, m.row) {
                        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.CenterStart) {
                            Label(io.github.artcraftandroid.tooncraft.core.effectActionLabel(action), 16.5f, rgb(t.menuLabel))
                        }
                    }
                }
            }
            y += m.row
        }
    }
}

/** The height of a card of settings rows: its header and rows (an untitled one a little room round its rows). */
fun settingsCardHeight(card: EffectCard): Float =
    settingsCardHead(card) + card.rows.sumOf { it.height.toDouble() }.toFloat() + if (card.title.isEmpty()) 4f else 0f

/** A card's head over its rows: none (a little space) for an untitled one, a path layer's Corner Radius. */
fun settingsCardHead(card: EffectCard): Float = if (card.title.isEmpty()) 8f else cardMetrics.header

/**
 * A card of settings rows at [x], [top], [w] wide (an effect's, or a path layer's): its title and rows. A list row
 * calls [onChoice] with the card's row flag and id and the row, for the page it pushes. Returns its bottom.
 */
@Composable
fun SettingsCard(
    s: Session,
    vm: CanvasViewModel,
    x: Float,
    top: Float,
    w: Float,
    row: Boolean,
    card: EffectCard,
    onColourWell: (Float, Float) -> Unit,
    onTypeface: () -> Unit = {},
    onLink: (EffectControl) -> Unit = {},
    onChoice: (Boolean, ULong, EffectControl) -> Unit = { _, _, _ -> },
): Float {
    val cardH = settingsCardHeight(card)
    CardBack(x, top, w, cardH, card.title)
    var ry = top + settingsCardHead(card)
    card.rows.forEach { spec ->
        SettingRow(s, vm, x, ry, w, row, card.id, spec, onColourWell, onTypeface, onLink, onChoice)
        ry += spec.height
    }
    return top + cardH
}

/** One row of an effect's settings card. */
@Composable
internal fun SettingRow(
    s: Session,
    vm: CanvasViewModel,
    x: Float,
    y: Float,
    w: Float,
    row: Boolean,
    id: ULong,
    spec: EffectRow,
    onColourWell: (Float, Float) -> Unit,
    onTypeface: () -> Unit,
    onLink: (EffectControl) -> Unit,
    onChoice: (Boolean, ULong, EffectControl) -> Unit = { _, _, _ -> },
) {
    val t = Look.theme
    val m = cardMetrics
    when (val k = spec.kind) {
        is EffectRowKind.Slider -> {
            val span = (k.max - k.min).coerceAtLeast(1e-6f)
            val at = ((k.value - k.min) / span).coerceIn(0f, 1f)
            val from = if (k.bipolar) ((0f - k.min) / span).coerceIn(0f, 1f) else 0f
            SliderRow(x, y, w, spec.label, k.text, at, from, k.unit, k.min, k.max) {
                s.setEffectNumber(row, id, spec.control, k.min + it * (k.max - k.min))
                vm.changed()
            }
        }
        is EffectRowKind.Toggle -> {
            ToggleRow(x, y, w, spec.label, k.on) {
                s.setEffectFlag(row, id, spec.control, !k.on)
                vm.changed()
            }
        }
        is EffectRowKind.Colour -> {
            RowLabel(x, y, w, m.middle, spec.label)
            val cx = x + w - m.pad - 15f
            val cy = y + m.middle
            At(cx - 18f, cy - 18f, 36f, 36f) {
                Canvas(
                    Modifier.fillMaxSize().clickable {
                        if (s.editCardColour(row, id, spec.control)) onColourWell(cx, cy - 15f)
                        vm.changed()
                    },
                ) {
                    val u = density
                    val r = 15f * u
                    if (k.stops.isEmpty()) {
                        // a checker's halves under the colour, so its alpha shows
                        checkerDisc(r)
                        drawCircle(Color(k.r.coerceIn(0f, 1f), k.g.coerceIn(0f, 1f), k.b.coerceIn(0f, 1f), k.a.coerceIn(0f, 1f)), r)
                    } else {
                        // a gradient: its colours evenly spaced across the well at 45°, over the checker
                        gradientWell(k.stops, r, checker = true)
                    }
                    drawCircle(rgb(t.fieldBorder), r, style = Stroke(u))
                }
            }
        }
        is EffectRowKind.Choice -> {
            // the row pushes its list's page over the panel (the Typeface row its own, its list long, each name in its
            // own font)
            val typeface = spec.control == EffectControl.TEXT_TYPEFACE
            ChoiceRow(x, y, w, spec.label, k.options.getOrElse(k.chosen.toInt()) { "" }) {
                if (typeface) onTypeface() else onChoice(row, id, spec.control)
            }
        }
        is EffectRowKind.Number -> {
            RowLabel(x, y, w, m.middle, spec.label)
            var typed by remember(k.text) { mutableStateOf(k.text) }
            val fieldX = x + w - m.pad - 110f
            Box(
                Modifier.offset(fieldX.dp, (y + m.middle - 16f).dp).size(110.dp, 32.dp)
                    .background(rgb(t.field), RoundedCornerShape(8.dp)).padding(horizontal = 10.dp),
                contentAlignment = Alignment.CenterEnd,
            ) {
                val commit = {
                    typed.trim().replace(',', '.').toFloatOrNull()?.let { s.setEffectNumber(row, id, spec.control, it) }
                    vm.changed()
                }
                EndCaretField(
                    typed,
                    { typed = it },
                    Modifier.fillMaxWidth(),
                    singleLine = true,
                    textStyle = TextStyle(color = rgb(t.foreground), fontSize = units(15f), fontFamily = Look.family, textAlign = androidx.compose.ui.text.style.TextAlign.End),
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal, imeAction = ImeAction.Done),
                    keyboardActions = KeyboardActions(onDone = { commit() }),
                    cursorBrush = SolidColor(rgb(t.foreground)),
                )
            }
        }
        is EffectRowKind.Fields -> {
            // side by side as the Transform card's, each labelled inside on its left
            val n = k.fields.size.coerceAtLeast(1).toUInt()
            val fieldW = fieldWidth(w, n)
            k.fields.forEachIndexed { i, f ->
                var typed by remember(f.text) { mutableStateOf(f.text) }
                val commit = {
                    // an angle's field shows its degree sign
                    typed.trim().replace(',', '.').removeSuffix("°").toFloatOrNull()?.let { s.setEffectNumber(row, id, f.control, it) }
                    vm.changed()
                }
                Box(
                    Modifier.offset((x + fieldLeft(w, n, i.toUInt())).dp, (y + m.fieldTop).dp).size(fieldW.dp, m.fieldHeight.dp)
                        .background(rgb(t.field), RoundedCornerShape(8.dp))
                        .border(1.dp, rgb(t.fieldBorder), RoundedCornerShape(8.dp)),
                ) {
                    Box(Modifier.fillMaxSize().padding(start = m.fieldInset.dp), contentAlignment = Alignment.CenterStart) { Label(f.label, 14f, rgb(t.label)) }
                    EndCaretField(
                        typed,
                        { typed = it },
                        Modifier.fillMaxWidth().align(Alignment.CenterEnd).padding(end = m.fieldInset.dp),
                        singleLine = true,
                        textStyle = TextStyle(color = rgb(t.foreground), fontSize = units(15f), fontFamily = Look.family, textAlign = androidx.compose.ui.text.style.TextAlign.End),
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number, imeAction = ImeAction.Done),
                        keyboardActions = KeyboardActions(onDone = { commit() }),
                        cursorBrush = SolidColor(rgb(t.foreground)),
                    )
                }
            }
        }
        is EffectRowKind.Text -> {
            RowLabel(x, y, w, m.middle, spec.label)
            val valueX = x + w / 2f
            val valueW = w / 2f - m.pad
            val valueY = y + m.middle - 15.5f
            if (k.editable) {
                var typed by remember(k.text) { mutableStateOf(k.text) }
                val commit = {
                    if (typed != k.text) s.setEffectText(row, id, spec.control, typed)
                    vm.changed()
                }
                Box(Modifier.offset(valueX.dp, valueY.dp).size(valueW.dp, 31.dp), contentAlignment = Alignment.CenterEnd) {
                    EndCaretField(
                        typed,
                        { typed = it },
                        Modifier.fillMaxWidth().onFocusChanged { if (!it.isFocused) commit() },
                        singleLine = true,
                        textStyle = TextStyle(color = rgb(t.foreground), fontSize = units(15f), fontFamily = Look.family, textAlign = androidx.compose.ui.text.style.TextAlign.End),
                        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                        keyboardActions = KeyboardActions(onDone = { commit() }),
                        cursorBrush = SolidColor(rgb(t.foreground)),
                    )
                }
            } else {
                At(valueX, valueY, valueW, 31f) {
                    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.CenterEnd) { Label(k.text, 15f, rgb(t.foreground)) }
                }
            }
        }
        is EffectRowKind.Link -> {
            Box(Modifier.offset(x.dp, y.dp).size(w.dp, spec.height.dp).clickable { onLink(spec.control) })
            RowLabel(x, y, w, m.middle, spec.label)
            Chevron(x + w, y + m.middle)
        }
        is EffectRowKind.Button -> {
            Box(
                Modifier.offset((x + 18f).dp, (y + 3f).dp).size((w - 36f).dp, (spec.height - 6f).dp)
                    .background(rgb(k.fill), RoundedCornerShape(8.dp))
                    .clickable {
                        s.pressEffectButton(row, id, spec.control)
                        vm.changed()
                    },
                contentAlignment = Alignment.Center,
            ) { Label(spec.label, 16f, rgb(k.ink), semibold = true) }
        }
    }
}

/**
 * The Add Effect page over the panel ([left], [top], [w] × [h]): back to Properties, the title, a
 * search field and the groups; an effect the layer can't take is greyed.
 */
@Composable
fun AddEffectPage(s: Session, vm: CanvasViewModel, left: Float, top: Float, w: Float, h: Float, row: Boolean, onClose: () -> Unit) {
    val t = Look.theme
    var search by remember { mutableStateOf("") }
    Box(Modifier.offset(left.dp, top.dp).size(w.dp, h.dp).background(rgb(t.background1)).blockTouches())
    At(left + 8f, top + 8f, 130f, 34f) {
        Box(Modifier.fillMaxSize().clickable(onClick = onClose), contentAlignment = Alignment.CenterStart) {
            Label("‹ Properties", 17f, rgb(t.secondaryLabel))
        }
    }
    At(left + 15f, top + 50f, w - 30f, 40f) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.CenterStart) {
            androidx.compose.material3.Text("Effects", color = rgb(t.foreground), fontSize = units(34f), fontFamily = Look.family, fontWeight = FontWeight.Bold, maxLines = 1)
        }
    }
    Box(Modifier.offset((left + 30f).dp, (top + 98f).dp).size((w - 60f).dp, 36.dp).background(rgb(t.search), RoundedCornerShape(10.dp)))
    At(left + 30f, top + 98f, 36f, 36f) { Canvas(Modifier.fillMaxSize()) { drawIcon(Icon.SEARCH, rgb(t.secondaryLabel), rgb(t.search)) } }
    At(left + 66f, top + 98f, w - 104f, 36f) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.CenterStart) {
            EndCaretField(
                search,
                { search = it },
                Modifier.fillMaxWidth(),
                singleLine = true,
                textStyle = TextStyle(color = rgb(t.foreground), fontSize = units(16f), fontFamily = Look.family),
                cursorBrush = SolidColor(rgb(t.foreground)),
            )
        }
    }
    val page = remember(vm.version, row, search) { s.effectPage(row, search) }
    val z = remember { effectPageSizes() }
    // the list under the search field, scrolled (with a fling) once it doesn't fit
    val listTop = top + effectListTop()
    val visible = (top + h - listTop).coerceAtLeast(0f)
    var scroll by remember { mutableFloatStateOf(0f) }
    val shown = scrollWithin(scroll, page.content, visible)
    val latestShown by rememberUpdatedState(shown)
    val latestSpan by rememberUpdatedState(page.content to visible)
    Window(left, listTop, w, visible, onScroll = { d -> scroll = scrollWithin(latestShown + d, latestSpan.first, latestSpan.second) }, canScroll = page.content > visible) {
        for (r in page.rows) {
            val y = listTop + r.y - shown
            if (y >= listTop + visible || y + r.height <= listTop) continue
            val kind = r.kind
            val iconBox = if (kind == null) z.folder else z.icon
            val iconAt = left + z.iconX - iconBox / 2f
            val iconTop = y + r.height / 2f - iconBox / 2f
            if (kind == null) {
                Box(Modifier.offset(left.dp, y.dp).size(w.dp, r.height.dp).background(rgb(t.row)))
                At(iconAt, iconTop, iconBox, iconBox) { Canvas(Modifier.fillMaxSize()) { drawIcon(Icon.FOLDER_BACK, rgb(t.accent1), rgb(t.row)) } }
                At(left + z.textX, y, w - z.textX - 10f, r.height) { Box(Modifier.fillMaxSize(), contentAlignment = Alignment.CenterStart) { Label(r.title, 15f, rgb(t.foreground), semibold = true) } }
                continue
            }
            Box(
                Modifier.offset(left.dp, y.dp).size(w.dp, r.height.dp).clickable(enabled = r.available) {
                    if (s.addEffect(row, kind)) onClose()
                    vm.changed()
                },
            )
            val ink = if (r.available) rgb(t.foreground) else rgb(t.foreground).copy(alpha = 0.35f)
            effectIcon(kind)?.let { icon ->
                At(iconAt, iconTop, iconBox, iconBox) { Canvas(Modifier.fillMaxSize()) { drawIcon(icon, ink, rgb(t.background1)) } }
            }
            At(left + z.textX, y, w - z.textX - 12f, r.height) {
                Box(Modifier.fillMaxSize(), contentAlignment = Alignment.CenterStart) {
                    Label(r.title, 17.5f, ink)
                }
            }
        }
    }
}
