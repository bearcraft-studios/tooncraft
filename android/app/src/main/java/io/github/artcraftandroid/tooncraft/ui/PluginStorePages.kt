package io.github.artcraftandroid.tooncraft.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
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
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.artcraftandroid.tooncraft.canvas.PluginBrowse
import io.github.artcraftandroid.tooncraft.core.Icon
import io.github.artcraftandroid.tooncraft.core.ReadmeBlock
import io.github.artcraftandroid.tooncraft.core.RegistryCard
import io.github.artcraftandroid.tooncraft.core.RegistrySort
import io.github.artcraftandroid.tooncraft.core.RemovedCore
import io.github.artcraftandroid.tooncraft.core.registrySortNames

/** Words about what needs looking at. */
private val ORANGE = Color(0xFFFF9F0A)

/** A section's heading on the Plugins page. */
@Composable
internal fun PluginsSection(title: String) {
    Words(title, 17f, rgb(Look.theme.settingsLabel), Modifier.padding(top = 4.dp), weight = FontWeight.SemiBold)
}

/** A row with a label and a word at its right, tapped as one. */
@Composable
private fun WordRow(label: String, word: String, colour: Color, indent: Float = 0f, onTap: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().height(47.dp).quietTap(onTap).padding(start = (11.25f + indent).dp, end = 11.25.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.weight(1f)) { Words(label, 14f, rgb(Look.theme.settingsLabel), weight = FontWeight.Medium) }
        Words(word, 14f, colour)
    }
}

/** The plugins the app comes with that were removed, each with Restore. */
@Composable
internal fun RemovedCoreCard(removed: List<RemovedCore>, onRestore: (String) -> Unit) {
    if (removed.isEmpty()) return
    val t = Look.theme
    PageCard {
        Words(
            "Removed. Restore brings one back as it came, turned off.", 13f, rgb(t.secondaryLabel),
            modifier = Modifier.padding(horizontal = 11.25.dp, vertical = 8.dp),
        )
        for (gone in removed) {
            Line()
            WordRow(gone.name, "Restore", rgb(t.accent1)) { onRestore(gone.id) }
        }
    }
}

/** The card into the store: Browse Plugins with the updates known, and Check for Updates. */
@Composable
internal fun BrowsePluginsCard(browse: PluginBrowse, onOpen: () -> Unit) {
    val t = Look.theme
    LaunchedEffect(browse) { browse.countUpdates() }
    PageCard {
        val known = when (val n = browse.updates) {
            0 -> "›"
            1 -> "1 update  ›"
            else -> "$n updates  ›"
        }
        WordRow("Browse Plugins", known, if (browse.updates > 0) rgb(t.accent1) else rgb(t.secondaryLabel), onTap = onOpen)
        Line()
        ButtonRow(if (browse.reading) "Checking…" else "Check for Updates") { browse.checkUpdates() }
    }
}

/** A store page's head: the way back, and a word at the right that does something. */
@Composable
private fun StoreHead(back: String, onBack: () -> Unit, action: String? = null, onAction: () -> Unit = {}) {
    val t = Look.theme
    Row(Modifier.fillMaxWidth().height(44.dp), verticalAlignment = Alignment.CenterVertically) {
        Row(Modifier.height(44.dp).quietTap(onBack).padding(end = 12.dp), verticalAlignment = Alignment.CenterVertically) {
            Canvas(Modifier.size(24.dp, 40.dp)) { drawIcon(Icon.BACK, rgb(t.secondaryLabel), rgb(t.background3)) }
            Words(back, 17f, rgb(t.secondaryLabel))
        }
        Box(Modifier.weight(1f))
        if (action != null) {
            Box(Modifier.height(44.dp).quietTap(onAction).padding(start = 12.dp), contentAlignment = Alignment.Center) {
                Words(action, 17f, rgb(t.accent1))
            }
        }
    }
}

/** A field on a card of [fill], [hint] in it while it's empty. */
@Composable
private fun StoreField(value: String, hint: String, fill: Color, action: ImeAction, modifier: Modifier = Modifier, onDone: () -> Unit = {}, onValue: (String) -> Unit) {
    val t = Look.theme
    Box(modifier.fillMaxWidth().height(40.dp).background(fill, RoundedCornerShape(8.dp)).padding(horizontal = 10.dp), contentAlignment = Alignment.CenterStart) {
        if (value.isEmpty()) Words(hint, 15f, rgb(t.secondaryLabel))
        EndCaretField(
            value,
            onValueChange = onValue,
            modifier = Modifier.fillMaxWidth(),
            singleLine = true,
            textStyle = TextStyle(color = rgb(t.text), fontSize = units(15f), fontFamily = Look.family),
            cursorBrush = SolidColor(rgb(t.accent1)),
            keyboardOptions = KeyboardOptions(imeAction = action),
            keyboardActions = KeyboardActions(onAny = { onDone() }),
        )
    }
}

