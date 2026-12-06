package io.github.artcraftandroid.tooncraft.ui

import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.focus.onFocusChanged

/**
 * Whether a field's focus report ends its editing: only the loss of a focus it had. Its first report
 * comes as it is attached, before its focus is asked for, and says unfocused: taken as a loss, it
 * closed the field the tap had just opened (the export page's boxes never took a number).
 */
class FocusLeft {
    private var had = false

    /** [focused] as reported; true when the focus the field had is gone. */
    fun lost(focused: Boolean): Boolean {
        val gone = had && !focused
        had = focused
        return gone
    }
}

/** [onLeave] when the field loses the focus it had (not on its first, unfocused report). */
fun Modifier.onFocusLeft(onLeave: () -> Unit): Modifier = composed {
    val left = remember { FocusLeft() }
    val leave by rememberUpdatedState(onLeave)
    onFocusChanged { if (left.lost(it.isFocused)) leave() }
}
