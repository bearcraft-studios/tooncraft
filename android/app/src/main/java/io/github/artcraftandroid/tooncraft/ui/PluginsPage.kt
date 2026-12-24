package io.github.artcraftandroid.tooncraft.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.drag
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import io.github.artcraftandroid.tooncraft.canvas.CanvasViewModel
import io.github.artcraftandroid.tooncraft.core.PanelBody
import io.github.artcraftandroid.tooncraft.core.PanelRow
import io.github.artcraftandroid.tooncraft.core.PluginInfo
import io.github.artcraftandroid.tooncraft.core.PluginPlace
import io.github.artcraftandroid.tooncraft.core.PluginSetting

/** The colours a few preset choices for a plugin's colour setting take, a tap moving to the next. */
private val SETTING_COLOURS = listOf(0x0A84FFu, 0x30D158u, 0xFF9F0Au, 0xFF375Fu, 0xBF5AF2u, 0x64D2FFu, 0xFFD60Au, 0x8E8E93u, 0xFFFFFFu, 0x000000u)

private val quietTaps = MutableInteractionSource()

internal fun Modifier.quietTap(onTap: () -> Unit): Modifier = clickable(interactionSource = quietTaps, indication = null, onClick = onTap)

/** Words on a card, wrapping, in the interface font. */
@Composable
internal fun Words(text: String, size: Float, colour: Color, modifier: Modifier = Modifier, weight: FontWeight = FontWeight.Normal) {
    Text(text, modifier, color = colour, fontSize = units(size), fontFamily = Look.family, fontWeight = weight)
}

/** A card of the page, as Settings' cards are drawn. */
@Composable
internal fun PageCard(content: @Composable () -> Unit) {
    Column(Modifier.fillMaxWidth().background(rgb(Look.theme.settingsCard), RoundedCornerShape(10.dp)).padding(vertical = 3.5.dp)) { content() }
}

@Composable
internal fun Line() {
    Box(Modifier.fillMaxWidth().padding(horizontal = 11.25.dp).height(2.dp).background(rgb(Look.theme.settingsSeparator)))
}

/** A row with a label and a switch, as Settings' toggle rows. */
@Composable
internal fun SwitchRow(label: String, on: Boolean, onSet: (Boolean) -> Unit) {
    val t = Look.theme
    Row(Modifier.fillMaxWidth().height(47.dp).quietTap { onSet(!on) }.padding(horizontal = 11.25.dp), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.weight(1f)) { Words(label, 14f, rgb(t.settingsLabel), weight = FontWeight.Medium) }
        Canvas(Modifier.size(51.dp, 31.dp)) {
            drawRoundRect(if (on) rgb(t.accent1) else rgb(t.toggleOff), cornerRadius = CornerRadius(size.height / 2))
            val x = if (on) size.width - size.height / 2 else size.height / 2
            drawCircle(Color.White, 13.5f * density, Offset(x, size.height / 2))
        }
    }
}

/** A full-width button, as Settings' buttons; red words when it takes something away. */
@Composable
internal fun ButtonRow(label: String, destructive: Boolean = false, onTap: () -> Unit) {
    val t = Look.theme
    Box(Modifier.fillMaxWidth().height(50.dp).padding(horizontal = 11.25.dp, vertical = 3.dp)) {
        Box(Modifier.fillMaxSize().background(rgb(t.button), RoundedCornerShape(8.dp)).clickable(onClick = onTap), contentAlignment = Alignment.Center) {
            Words(label, 16f, if (destructive) Color(0xFFFF453A) else rgb(t.buttonText))
        }
    }
}

