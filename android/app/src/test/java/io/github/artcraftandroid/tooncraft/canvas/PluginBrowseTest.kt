package io.github.artcraftandroid.tooncraft.canvas

import io.github.artcraftandroid.tooncraft.core.PluginOffer
import io.github.artcraftandroid.tooncraft.core.PluginRegistryInterface
import io.github.artcraftandroid.tooncraft.core.PluginUpdate
import io.github.artcraftandroid.tooncraft.core.RegistryCard
import io.github.artcraftandroid.tooncraft.core.RegistryList
import io.github.artcraftandroid.tooncraft.core.RegistryOffer
import io.github.artcraftandroid.tooncraft.core.RegistryPage
import io.github.artcraftandroid.tooncraft.core.RegistrySort
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.lang.reflect.Proxy

/** The plugin store as the Plugins page browses it: the list kept then read again, search, a download asked about before anything is kept, and what Remove and Check for Updates tell the store. */
class PluginBrowseTest {
    private fun card(id: String) = RegistryCard(
        id = id, name = id, author = "Jane", authorLine = "By Jane", description = "Does a thing.", repo = "jane/$id", picture = null,
        downloads = 1234uL, downloadsCount = "1,234", downloadsText = "1,234 downloads", updatedText = "Updated 3 days ago",
        tags = emptyList(), installed = null, update = false, badge = null,
    )

    private fun list(vararg ids: String, query: String = "", updates: UInt = 0u) = RegistryList(
        cards = ids.map(::card), summary = "Showing ${ids.size} plugins", note = null, empty = "No plugins found.",
        updates = updates, unlistedUpdates = emptyList(), query = query, sort = RegistrySort.DOWNLOADS, installedOnly = false,
    )

    private fun page(id: String) = RegistryPage(
        card = card(id), versionLine = "Version 1.0.0", repoLine = "github.com/jane/$id", repoUrl = "https://github.com/jane/$id",
        updatedLine = null, updatedUrl = null, authorUrl = null, fundingUrl = null, on = null, canDo = null, restrictedNote = null, readme = emptyList(), noReadme = null, notes = emptyList(), note = null,
    )

    /** A store answering as [answer] says by method name, noting each call. */
    private class Calls {
        val made = mutableListOf<String>()
    }

    private fun registry(calls: Calls, answer: (String, Array<out Any?>) -> Any?): PluginRegistryInterface =
        Proxy.newProxyInstance(PluginRegistryInterface::class.java.classLoader, arrayOf(PluginRegistryInterface::class.java)) { _, m, args ->
            val given = args ?: emptyArray()
            calls.made += (listOf(m.name) + given.map { it.toString() }).joinToString(" ")
            answer(m.name, given)
        } as PluginRegistryInterface

    private fun browse(r: PluginRegistryInterface, told: MutableList<String> = mutableListOf(), offers: MutableList<PluginOffer> = mutableListOf(), installs: IntArray = IntArray(1)) =
        PluginBrowse(r, CoroutineScope(Dispatchers.Unconfined), tell = { told += it }, offered = { offers += it }, installed = { installs[0]++ }, io = Dispatchers.Unconfined)

    @Test
    fun browseShowsTheListKeptAtOnceThenTheListReadAgain() {
        val calls = Calls()
        val r = registry(calls) { name, _ ->
            when (name) {
                "list" -> list("kept")
                "refresh" -> list("kept", "fresh", updates = 2u)
                else -> null
            }
        }
        val b = browse(r)
        b.open()
        assertEquals(listOf("kept", "fresh"), b.list?.cards?.map { it.id })
        assertEquals(2, b.updates)
        assertFalse(b.reading)
        // opening reads again only if what is kept is old (the core decides): asked without force
        assertTrue(calls.made.contains("refresh false"))
    }

    @Test
    fun aSearchGoesToTheStoreAndItsListShows() {
        val calls = Calls()
        val r = registry(calls) { name, args -> if (name == "search") list("grid", query = args[0] as String) else null }
        val b = browse(r)
        b.search("grid")
        assertEquals("grid", b.query)
        assertEquals(listOf("grid"), b.list?.cards?.map { it.id })
        assertTrue(calls.made.contains("search grid"))
    }

