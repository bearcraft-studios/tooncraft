package io.github.artcraftandroid.tooncraft.canvas

import io.github.artcraftandroid.tooncraft.core.PluginHeader
import io.github.artcraftandroid.tooncraft.core.PluginPlatform
import io.github.artcraftandroid.tooncraft.core.PluginRequest
import io.github.artcraftandroid.tooncraft.core.PluginResponse
import io.github.artcraftandroid.tooncraft.core.RegistryNetwork
import java.net.HttpURLConnection
import java.net.URL

/**
 * What plugins ask of Android (crates/core plugins.rs): [wakeUp] when one changed
 * something the interface shows (called from a plugin's thread: it hops to the main thread
 * itself), its HTTP requests, made whole on the plugin's request thread, and the system's file and
 * folder pickers for a plugin's own ask ([askFile], [askFolder], from its thread too: what is picked
 * comes back through Plugins.filePicked and Plugins.pluginFolderPicked).
 */
class AndroidPluginPlatform(
    private val wakeUp: () -> Unit,
    private val askFile: (plugin: String, request: ULong, accept: List<String>) -> Boolean,
    private val askFolder: (plugin: String, request: ULong) -> Boolean,
) : PluginPlatform {
    override fun wake() = wakeUp()

    override fun fetch(request: PluginRequest): PluginResponse = fetchWhole(request)

    override fun pickFile(plugin: String, request: ULong, accept: List<String>): Boolean = askFile(plugin, request, accept)

    /** A folder control's folder is picked by its card itself (the Plugins page's folder row). */
    override fun pickFolder(key: String): Boolean = false

    override fun pickPluginFolder(plugin: String, request: ULong): Boolean = askFolder(plugin, request)
}

/** The plugin store's requests (the list, releases, READMEs and downloads), made as plugins' are. */
object StoreNetwork : RegistryNetwork {
    override fun fetch(request: PluginRequest): PluginResponse = fetchWhole(request)
}

private const val TIMEOUT_MS = 30_000

/** The most bytes of an answer handed on. */
private const val MOST_BODY = 32 shl 20

/** [request] made whole, its answer waited for; a redirect is the core's to follow. */
private fun fetchWhole(request: PluginRequest): PluginResponse = try {
    val connection = URL(request.url).openConnection() as HttpURLConnection
    try {
        connection.requestMethod = request.method
        connection.connectTimeout = TIMEOUT_MS
        connection.readTimeout = TIMEOUT_MS
        // a redirect comes back as it was answered: the core follows it only to an address the
        // plugin (or the store) may reach
        connection.instanceFollowRedirects = false
        for (header in request.headers) connection.setRequestProperty(header.name, header.value)
        if (request.body.isNotEmpty()) {
            connection.doOutput = true
            connection.outputStream.use { it.write(request.body) }
        }
        val status = connection.responseCode
        val stream = if (status >= 400) connection.errorStream else connection.inputStream
        val body = stream?.use { input ->
            val out = java.io.ByteArrayOutputStream()
            val buffer = ByteArray(64 * 1024)
            while (out.size() < MOST_BODY) {
                val n = input.read(buffer, 0, minOf(buffer.size, MOST_BODY - out.size()))
                if (n < 0) break
                out.write(buffer, 0, n)
            }
            out.toByteArray()
        } ?: ByteArray(0)
        val headers = connection.headerFields.flatMap { (name, values) ->
            if (name == null) emptyList() else values.map { PluginHeader(name, it) }
        }
        PluginResponse(status.toUShort(), headers, body, null)
    } finally {
        connection.disconnect()
    }
} catch (e: Exception) {
    PluginResponse(0u, emptyList(), ByteArray(0), e.message ?: e.javaClass.simpleName)
}