/** A slider row: the label and value above a track; the value goes in as the finger lets go. */
@Composable
private fun SliderRow(label: String, least: Float, most: Float, step: Float, value: Float, unit: String, onSet: (Float) -> Unit) {
    val t = Look.theme
    var moved by remember(value) { mutableStateOf<Float?>(null) }
    val shown = moved ?: value
    val whole = step >= 1f && step % 1f == 0f
    val text = (if (whole) Math.round(shown).toString() else String.format(java.util.Locale.ROOT, "%.2f", shown)) + unit
    val set by rememberUpdatedState(onSet)
    Box(Modifier.fillMaxWidth().height(63.dp)) {
        Box(Modifier.fillMaxWidth().height(46.dp).padding(horizontal = 11.25.dp), contentAlignment = Alignment.CenterStart) {
            Words(label, 14f, rgb(t.settingsLabel), weight = FontWeight.Medium)
        }
        Box(Modifier.fillMaxWidth().height(42.5.dp).padding(horizontal = 11.25.dp), contentAlignment = Alignment.CenterEnd) {
            Words(text, 14f, rgb(t.settingsLabel))
        }
        Canvas(
            Modifier.fillMaxSize().pointerInput(least, most, step) {
                val x0 = 17.25f * density
                fun at(x: Float): Float {
                    val along = ((x - x0) / (size.width - 2 * x0).coerceAtLeast(1f)).coerceIn(0f, 1f)
                    val to = least + along * (most - least)
                    return (if (step > 0f) least + Math.round((to - least) / step) * step else to).coerceIn(least, most)
                }
                awaitEachGesture {
                    val down = awaitFirstDown()
                    moved = at(down.position.x)
                    drag(down.id) {
                        moved = at(it.position.x)
                        it.consume()
                    }
                    moved?.let(set)
                }
            },
        ) {
            val u = density
            val x0 = 11.25f * u
            val x1 = size.width - 11.25f * u
            val y = 43.5f * u
            val along = if (most > least) ((shown - least) / (most - least)).coerceIn(0f, 1f) else 0f
            val x = x0 + 6f * u + (x1 - x0 - 12f * u) * along
            drawRoundRect(rgb(t.settingsTrack), Offset(x0, y - 2 * u), Size(x1 - x0, 4 * u), CornerRadius(2 * u))
            drawRoundRect(rgb(t.sliderFill), Offset(x0, y - 2 * u), Size(x - x0, 4 * u), CornerRadius(2 * u))
            drawCircle(rgb(t.thumb), 6f * u, Offset(x, y))
        }
    }
}

/** A colour row: the label, and the colour's well; a tap moves it to the next preset colour. */
@Composable
private fun ColourRow(label: String, colour: UInt, onSet: (UInt) -> Unit) {
    val t = Look.theme
    Row(
        Modifier.fillMaxWidth().height(47.dp).quietTap {
            val at = SETTING_COLOURS.indexOf(colour)
            onSet(SETTING_COLOURS[(at + 1).mod(SETTING_COLOURS.size)])
        }.padding(horizontal = 11.25.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.weight(1f)) { Words(label, 14f, rgb(t.settingsLabel), weight = FontWeight.Medium) }
        Box(Modifier.size(28.dp).background(rgb(colour), CircleShape))
    }
}

/**
 * A folder setting: its label and the folder picked (or None); a tap picks one with the system's
 * folder picker, kept for the plugin alone (its permission kept by the app), and Forget takes it back.
 */
@Composable
private fun FolderRow(vm: CanvasViewModel, key: String, label: String, chosen: String?) {
    val t = Look.theme
    val context = LocalContext.current
    val picker = androidx.activity.compose.rememberLauncherForActivityResult(androidx.activity.result.contract.ActivityResultContracts.OpenDocumentTree()) { tree ->
        if (tree == null) return@rememberLauncherForActivityResult
        runCatching { context.contentResolver.takePersistableUriPermission(tree, io.github.artcraftandroid.tooncraft.canvas.SystemFolders.KEPT) }
        val name = io.github.artcraftandroid.tooncraft.canvas.SystemFolders.shownName(context, tree) ?: tree.lastPathSegment ?: "Folder"
        vm.plugins.folderPicked(key, tree.toString(), name)
        vm.pluginsChanged()
    }
    Row(
        Modifier.fillMaxWidth().height(47.dp).quietTap { picker.launch(null) }.padding(horizontal = 11.25.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.weight(1f)) { Words(label, 14f, rgb(t.settingsLabel), weight = FontWeight.Medium) }
        Words(chosen ?: "None", 14f, rgb(t.secondaryLabel))
    }
    if (chosen != null) {
        Line()
        ButtonRow("Forget $label", destructive = true) {
            vm.plugins.forgetFolder(key)
            vm.pluginsChanged()
        }
    }
}

/** What the Plugins page shows: the plugins here, the store's list, or a plugin's page in it. */
private enum class StoreAt { PLUGINS, BROWSE, PAGE }

/**
 * The Plugins tab of the Settings sheet: Restricted mode and Import at the top, then the plugins from
 * anywhere else under the store's card (Browse and a plugin's page show in its place, [StoreAt]), and
 * those the app comes with, the ones removed under them with Restore. A card for each plugin (its name, version and author, what it does, what it may reach and what it put in the app,
 * why it doesn't run, its settings and rows while it runs, the switch that turns it on, and Remove,
 * which asks first). Importing reads the file, asks with what it says of itself, then takes it in.
 */
