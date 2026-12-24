package io.github.artcraftandroid.tooncraft.audio

/**
 * What [decode] gives; none when it fails, or when what it decodes is too big for the memory the
 * app may take ([tooBig] hears of that). For the decoders the core calls: those calls take no
 * error, and an out-of-memory error is no exception, so it passed every catch on its way back.
 * The core was then left with nothing to read where an answer should be: its thread fell over,
 * and an import waiting for a long sound never ended.
 */
internal fun <T> decodedOrNone(tooBig: (OutOfMemoryError) -> Unit, decode: () -> T): T? = try {
    decode()
} catch (e: Exception) {
    null
} catch (e: OutOfMemoryError) {
    tooBig(e)
    null
}