/** A small download mark (an arrow into a tray), our own. */
@Composable
private fun DownloadMark(ink: Color) {
    Canvas(Modifier.size(13.dp)) {
        val u = size.width / 13f
        fun stroke(x0: Float, y0: Float, x1: Float, y1: Float) =
            drawLine(ink, Offset(x0 * u, y0 * u), Offset(x1 * u, y1 * u), 1.4f * u, cap = StrokeCap.Round)
        stroke(6.5f, 1f, 6.5f, 8.6f)
        stroke(3.1f, 5.2f, 6.5f, 8.6f)
        stroke(9.9f, 5.2f, 6.5f, 8.6f)
        stroke(1.3f, 12f, 11.7f, 12f)
    }
}

/** A plugin's name (cut short before it runs out of the card), Installed or Update in a pill beside it. */
@Composable
private fun NameLine(card: RegistryCard, size: Float) {
    val t = Look.theme
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(
            card.name, Modifier.weight(1f, fill = false), color = rgb(t.settingsLabel), fontSize = units(size), fontFamily = Look.family,
            fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis,
        )
        card.badge?.let { badge ->
            val fill = if (card.update) rgb(t.accent1) else rgb(t.button)
            Box(Modifier.padding(start = 8.dp).background(fill, RoundedCornerShape(9.dp)).padding(horizontal = 7.dp, vertical = 2.dp)) {
                Words(badge, 11f, if (card.update) Color.White else rgb(t.accent1), weight = FontWeight.SemiBold)
            }
        }
    }
}

/** A plugin's downloads, and when it was last updated, on one line. */
@Composable
private fun DownloadsLine(count: String, updated: String?) {
    val quiet = rgb(Look.theme.secondaryLabel)
    Row(Modifier.padding(top = 3.dp), verticalAlignment = Alignment.CenterVertically) {
        DownloadMark(quiet)
        Words(if (updated != null) "$count · $updated" else count, 12f, quiet, Modifier.padding(start = 4.dp))
    }
}

