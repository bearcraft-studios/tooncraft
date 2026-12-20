package io.github.artcraftandroid.tooncraft.ui

import io.github.artcraftandroid.tooncraft.core.cellWidth
import io.github.artcraftandroid.tooncraft.core.frameX

/**
 * Where the timeline's frames and cells lie, frames [fw] wide, scrolled by [scroll] (interface units): the core's
 * [frameX] and [cellWidth], asked once for the first frame and once for each length. The timeline is drawn again at each
 * frame played, scrubbed to or scrolled by, and asking the core for every cell of the scene each time (a crossing each, two
 * a cell, whether it was on the screen or not) took a slow tablet longer than drawing them.
 */
internal class FrameLine(
    val fw: Float,
    scroll: Float,
    firstX: (UInt, Float, Float) -> Float = ::frameX,
    private val widthOf: (UInt, Float) -> Float = ::cellWidth,
) {
    private companion object {
        /** How far the marks round a chosen cell reach past it at most. */
        const val MARKS = 4f
    }

    private val first = firstX(1u, fw, scroll)
    private val widths = HashMap<UInt, Float>()

    /** The left edge of frame [frame]'s cell from the cells' left: frames lie [fw] apart. */
    fun x(frame: UInt): Float = first + fw * (maxOf(frame, 1u) - 1u).toFloat()

    /** The width of a cell [length] frames long. */
    fun width(length: UInt): Float = widths.getOrPut(length) { widthOf(length, fw) }

    /** Whether a cell of [length] frames from frame [start], or the marks round it, shows in cells [shown] wide. */
    fun shows(start: UInt, length: UInt, shown: Float): Boolean {
        val x = x(start)
        return x <= shown + MARKS && x + fw * maxOf(length, 1u).toFloat() >= -MARKS
    }
}
