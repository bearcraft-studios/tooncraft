package io.github.artcraftandroid.tooncraft.video

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class MovieWalkTest {
    /** A movie whose pictures show at [times], every [keys]th a key picture, counting what is asked of it. */
    private class Movie(val times: List<Long>, val keys: Int) : MoviePictures<Int> {
        var decoded = 0
        var starts = 0
        var inHand = 0
        var mostInHand = 0
        private var at = 0

        private fun key(us: Long): Int = times.indices.filter { it % keys == 0 && times[it] <= us }.maxOrNull() ?: 0

        override fun startFrom(us: Long) {
            starts++
            at = key(us)
        }

        override fun keyBefore(us: Long): Long = times[key(us)]

        override fun next(): Held<Int>? {
            val i = at
            if (i >= times.size) return null
            at++
            decoded++
            inHand++
            mostInHand = maxOf(mostInHand, inHand)
            return Held(times[i], { i }, { inHand-- })
        }
    }

    private fun even(n: Int, fps: Int) = List(n) { it * 1_000_000L / fps }

    /** When picture [i] at [fps] is asked for, as the core works it out (rounded down). */
    private fun time(i: Int, fps: Int) = (i.toDouble() / fps * 1_000_000).toLong()

    private fun nearest(times: List<Long>, us: Long): Int = times.indices.minByOrNull { kotlin.math.abs(times[it] - us) }!!

    @Test
    fun picturesOneAfterTheOtherAreEachDecodedOnce() {
        // 15 s at 24 a second with one key picture: from it each time, 65,000 pictures were decoded
        val movie = Movie(even(360, 24), 360)
        val walk = MovieWalk(movie)
        for (i in 0 until 360) assertEquals(i, walk.at(time(i, 24)))
        assertEquals(360, movie.decoded)
        assertEquals(1, movie.starts)
        assertEquals(0, movie.inHand)
        assertTrue(movie.mostInHand <= 2)
    }

    @Test
    fun aPictureFurtherBackStartsFromItsKeyPicture() {
        val movie = Movie(even(240, 24), 48)
        val walk = MovieWalk(movie)
        assertEquals(100, walk.at(time(100, 24)))
        assertEquals(5, movie.decoded)
        assertEquals(50, walk.at(time(50, 24)))
        assertEquals(2, movie.starts)
        assertEquals(5 + 3, movie.decoded)
        // the same again costs nothing
        assertEquals(50, walk.at(time(50, 24)))
        assertEquals(8, movie.decoded)
    }

    @Test
    fun aPictureFarOnStartsFromAKeyPictureOnlyWhereOneLiesBetween() {
        // (each a microsecond past where the core reckons it: files round their times too)
        val movie = Movie(even(480, 24).map { it + 1 }, 240)
        val walk = MovieWalk(movie)
        walk.at(time(10, 24))
        // three seconds on, the same key picture before it: read on
        assertEquals(82, walk.at(time(82, 24)))
        assertEquals(1, movie.starts)
        assertEquals(83, movie.decoded)
        // past the next key picture: from there
        assertEquals(245, walk.at(time(245, 24)))
        assertEquals(2, movie.starts)
        assertEquals(83 + 6, movie.decoded)
        // a key picture's own time starts at it, not at the one before
        walk.at(time(5, 24))
        val before = movie.decoded
        assertEquals(240, walk.at(time(240, 24)))
        assertEquals(before + 1, movie.decoded)
    }

    @Test
    fun aMovieWithUnevenTimesGivesTheNearestPictureWhateverTheOrder() {
        // pictures missing here and there, and one that stands for more than a second
        val times = even(120, 24).filterIndexed { i, _ -> i % 5 != 2 && i !in 40..70 }
        val asked = (0 until 120).map { time(it, 24) }
        for (keys in listOf(1, 7, 200)) {
            val orders = listOf(asked, asked.reversed(), asked.filterIndexed { i, _ -> i % 3 == 0 }, asked.shuffled(java.util.Random(4)), asked.flatMap { listOf(it, it) })
            for (order in orders) {
                val movie = Movie(times, keys)
                val walk = MovieWalk(movie)
                for (us in order) assertEquals("at $us, keys $keys", nearest(times, us), walk.at(us))
                assertEquals(0, movie.inHand)
                if (order === asked) {
                    assertEquals(1, movie.starts)
                    assertEquals(times.size, movie.decoded)
                }
            }
        }
    }

    @Test
    fun pastTheEndTheLastPictureStaysAndBeforeTheStartTheFirst() {
        // the first picture late, as some recorders leave it
        val times = even(48, 24).map { it + 80_000 }
        val movie = Movie(times, 48)
        val walk = MovieWalk(movie)
        assertEquals(0, walk.at(0))
        assertEquals(47, walk.at(10_000_000))
        assertEquals(47, walk.at(10_041_666))
        assertEquals(48, movie.decoded)
        assertEquals(0, walk.at(0))
        assertEquals(20, walk.at(times[20]))
    }

    @Test
    fun aMovieOfNoPicturesGivesNone() {
        val walk = MovieWalk(Movie(emptyList(), 1).let { m ->
            object : MoviePictures<Int> {
                override fun startFrom(us: Long) = Unit
                override fun keyBefore(us: Long): Long? = null
                override fun next(): Held<Int>? = m.next()
            }
        })
        assertNull(walk.at(0))
        assertNull(walk.at(500_000))
    }
}
