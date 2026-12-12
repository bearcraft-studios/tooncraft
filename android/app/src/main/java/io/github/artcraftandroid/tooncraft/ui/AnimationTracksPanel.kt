package io.github.artcraftandroid.tooncraft.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import io.github.artcraftandroid.tooncraft.canvas.CanvasViewModel
import io.github.artcraftandroid.tooncraft.core.Icon
import io.github.artcraftandroid.tooncraft.core.TimelineInfo

/**
 * A companion list for the Timeline's animation tracks. Its eye controls whether the matching row
 * is drawn in the bottom Timeline; it does not change canvas visibility, cels or keyframes. The
 * original layer-header/cel area in Timeline remains intact.
 */
@Composable
fun AnimationTracksPanel(
    vm: CanvasViewModel,
    w: Float,
    top: Float,
    bottom: Float,
    timeline: TimelineInfo,
    hiddenTrackIds: Set<ULong>,
    onToggleTrack: (ULong) -> Unit,
) {
    val t = Look.theme
    val z = Look.sizes
    val left = w - z.sideBar - z.panelWidth
    Column(
        Modifier.offsetPanel(left, top, z.panelWidth, (bottom - top).coerceAtLeast(0f))
            .background(rgb(t.background1))
            .padding(horizontal = 10.dp),
    ) {
        Box(
            Modifier.fillMaxWidth().height(z.panelHeader.dp),
            contentAlignment = Alignment.CenterStart,
        ) {
            Label("Animation Layers", 20.5f, rgb(t.panelTitle), semibold = true)
        }
        LazyColumn(
            modifier = Modifier.fillMaxSize(),
            verticalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            items(timeline.rows.filter { !it.camera && !it.transformLayer && !it.video && !it.sound }, key = { it.index }) { track ->
                Row(
                    modifier = Modifier.fillMaxWidth().height(z.panelRow.dp)
                        .background(
                            rgb(if (track.selected) t.rowSelected else t.row),
                            RoundedCornerShape(z.rowRadius.dp),
                        )
                        .padding(start = (8 + track.depth.toInt() * 12).dp, end = 2.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Box(Modifier.weight(1f), contentAlignment = Alignment.CenterStart) {
                        Label(track.name, 15f, rgb(t.foreground))
                    }
                    IconButton(
                        if (track.id !in hiddenTrackIds) Icon.EYE else Icon.EYE_CLOSED,
                        modifier = Modifier.size(42.dp),
                        onClick = {
                            // This only hides the Timeline row. The artwork, cels and keyframes stay intact.
                            onToggleTrack(track.id)
                            vm.changed()
                        },
                    )
                }
            }
        }
    }
}

/** Absolute editor placement, kept local to this panel so the Timeline layout is not changed. */
private fun Modifier.offsetPanel(x: Float, y: Float, width: Float, height: Float): Modifier =
    this.then(
        Modifier.offset(x.dp, y.dp).size(width.dp, height.dp),
    )