    @Test
    fun aDownloadIsOfferedFirstAndInstalledOnlyOnceAccepted() {
        val calls = Calls()
        val offer = PluginOffer(name = "Grid", message = "Version 1.0.0\nFrom github.com/jane/grid.", refused = null)
        val r = registry(calls) { name, _ ->
            when (name) {
                "offer" -> RegistryOffer(offer, "jane.grid")
                "install" -> null
                "list" -> list("jane.grid")
                "page" -> page("jane.grid")
                else -> null
            }
        }
        val offers = mutableListOf<PluginOffer>()
        val installs = IntArray(1)
        val b = browse(r, offers = offers, installs = installs)
        b.askUrl()
        b.install("jane.grid")
        assertEquals(listOf(offer), offers)
        assertFalse("nothing installed before it is accepted", calls.made.any { it.startsWith("install") })
        assertNull(b.accept())
        assertTrue(calls.made.contains("install"))
        assertEquals(1, installs[0])
        assertFalse("the address' field closes once it went in", b.askingUrl)
    }

    @Test
    fun aDownloadRefusedSaysWhyAndOffersNothing() {
        val told = mutableListOf<String>()
        val offers = mutableListOf<PluginOffer>()
        val r = registry(Calls()) { name, _ ->
            if (name == "offerUrl") RegistryOffer(PluginOffer("", "", "Only https addresses can be used."), "") else null
        }
        val b = browse(r, told = told, offers = offers)
        b.askUrl()
        b.installUrl()
        assertTrue("nothing typed: nothing asked of the store", told.isEmpty() && b.askingUrl)
        b.urlText = "http://example.com/x.craft-plugin"
        b.installUrl()
        assertEquals(listOf("Only https addresses can be used."), told)
        assertTrue(offers.isEmpty())
        assertFalse(b.fetching)
        assertTrue("the address stays, to be put right", b.askingUrl)
    }

    @Test
    fun anUpdateTheListDoesNotShowIsCountedAndTakenFromWhereThePluginCameFrom() {
        val calls = Calls()
        val offer = PluginOffer(name = "Onion", message = "Version 1.1.0", refused = null)
        var known = listOf(PluginUpdate("sam.onion", "Onion", "1.0.0 to 1.1.0"))
        val r = registry(calls) { name, _ ->
            when (name) {
                // (a method giving an unsigned number has a hash in its name)
                "unlistedUpdates" -> known
                "offerUpdate" -> RegistryOffer(offer, "sam.onion")
                else -> if (name.startsWith("updatesKnown")) known.size else null
            }
        }
        val offers = mutableListOf<PluginOffer>()
        val b = browse(r, offers = offers)
        b.countUpdates()
        assertEquals(1, b.updates)
        assertEquals(known, b.unlisted)
        b.update("sam.onion")
        assertEquals(listOf(offer), offers)
        assertTrue(calls.made.contains("offerUpdate sam.onion"))
        assertFalse("never the list's entry", calls.made.any { it.startsWith("offer ") })
        // once it is in, with Browse never opened, its row goes
        known = emptyList()
        assertNull(b.accept())
        assertEquals(0, b.updates)
        assertTrue(b.unlisted.isEmpty())
    }

    @Test
    fun declineRemoveAndCheckForUpdatesReachTheStore() {
        val calls = Calls()
        val told = mutableListOf<String>()
        val r = registry(calls) { name, _ ->
            when (name) {
                "checkUpdates" -> "1 plugin has an update."
                "list" -> list("a", updates = 1u)
                else -> null
            }
        }
        val b = browse(r, told = told)
        b.decline()
        assertTrue(calls.made.contains("decline"))
        b.removed("jane.grid")
        assertTrue(calls.made.contains("forget jane.grid"))
        b.checkUpdates()
        assertEquals(listOf("1 plugin has an update."), told)
        assertEquals(1, b.updates)
    }
}
