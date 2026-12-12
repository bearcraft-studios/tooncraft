package io.github.artcraftandroid.tooncraft.ui

import android.content.Context
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.gestures.detectDragGesturesAfterLongPress
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.unit.dp
import io.github.artcraftandroid.tooncraft.core.Icon

/** The three editor panels whose launcher icons can be arranged on either vertical bar. */
enum class DockPanel(val icon: Icon) {
    LAYERS(Icon.LAYERS),
    PROPERTIES(Icon.PROPERTIES),
    ANIMATION_TRACKS(Icon.KEYFRAME),
}

data class PanelDockItem(val panel: DockPanel, val left: Boolean)

private const val PANEL_DOCK_PREFS = "tooncraft.panel-dock"
private const val PANEL_DOCK_LAYOUT = "layout"

/** Load the user's saved left/right placement and order. Defaults preserve the original right bar. */
fun loadPanelDock(context: Context): List<PanelDockItem> {
    val saved = context.getSharedPreferences(PANEL_DOCK_PREFS, Context.MODE_PRIVATE)
        .getString(PANEL_DOCK_LAYOUT, null) ?: return DockPanel.values().map { PanelDockItem(it, false) }
    val parsed = saved.split(';').mapNotNull { part ->
        val bits = part.split(':')
        val panel = bits.getOrNull(0)?.let { runCatching { DockPanel.valueOf(it) }.getOrNull() }
        if (panel == null || bits.size < 2) null else PanelDockItem(panel, bits[1] == "L")
    }
    val unique = parsed.distinctBy { it.panel }
    return unique + DockPanel.values().filter { panel -> unique.none { it.panel == panel } }.map { PanelDockItem(it, false) }
}

/** Persist order and side as one small preference value. */
fun savePanelDock(context: Context, items: List<PanelDockItem>) {
    val value = items.joinToString(";") { "${it.panel.name}:${if (it.left) "L" else "R"}" }
    context.getSharedPreferences(PANEL_DOCK_PREFS, Context.MODE_PRIVATE)
        .edit().putString(PANEL_DOCK_LAYOUT, value).apply()
}

/**
 * A fixed bar of draggable panel launchers. Long-press and drag vertically to reorder, or across
 * the screen to move an icon to the opposite bar. A normal tap opens its panel.
 */
@Composable
fun PanelDockStrip(
    items: List<PanelDockItem>,
    left: Boolean,
    screenWidth: Float,
    activePanel: DockPanel?,
    onOpen: (DockPanel, Boolean) -> Unit,
    onDrop: (DockPanel, Boolean, Offset) -> Unit,
) {
    val z = Look.sizes
    items.filter { it.left == left }.forEachIndexed { index, item ->
        val clickSource = remember(item.panel, left, index) { MutableInteractionSource() }
        Canvas(
            Modifier.offset(
                (if (left) 0f else screenWidth - z.sideBar).dp,
                (z.topBar + index * z.button).dp,
            ).size(z.button.dp)
                .pointerInput(item.panel, left, index) {
                    var moved = Offset.Zero
                    detectDragGesturesAfterLongPress(
                        onDragStart = { moved = Offset.Zero },
                        onDrag = { change, amount ->
                            change.consume()
                            moved += amount / density
                        },
                        onDragEnd = { onDrop(item.panel, left, moved) },
                        onDragCancel = { moved = Offset.Zero },
                    )
                }
                .clickable(interactionSource = clickSource, indication = null) { onOpen(item.panel, left) },
        ) {
            if (activePanel == item.panel) {
                val inset = (z.button - z.highlight) / 2f * density
                val side = minOf(size.width, size.height) - 2f * inset
                drawRoundRect(
                    rgb(Look.theme.highlight),
                    topLeft = Offset(center.x - side / 2f, center.y - side / 2f),
                    size = androidx.compose.ui.geometry.Size(side, side),
                    cornerRadius = androidx.compose.ui.geometry.CornerRadius(z.highlightRadius * density),
                )
            }
            drawIcon(item.panel.icon, rgb(if (activePanel == item.panel) Look.theme.selectedForeground else Look.theme.icon))
        }
    }
}
