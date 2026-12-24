package io.github.artcraftandroid.tooncraft.canvas

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import io.github.artcraftandroid.tooncraft.core.PluginOffer
import io.github.artcraftandroid.tooncraft.core.PluginRegistryInterface
import io.github.artcraftandroid.tooncraft.core.PluginUpdate
import io.github.artcraftandroid.tooncraft.core.RegistryList
import io.github.artcraftandroid.tooncraft.core.RegistryOffer
import io.github.artcraftandroid.tooncraft.core.RegistryPage
import io.github.artcraftandroid.tooncraft.core.RegistrySort
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * The plugin store as the Plugins page browses it (docs/plugins.md): Browse's list, searched and
 * sorted, read again off the main thread; a plugin's page; a download offered for a yes first
 * ([offered]) and installed once it is accepted ([accept]). The core does the work ([registry]); this
 * holds what the screens show, and runs the calls that wait for the network on [io]. What can't be
 * done is [tell]ed; [installed] hears every install, so the plugins' list is read again.
 */
class PluginBrowse(
    private val registry: PluginRegistryInterface,
    private val scope: CoroutineScope,
    private val tell: (String) -> Unit,
    private val offered: (PluginOffer) -> Unit,
    private val installed: () -> Unit,
    private val io: CoroutineDispatcher = Dispatchers.IO,
) {
    /** The pictures on Browse's cards and on the page open. */
    val pictures = StorePictures(scope, io, read = { address -> registry.loadPicture(address)?.bytes })

    /** What Browse shows (its search, order and filter with it); none until it is first opened. */
    var list by mutableStateOf<RegistryList?>(null)
        private set

    /** The search typed (shown at once, ahead of the list read for it). */
    var query by mutableStateOf("")
        private set

    val sort: RegistrySort get() = list?.sort ?: RegistrySort.DOWNLOADS
    val installedOnly: Boolean get() = list?.installedOnly ?: false

    /** The list is being read again. */
    var reading by mutableStateOf(false)
        private set

    /** The plugin page open, if one is. */
    var page by mutableStateOf<RegistryPage?>(null)
        private set

    /** A download is under way (Install, Update or Install from URL). */
    var fetching by mutableStateOf(false)
        private set

    /** The updates known for the plugins installed: the Plugins page's Browse row says how many. */
    var updates by mutableStateOf(0)
        private set

    /** Those of them whose plugin the list doesn't show: a row each on the Plugins page. */
    var unlisted by mutableStateOf<List<PluginUpdate>>(emptyList())
        private set

    /** Install from URL's field is open, with what is typed in it. */
    var askingUrl by mutableStateOf(false)
        private set
    var urlText by mutableStateOf("")


    /** Browse opened: the list kept at once, then read again (if it's over an hour old) with the updates. */
    fun open() {
        pictures.askAgain()
        runCatching { registry.list() }.getOrNull()?.let(::shown)
        refresh(force = false)
    }

    /** The list read again, and the installed plugins' releases for updates. */
    fun refresh(force: Boolean = true) {
        if (reading) return
        reading = true
        scope.launch {
            val read = withContext(io) { runCatching { registry.refresh(force) }.getOrNull() }
            reading = false
            if (read != null) shown(read)
        }
    }

    private fun shown(read: RegistryList) {
        list = read
        query = read.query
        updates = read.updates.toInt()
        unlisted = read.unlistedUpdates
    }

    fun search(text: String) {
        query = text
        runCatching { registry.search(text) }.getOrNull()?.let(::shown)
    }

    /** Browse in the order [by], kept for the next run. */
    fun sortBy(by: RegistrySort) {
        runCatching { registry.sortBy(by) }.getOrNull()?.let(::shown)
    }

    fun showInstalledOnly(only: Boolean) {
        runCatching { registry.showInstalledOnly(only) }.getOrNull()?.let(::shown)
    }

    /** Check for updates (the Plugins page's): the list and the installed plugins' releases read again, and how many updates there are told. */
    fun checkUpdates() {
        if (reading) return
        reading = true
        scope.launch {
            val said = withContext(io) { runCatching { registry.checkUpdates() }.getOrNull() }
            reading = false
            runCatching { registry.list() }.getOrNull()?.let(::shown)
            tell(said ?: "Couldn't check for updates.")
        }
    }

    /** Plugin [id]'s page: what is kept at once, then its release and README read again. */
    fun openPage(id: String) {
        pictures.leavePage()
        page = runCatching { registry.page(id) }.getOrNull()
        scope.launch {
            val read = withContext(io) { runCatching { registry.loadPage(id) }.getOrNull() }
            if (read != null && page?.card?.id == id) page = read
        }
    }

    fun closePage() {
        pictures.leavePage()
        page = null
    }

    /** Listed plugin [id]'s newest release downloaded and offered for a yes first. */
    fun install(id: String) = download { it.offer(id) }

    /** Installed plugin [id]'s newest release downloaded from where it came from, and offered for a yes first. */
    fun update(id: String) = download { it.offerUpdate(id) }

    fun askUrl() {
        urlText = ""
        askingUrl = true
    }

    fun cancelUrl() {
        askingUrl = false
    }

    /** What Install from URL was given, downloaded and offered for a yes first. */
    fun installUrl() {
        val text = urlText
        if (text.isBlank()) return
        download { it.offerUrl(text) }
    }

    private fun download(ask: (PluginRegistryInterface) -> RegistryOffer) {
        if (fetching) return
        fetching = true
        scope.launch {
            val got = withContext(io) { runCatching { ask(registry) }.getOrNull() }
            fetching = false
            val refused = got?.offer?.refused
            when {
                got == null -> tell("This plugin couldn't be downloaded.")
                refused != null -> tell(refused)
                else -> {
                    offered(got.offer)
                }
            }
        }
    }

    /** The store's download accepted: installed (off, unless an update of one that is on). What to say, if anything. */
    fun accept(): String? {
        val said = runCatching { registry.install() }.getOrElse { "This plugin couldn't be installed." }
        if (said == null) askingUrl = false
        installed()
        changed()
        return said
    }

    /** The store's download let go. */
    fun decline() {
        runCatching { registry.decline() }
    }

    /** Plugin [id] removed on the Plugins page: the store forgets where it came from. */
    fun removed(id: String) {
        runCatching { registry.forget(id) }
        changed()
    }

    /** A plugin turned on or off, installed or removed: what Browse and the page show read again. */
    fun changed() {
        if (list != null) runCatching { registry.list() }.getOrNull()?.let(::shown) else if (updates > 0) countUpdates()
        page?.card?.id?.let { id -> page = runCatching { registry.page(id) }.getOrNull() ?: page }
    }

    /** The updates known, counted off the main thread, for the Plugins page's Browse row. */
    fun countUpdates() {
        scope.launch {
            withContext(io) { runCatching { registry.updatesKnown() to registry.unlistedUpdates() }.getOrNull() }?.let { (known, off) ->
                updates = known.toInt()
                unlisted = off
            }
        }
    }
}
