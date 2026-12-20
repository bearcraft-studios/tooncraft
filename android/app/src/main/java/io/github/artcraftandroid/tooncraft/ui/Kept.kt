package io.github.artcraftandroid.tooncraft.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import io.github.artcraftandroid.tooncraft.core.TimelineInfo

/** The last value given, while the next ones equal it. */
internal class KeptValue<T : Any> {
    private var held: T? = null

    fun of(value: T): T {
        val before = held
        if (before != null && before == value) return before
        held = value
        return value
    }
}

/**
 * [value], or the very one given before while it equals it. The core hands a new copy of what it is asked for at every
 * change; what is drawn from a copy equal to the last (the tools as another frame plays) isn't drawn again, as Compose
 * tells such things apart by which one they are.
 */
@Composable
internal fun <T : Any> kept(value: T): T = remember { KeptValue<T>() }.of(value)

/** The timeline without what moves as it plays: the frame shown, the rows' cells and the markers. The rows' headers and the bars are drawn from it. */
internal fun TimelineInfo.still(): TimelineInfo =
    copy(frame = 0u, markers = emptyList(), rows = rows.map { it.copy(cells = emptyList(), groupVersion = 0u) })
