package io.github.artcraftandroid.tooncraft.canvas

import androidx.compose.ui.graphics.ImageBitmap
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.lang.reflect.Proxy

/** The plugin store's pictures: read once each, a page's gone as it is left, what can't be had asked for again only when Browse is opened anew, and no larger than their place. */
class StorePicturesTest {
    /** A picture of [side] pixels along its longer side, as the decoder hands it back. */
    private fun bitmap(side: Int): ImageBitmap =
        Proxy.newProxyInstance(ImageBitmap::class.java.classLoader, arrayOf(ImageBitmap::class.java)) { _, m, _ ->
            when (m.name) {
                "getWidth" -> side
                "getHeight" -> side * 5 / 8
                else -> null
            }
        } as ImageBitmap

    private val asked = mutableListOf<String>()

    private fun pictures(read: (String) -> ByteArray?) = StorePictures(
        CoroutineScope(Dispatchers.Unconfined), Dispatchers.Unconfined,
        read = { asked += it; read(it) },
        decode = { _, side -> bitmap(side) },
    )

    @Test
    fun eachPictureIsReadOnceAndAPageSGoAsItIsLeft() {
        val p = pictures { if (it == "gone") null else ByteArray(1) }
        assertEquals(StorePicture.Coming, p.at("a", StorePictureSize.PAGE))
        assertTrue(asked.isEmpty())
        repeat(2) { p.want("a", StorePictureSize.PAGE) }
        p.want("a", StorePictureSize.CARD)
        repeat(2) { p.want("gone", StorePictureSize.CARD) }
        assertEquals(listOf("a", "a", "gone"), asked)
        assertEquals(1600, (p.at("a", StorePictureSize.PAGE) as StorePicture.Here).image.width)
        assertEquals(480, (p.at("a", StorePictureSize.CARD) as StorePicture.Here).image.width)
        assertEquals(StorePicture.Missing, p.at("gone", StorePictureSize.CARD))
        p.open("a")
        assertEquals("a", p.opened)
        p.leavePage()
        assertNull(p.opened)
        assertEquals(StorePicture.Coming, p.at("a", StorePictureSize.PAGE))
        assertEquals(StorePicture.Coming, p.at("a", StorePictureSize.WINDOW))
        assertTrue(p.at("a", StorePictureSize.CARD) is StorePicture.Here)
        // Browse opened again: only what couldn't be had is asked for anew
        asked.clear()
        p.askAgain()
        for (a in listOf("a", "gone")) p.want(a, StorePictureSize.CARD)
        assertEquals(listOf("gone"), asked)
    }

    @Test
    fun theOneOpenedIsReadAtTheWindowSizeAndLetGoOfOnClose() {
        val p = pictures { ByteArray(1) }
        p.want("a", StorePictureSize.PAGE)
        p.open("a")
        assertEquals("a", p.opened)
        assertEquals(StorePictureSize.WINDOW.side, (p.at("a", StorePictureSize.WINDOW) as StorePicture.Here).image.width)
        p.close()
        assertNull(p.opened)
        assertEquals(StorePicture.Coming, p.at("a", StorePictureSize.WINDOW))
        assertTrue("the page's own stays while its page is open", p.at("a", StorePictureSize.PAGE) is StorePicture.Here)
    }

    @Test
    fun aPictureStillOnItsWayWhenItsPageIsLeftIsNotKept() {
        val came = CompletableDeferred<Unit>()
        val p = StorePictures(
            CoroutineScope(Dispatchers.Unconfined), Dispatchers.Default,
            read = { runBlocking { came.await() }; ByteArray(1) },
            decode = { _, side -> bitmap(side) },
        )
        p.want("a", StorePictureSize.PAGE)
        p.want("b", StorePictureSize.CARD)
        p.leavePage()
        came.complete(Unit)
        val until = System.currentTimeMillis() + 30_000
        while (p.at("b", StorePictureSize.CARD) == StorePicture.Coming && System.currentTimeMillis() < until) Thread.sleep(5)
        assertTrue(p.at("b", StorePictureSize.CARD) is StorePicture.Here)
        assertEquals(StorePicture.Coming, p.at("a", StorePictureSize.PAGE))
    }

    @Test
    fun aPictureIsReadByHalvesNoSmallerThanItsPlace() {
        assertEquals(listOf(1, 1, 2, 4), listOf(storeSample(1600, 1000, 1600), storeSample(3199, 10, 1600), storeSample(3200, 10, 1600), storeSample(10, 4096, 1000)))
    }
}