@Composable
fun PluginsPage(vm: CanvasViewModel, x: Float, top: Float, w: Float, h: Float, sheetW: Float, sheetH: Float) {
    val t = Look.theme
    val plugins = vm.plugins
    val generation = vm.pluginsVersion
    val list = remember(generation, vm.version) { plugins.plugins() }
    val restricted = remember(generation, vm.version) { plugins.restricted() }
    val context = LocalContext.current
    // a file picked, as it says it is, waiting for Import or Cancel; a refusal or a failure to say
    var offer by remember { mutableStateOf<Pair<ByteArray, io.github.artcraftandroid.tooncraft.core.PluginOffer>?>(null) }
    var told by remember { mutableStateOf<Pair<String, String>?>(null) }
    var removing by remember { mutableStateOf<PluginInfo?>(null) }
    var askingOff by remember { mutableStateOf(false) }
    val browse = vm.pluginBrowse
    var at by remember { mutableStateOf(StoreAt.PLUGINS) }
    val importer = androidx.activity.compose.rememberLauncherForActivityResult(androidx.activity.result.contract.ActivityResultContracts.OpenDocument()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        val bytes = runCatching { context.contentResolver.openInputStream(uri)?.use { it.readBytes() } }.getOrNull()
        if (bytes == null) {
            told = "Can't Import" to "The file couldn't be read."
            return@rememberLauncherForActivityResult
        }
        val said = plugins.inspect(bytes)
        val refused = said.refused
        if (refused != null) told = "Can't Import" to refused else offer = bytes to said
    }
    Box(Modifier.offset(x.dp, top.dp).size(w.dp, h.dp)) {
        if (at == StoreAt.BROWSE) {
            PluginBrowsePage(browse, onBack = { at = StoreAt.PLUGINS }) { id ->
                browse.openPage(id)
                at = StoreAt.PAGE
            }
        } else if (at == StoreAt.PAGE) {
            PluginStorePage(
                browse,
                onBack = {
                    browse.closePage()
                    at = StoreAt.BROWSE
                },
                onTurn = { id, on ->
                    plugins.setOn(id, on)
                    vm.pluginsChanged()
                    browse.changed()
                },
                onRemove = { id -> removing = list.find { it.id == id } },
            )
        } else Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(13.dp)) {
            PageCard {
                SwitchRow("Restricted Mode", restricted) { on ->
                    if (on) {
                        plugins.setRestricted(true)
                        vm.pluginsChanged()
                    } else {
                        askingOff = true
                    }
                }
                Words(
                    if (restricted) "Only the plugins that come with ToonCraft run. Turn it off to use plugins from anywhere else."
                    else "Plugins from anywhere else can run. They can do anything ToonCraft can do.",
                    13f, rgb(t.secondaryLabel), modifier = Modifier.padding(start = 11.25.dp, end = 11.25.dp, bottom = 8.dp),
                )
                Line()
                ButtonRow("Import Plugin…") { importer.launch(arrayOf("*/*")) }
            }
            PluginsSection("Community Plugins")
            BrowsePluginsCard(browse) {
                browse.open()
                at = StoreAt.BROWSE
            }
            for (plugin in list) if (!plugin.bundled) PluginCard(vm, plugin) { removing = plugin }
            PluginsSection("Core Plugins")
            for (plugin in list) if (plugin.bundled) PluginCard(vm, plugin) { removing = plugin }
            RemovedCoreCard(remember(generation, vm.version) { plugins.removedCore() }) { id ->
                plugins.restoreCore(id)?.let { told = "Can't Restore" to it }
                vm.pluginsChanged()
            }
            Box(Modifier.height(20.dp))
        }
    }
    offer?.let { (bytes, said) ->
        Alert(sheetW, sheetH, "Import “${said.name}”?", said.message, listOf("Cancel" to false, "Import" to false)) { choice ->
            offer = null
            if (choice == 1) {
                val why = plugins.install(bytes)
                if (why != null) told = "Can't Import" to why
                vm.pluginsChanged()
            }
        }
    }
    vm.storeOffer?.let { said ->
        Alert(sheetW, sheetH, "Install “${said.name}”?", said.message, listOf("Cancel" to false, "Install" to false)) { choice ->
            vm.storeOffer = null
            if (choice == 1) browse.accept()?.let { told = "Can't Install" to it } else browse.decline()
        }
    }
    vm.storeTold?.let { said -> Alert(sheetW, sheetH, "Plugins", said, listOf("OK" to false)) { vm.storeTold = null } }
    removing?.let { plugin ->
        Alert(sheetW, sheetH, "Remove “${plugin.name}”?", "It goes, with its settings and its files.", listOf("Cancel" to false, "Remove" to true)) { choice ->
            removing = null
            if (choice == 1) {
                if (plugins.remove(plugin.id)) browse.removed(plugin.id) else told = "Can't Remove" to "The plugin's files couldn't be removed."
                vm.pluginsChanged()
            }
        }
    }
    if (askingOff) {
        Alert(sheetW, sheetH, "Turn Off Restricted Mode?", plugins.fullAccessWarning(), listOf("Cancel" to false, "Turn Off" to true)) { choice ->
            askingOff = false
            if (choice == 1) {
                plugins.setRestricted(false)
                vm.pluginsChanged()
            }
        }
    }
    told?.let { (title, message) -> Alert(sheetW, sheetH, title, message, listOf("OK" to false)) { told = null } }
}

