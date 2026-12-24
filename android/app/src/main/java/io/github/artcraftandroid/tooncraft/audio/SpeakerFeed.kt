package io.github.artcraftandroid.tooncraft.audio

import java.util.concurrent.TimeUnit
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock

/** The system's sound output as the feed needs it. Any of these may throw once the output is lost. */
interface Speaker {
    /** Hands [samples] over, waiting while its buffer is full: how much it took, 0 or less once it is lost. */
    fun write(samples: ByteArray): Int
    fun pause()
    fun play()
    fun release()
}

/**
 * Feeds the speaker on a thread of its own: [render] makes the next samples and the speaker [open]
 * gives takes them (waiting while its buffer is full). While it rests (the app out of sight) it
 * makes nothing and sleeps until woken, the speaker paused before and played again after, so an app
 * left in the background with a scene that has sound keeps no processor busy. A speaker that is
 * lost (its device gone, the system's sound service started again while the app was away) or
 * couldn't be opened is opened anew, tried every [retryMs]; [told] hears once that it is lost (why)
 * and once that it is back (null). Only the feeding thread touches the speaker, between two writes.
 */
class SpeakerFeed(
    private val render: () -> ByteArray,
    private val open: () -> Speaker,
    private val told: (String?) -> Unit = {},
    private val retryMs: Long = 1_000,
) {
    private val lock = ReentrantLock()
    private val woken = lock.newCondition()
    @Volatile private var running = true
    @Volatile private var resting = false
    private val thread = Thread({ feed() }, "sound output").apply {
        priority = Thread.MAX_PRIORITY
        start()
    }

    /** Rests ([on]) or feeds again. */
    fun rest(on: Boolean) {
        lock.withLock {
            resting = on
            woken.signalAll()
        }
    }

    /** Stops feeding and lets go of the speaker, waiting up to [waitMs] for the thread to end. */
    fun stop(waitMs: Long) {
        lock.withLock {
            running = false
            woken.signalAll()
        }
        thread.join(waitMs)
    }

    private fun feed() {
        var speaker: Speaker? = null
        var lost = false
        fun loseIt(why: String) {
            speaker?.let { runCatching { it.release() } }
            speaker = null
            if (!lost) told(why)
            lost = true
        }
        while (running) {
            if (resting) {
                // (one that can't be paused or played again is lost: the next is opened back in front)
                runCatching { speaker?.pause() }.onFailure { loseIt("pausing it: $it") }
                lock.withLock {
                    while (resting && running) woken.awaitUninterruptibly()
                }
                if (!running) break
                runCatching { speaker?.play() }.onFailure { loseIt("playing it again: $it") }
                continue
            }
            val now = speaker
            if (now == null) {
                runCatching { open() }.onSuccess {
                    speaker = it
                    if (lost) told(null)
                    lost = false
                }.onFailure {
                    loseIt("opening it: $it")
                    lock.withLock {
                        if (running && !resting) runCatching { woken.await(retryMs, TimeUnit.MILLISECONDS) }
                    }
                }
                continue
            }
            val samples = render()
            runCatching { now.write(samples) }
                .onSuccess { if (it <= 0) loseIt("it took no more sound (it says $it)") }
                .onFailure { loseIt("writing to it: $it") }
        }
        speaker?.let { runCatching { it.release() } }
    }
}
