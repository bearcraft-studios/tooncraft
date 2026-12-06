package io.github.artcraftandroid.tooncraft.ui

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class FocusLeftTest {
    @Test
    fun aFieldsFirstUnfocusedReportKeepsItOpen() {
        val left = FocusLeft()
        // attached, before its focus is asked for
        assertFalse(left.lost(false))
        // focused, typed into, then left: one loss
        assertFalse(left.lost(true))
        assertTrue(left.lost(false))
        assertFalse(left.lost(false))
    }
}