/** One plugin's card. */
@Composable
private fun PluginCard(vm: CanvasViewModel, plugin: PluginInfo, onRemove: () -> Unit) {
    val t = Look.theme
    val plugins = vm.plugins
    PageCard {
        Column(Modifier.fillMaxWidth().padding(start = 11.25.dp, end = 11.25.dp, top = 8.dp, bottom = 8.dp)) {
            Words(plugin.name, 16f, rgb(t.settingsLabel), weight = FontWeight.SemiBold)
            Words("Version ${plugin.version} · ${plugin.author}", 12f, rgb(t.secondaryLabel), modifier = Modifier.padding(top = 2.dp))
            Words(plugin.description, 14f, rgb(t.settingsLabel), modifier = Modifier.padding(top = 6.dp))
            Words(plugin.access, 12f, rgb(t.secondaryLabel), modifier = Modifier.padding(top = 6.dp))
            if (plugin.adds.isNotEmpty()) {
                Words("Adds: " + plugin.adds.joinToString(", "), 12f, rgb(t.secondaryLabel), modifier = Modifier.padding(top = 2.dp))
            }
            plugin.problem?.let { Words(it, 13f, Color(0xFFFF9F0A), Modifier.padding(top = 6.dp), weight = FontWeight.Medium) }
        }
        Line()
        SwitchRow("On", plugin.on) { on ->
            plugins.setOn(plugin.id, on)
            vm.pluginsChanged()
        }
        for (setting in plugin.settings) {
            Line()
            when (setting) {
                is PluginSetting.Switch -> SwitchRow(setting.label, setting.on) {
                    plugins.setSwitch(setting.key, it)
                    vm.pluginsChanged()
                }
                is PluginSetting.Slider -> SliderRow(setting.label, setting.least, setting.most, setting.step, setting.value, setting.unit) {
                    plugins.setSlider(setting.key, it)
                    vm.pluginsChanged()
                }
                is PluginSetting.Colour -> ColourRow(setting.label, setting.rgb) {
                    plugins.setColour(setting.key, it)
                    vm.pluginsChanged()
                }
                is PluginSetting.Folder -> FolderRow(vm, setting.key, setting.label, setting.chosen)
            }
        }
        val actions = plugin.actions.filter { it.place == PluginPlace.CARD }
        if (actions.isNotEmpty()) Line()
        for (action in actions) ButtonRow(action.label) {
            plugins.runAction(action.key)
            vm.pluginsChanged()
        }
        Line()
        ButtonRow("Remove", destructive = true, onTap = onRemove)
    }
}

/**
 * A plugin's panel, or a filter's, while one shows: a card at the right under the top bar, its title
 * and Done, then its rows as Settings' rows are drawn. A slider is told as it lets go, the rest at
 * once.
 */