/** A plugin's card in Browse: its name (and Installed or Update), by whom, its downloads, when it was updated, what it does. */
@Composable
private fun StoreCard(card: RegistryCard, onOpen: () -> Unit) {
    val t = Look.theme
    Box(Modifier.quietTap(onOpen)) {
        PageCard {
            Column(Modifier.fillMaxWidth().padding(horizontal = 11.25.dp, vertical = 8.dp)) {
                NameLine(card, 16f)
                Words(card.authorLine, 12f, rgb(t.secondaryLabel), Modifier.padding(top = 2.dp))
                DownloadsLine(card.downloadsCount, card.updatedText)
                Text(
                    card.description, Modifier.padding(top = 6.dp), color = rgb(t.settingsLabel), fontSize = units(14f), fontFamily = Look.family,
                    maxLines = 3, overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

/**
 * Browse: the search, the order and Installed Only, how many show, then a card for each plugin of the
 * store's list this app runs (tapped: its page), and Install from URL at the foot. Refresh reads the
 * list again; a line above the list says why it couldn't be.
 */
@Composable
internal fun PluginBrowsePage(browse: PluginBrowse, onBack: () -> Unit, onOpen: (String) -> Unit) {
    val t = Look.theme
    val focus = LocalFocusManager.current
    BackHandler(onBack = onBack)
    var choosing by remember { mutableStateOf(false) }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(13.dp)) {
        StoreHead("Plugins", onBack, if (browse.reading) "Reading…" else "Refresh") { browse.refresh() }
        StoreField(browse.query, "Search Plugins", rgb(t.settingsCard), ImeAction.Search, onDone = { focus.clearFocus() }, onValue = browse::search)
        val list = browse.list
        PageCard {
            val names = remember { registrySortNames() }
            WordRow("Sort By", names.getOrElse(browse.sort.ordinal) { "" }, rgb(t.secondaryLabel)) { choosing = !choosing }
            if (choosing) {
                RegistrySort.entries.forEachIndexed { i, by ->
                    Line()
                    WordRow(names.getOrElse(i) { "" }, if (by == browse.sort) "Chosen" else "", rgb(t.accent1), indent = 16f) {
                        choosing = false
                        browse.sortBy(by)
                    }
                }
            }
            Line()
            SwitchRow("Installed Only", browse.installedOnly) { browse.showInstalledOnly(it) }
        }
        if (list != null) {
            list.note?.let { Words(it, 13f, ORANGE) }
            if (list.cards.isEmpty()) {
                Words(if (browse.reading) "Reading the plugin list…" else list.empty, 14f, rgb(t.secondaryLabel))
            } else {
                Words(list.summary, 12f, rgb(t.secondaryLabel))
            }
            for (card in list.cards) key(card.id) { StoreCard(card) { onOpen(card.id) } }
        }
        UrlCard(browse)
        Box(Modifier.height(20.dp))
    }
}

/** Install from URL: a button, and once tapped the field for the address, Install and Cancel. */
@Composable
private fun UrlCard(browse: PluginBrowse) {
    val t = Look.theme
    PageCard {
        if (!browse.askingUrl) {
            ButtonRow("Install from URL…") { browse.askUrl() }
            return@PageCard
        }
        Words(
            "A plugin's GitHub repository (owner/name, or its address), or the address of a plugin file.", 13f, rgb(t.secondaryLabel),
            modifier = Modifier.padding(horizontal = 11.25.dp, vertical = 8.dp),
        )
        StoreField(
            browse.urlText, "owner/name", rgb(t.background3), ImeAction.Go, Modifier.padding(horizontal = 11.25.dp, vertical = 2.dp),
            onDone = { browse.installUrl() }, onValue = { browse.urlText = it },
        )
        ButtonRow(if (browse.fetching) "Downloading…" else "Install") { browse.installUrl() }
        ButtonRow("Cancel") { browse.cancelUrl() }
    }
}

/**
 * A plugin's page: what it is, Install or Update, its switch and Remove while it's installed
 * ([onTurn], [onRemove] as on its card), what it can do, its release's notes and its README.
 */
@Composable
internal fun PluginStorePage(browse: PluginBrowse, onBack: () -> Unit, onTurn: (String, Boolean) -> Unit, onRemove: (String) -> Unit) {
    val t = Look.theme
    val context = LocalContext.current
    BackHandler(onBack = onBack)
    val page = browse.page ?: return
    val card = page.card
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(13.dp)) {
        StoreHead("Browse", onBack)
        PageCard {
            Column(Modifier.fillMaxWidth().padding(horizontal = 11.25.dp, vertical = 8.dp)) {
                NameLine(card, 19f)
                Words(card.authorLine, 13f, rgb(t.secondaryLabel), Modifier.padding(top = 3.dp))
                DownloadsLine(card.downloadsText, null)
                for (said in listOfNotNull(page.versionLine, page.updatedLine)) Words(said, 13f, rgb(t.secondaryLabel), Modifier.padding(top = 3.dp))
                Words(page.repoLine, 13f, rgb(t.accent1), Modifier.padding(top = 3.dp).quietTap { openUrl(context, page.repoUrl) })
                Words(card.description, 14f, rgb(t.settingsLabel), Modifier.padding(top = 8.dp))
                for (said in listOfNotNull(page.restrictedNote, page.note)) Words(said, 13f, ORANGE, Modifier.padding(top = 6.dp))
            }
            Line()
            fun getting(label: String) = if (browse.fetching) "Downloading…" else label
            val on = page.on
            if (on == null) {
                ButtonRow(getting("Install")) { browse.install(card.id) }
            } else {
                if (card.update) ButtonRow(getting("Update")) { browse.install(card.id) }
                SwitchRow("On", on) { onTurn(card.id, it) }
                Line()
                ButtonRow("Remove", destructive = true) { onRemove(card.id) }
            }
        }
        page.canDo?.let { can ->
            WordsCard("What It Can Do") { Words(can, 13f, rgb(t.secondaryLabel)) }
        }
        if (page.notes.isNotEmpty()) WordsCard("What’s New") { ReadmeView(page.notes) }
        page.noReadme?.let { Words(it, 13f, rgb(t.secondaryLabel)) }
        ReadmeView(page.readme)
        Box(Modifier.height(20.dp))
    }
}

/** A card of words under a small title. */
@Composable
private fun WordsCard(title: String, content: @Composable () -> Unit) {
    PageCard {
        Column(Modifier.fillMaxWidth().padding(horizontal = 11.25.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Words(title, 14f, rgb(Look.theme.settingsLabel), weight = FontWeight.SemiBold)
            content()
        }
    }
}

/**
 * A README's blocks, as the page shows them: words only. (The one place a README's pictures would be
 * drawn, once the store reads them.)
 */
@Composable
private fun ReadmeView(blocks: List<ReadmeBlock>) {
    val t = Look.theme
    val ink = rgb(t.settingsLabel)
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        for (block in blocks) {
            when (block) {
                is ReadmeBlock.Heading -> {
                    val size = when (block.level.toInt()) {
                        1 -> 20f
                        2 -> 17f
                        else -> 15f
                    }
                    Words(block.text, size, ink, Modifier.padding(top = 4.dp), weight = FontWeight.SemiBold)
                }
                is ReadmeBlock.Paragraph -> Words(block.text, 14f, ink)
                is ReadmeBlock.Item -> Row(Modifier.padding(start = (block.depth.toInt() * 16 + 4).dp)) {
                    Box(Modifier.width(18.dp)) { Words(block.number?.let { "$it." } ?: "•", 14f, ink) }
                    Words(block.text, 14f, ink, Modifier.weight(1f))
                }
                is ReadmeBlock.Quote -> Words(block.text, 14f, rgb(t.secondaryLabel), Modifier.padding(start = 13.dp))
                is ReadmeBlock.Code -> Box(Modifier.fillMaxWidth().background(rgb(t.settingsCard), RoundedCornerShape(8.dp)).padding(horizontal = 10.dp, vertical = 8.dp)) {
                    Text(block.text, color = ink, fontSize = units(12.5f), fontFamily = FontFamily.Monospace)
                }
                is ReadmeBlock.Rule -> Line()
            }
        }
    }
}
