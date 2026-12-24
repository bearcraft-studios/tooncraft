package io.github.artcraftandroid.tooncraft.video

/** A picture that came out of a decoder, showing from [us] (microseconds): read once, or let go. */
internal class Held<P>(val us: Long, private val read: () -> P, private val letGo: () -> Unit) {
    private var taken: P? = null
    private var gone = false

    /** The picture itself, taken out of the decoder's own memory (which it is given back). */
    fun take(): P {
        taken?.let { return it }
        val p = read()
        taken = p
        release()
        return p
    }

    /** Gives the decoder its memory back. */
    fun release() {
        if (!gone) {
            gone = true
            letGo()
        }
    }
}

/** A movie's pictures as a decoder gives them: from a key picture on, in the order they show. */
internal interface MoviePictures<P> {
    /** Starts again from the key picture showing at [us] or last before it (the first, if none). */
    fun startFrom(us: Long)

    /** When the key picture showing at [us] or last before it shows (null where not known). */
    fun keyBefore(us: Long): Long?

    /** The next picture; null past the last. */
    fun next(): Held<P>?
}

/**
 * The picture of a movie nearest to a time, read on from the last one asked for: one a little later
 * costs only the pictures between them, not those from the key picture before it. Starts again from
 * a key picture for one further back, and for one far on where a key picture lies between.
 */
internal class MovieWalk<P>(private val movie: MoviePictures<P>) {
    /** Two pictures after each other: those either side of the last time asked for. */
    private var before: Held<P>? = null
    private var after: Held<P>? = null

    /** When the picture ahead of [before] showed (null: not known, or none). */
    private var earlier: Long? = null
    private var ended = false

    /** The picture showing nearest to [us]; past the last, the last. Null where there is none. */
    fun at(us: Long): P? {
        val last = after ?: before
        if (last == null || tooEarly(us) || (us > last.us + FAR && (movie.keyBefore(us + CLOSE) ?: 0L) > last.us)) startAgain(us)
        while (true) {
            val b = before
            // (near enough that none can be nearer: the next isn't waited for)
            if (b != null && us - b.us <= CLOSE) break
            val a = after ?: if (ended) null else movie.next().also { after = it }
            if (a == null) {
                ended = true
                break
            }
            if (a.us >= us) {
                // (as near to both: the earlier)
                if (b != null && us - b.us <= a.us - us) break
                stepOn()
                break
            }
            stepOn()
        }
        val shown = before?.take()
        // (nothing of the decoder's own memory is held on to until it is asked again, however long
        // that is: some have room for only a few pictures)
        after?.take()
        return shown
    }

    /** Whether [us] is before every picture held, one let go of since being nearer to it. */
    private fun tooEarly(us: Long): Boolean {
        val b = before ?: return after?.let { us < it.us - CLOSE } ?: true
        if (us >= b.us - CLOSE) return false
        val e = earlier ?: return true
        return us - e <= b.us - us
    }

    private fun stepOn() {
        val b = before
        if (b != null) {
            earlier = b.us
            b.release()
        }
        before = after
        after = null
    }

    private fun startAgain(us: Long) {
        letGo()
        movie.startFrom(us + CLOSE)
    }

    /** Lets go of the pictures held (the movie is started again when next asked). */
    fun letGo() {
        before?.release()
        after?.release()
        before = null
        after = null
        earlier = null
        ended = false
    }

    private companion object {
        /** Times this near (microseconds) are one: they are rounded on their way here. */
        const val CLOSE = 1_000L

        /** Past this far on, a key picture on the way is looked for. */
        const val FAR = 400_000L
    }
}