@Composable
fun PluginPanelView(vm: CanvasViewModel, w: Float, h: Float) {
    val t = Look.theme
    val plugins = vm.plugins
    val panel = remember(vm.pluginsVersion) { plugins.panel() } ?: return
    val width = 340f
    val left = w - width - 10f
    val top = Look.sizes.topBar + 10f
    Box(Modifier.offset(left.dp, top.dp).width(width.dp).popoverCard().blockTouches()) {
        Column(Modifier.fillMaxWidth().padding(bottom = 10.dp)) {
            Row(Modifier.fillMaxWidth().height(52.dp).padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.weight(1f)) { Words(panel.title, 20f, rgb(t.foreground), weight = FontWeight.Bold) }
                Box(Modifier.quietTap {
                    plugins.closePanel()
                    vm.pluginsChanged()
                }) { Words("Done", 17f, rgb(t.accent1)) }
            }
            Column(Modifier.padding(horizontal = 10.dp).fillMaxWidth().background(rgb(t.settingsCard), RoundedCornerShape(10.dp))) {
                // what the panel holds: rows, drawn as the app's own
                val rows = when (val body = panel.body) {
                    is PanelBody.Rows -> body.rows
                }
                rows.forEachIndexed { i, row ->
                    if (i > 0) Line()
                    val touch = { value: Float ->
                        plugins.panelTouched(i.toUInt(), value)
                        vm.pluginsChanged()
                    }
                    when (row) {
                        is PanelRow.Text -> Words(row.text, 14f, rgb(t.settingsLabel), modifier = Modifier.padding(horizontal = 11.25.dp, vertical = 10.dp))
                        is PanelRow.Slider -> SliderRow(row.label, row.least, row.most, row.step, row.value, row.unit) { touch(it) }
                        is PanelRow.Switch -> SwitchRow(row.label, row.on) { touch(if (it) 1f else 0f) }
                        is PanelRow.Choice -> Row(
                            Modifier.fillMaxWidth().height(47.dp).quietTap { touch(((row.chosen.toInt() + 1) % row.options.size.coerceAtLeast(1)).toFloat()) }.padding(horizontal = 11.25.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Box(Modifier.weight(1f)) { Words(row.label, 14f, rgb(t.settingsLabel), weight = FontWeight.Medium) }
                            // a long name (a bone's, a layer's) on one line, leaving the label its room
                            Box(Modifier.widthIn(max = 190.dp)) { Label(row.options.getOrElse(row.chosen.toInt()) { "" }, 14f, rgb(t.accent1), shorten = true) }
                        }
                        is PanelRow.Button -> ButtonRow(row.label) { touch(1f) }
                        is PanelRow.Colours -> Row(Modifier.fillMaxWidth().height(47.dp).padding(horizontal = 11.25.dp), verticalAlignment = Alignment.CenterVertically) {
                            Box(Modifier.weight(1f)) { Words(row.label, 14f, rgb(t.settingsLabel), weight = FontWeight.Medium) }
                            row.colours.forEachIndexed { k, c ->
                                val ring = row.chosen?.toInt() == k
                                Box(
                                    Modifier.padding(start = 6.dp).size(26.dp).background(if (ring) rgb(t.accent1) else Color.Transparent, CircleShape).padding(3.dp)
                                        .background(rgb(c), CircleShape).quietTap { touch(k.toFloat()) },
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}

/**
 * The question on a start after the app ended with plugins running (it crashed or was killed):
 * whether to start with them off. Until it's answered they don't start.
 */
@Composable
fun SafeModeAsk(vm: CanvasViewModel, w: Float, h: Float) {
    val offer = remember(vm.pluginsVersion) { vm.plugins.safeModeOffer() } ?: return
    Alert(w, h, "Start With Plugins Off?", offer.message, listOf("Keep Them On" to false, "Turn Them Off" to true)) { choice ->
        vm.plugins.answerSafeMode(choice == 1)
        vm.pluginsChanged()
    }
}

/** The rows plugins put in the editor's menu, labelled: their menu items, then their filters. */
fun pluginMenuRows(vm: CanvasViewModel): List<Pair<String, () -> Unit>> {
    val plugins = vm.plugins
    val items = plugins.actionsIn(PluginPlace.MENU).map { action -> action.label to { plugins.runAction(action.key); Unit } }
    val filters = plugins.filters().map { f -> "${f.label}…" to { plugins.openFilter(f.key); Unit } }
    return items + filters
}

/** The rows plugins put in an app menu's [place], a group of their own after the app's (none: no group). */
fun pluginGroup(vm: CanvasViewModel, place: PluginPlace): List<List<Pair<Any, String>>> {
    val extra = vm.plugins.actionsIn(place)
    return if (extra.isEmpty()) emptyList() else listOf(extra.map { it as Any to it.label })
}
