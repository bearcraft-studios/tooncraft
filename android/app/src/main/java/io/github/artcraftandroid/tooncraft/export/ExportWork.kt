package io.github.artcraftandroid.tooncraft.export

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import io.github.artcraftandroid.tooncraft.core.ExportResult
import io.github.artcraftandroid.tooncraft.core.SaveChoice

/**
 * The Export page's work: the job under way and what becomes of what it made. The model keeps it,
 * not the page: the page goes while the window is too small for the editor and comes back after,
 * and its job goes on meanwhile, never a second one beside it (which would empty the first's folder).
 * A job runs on [run]'s thread and ends on [post]'s, the screen's.
 */
class ExportWork(private val run: (Runnable) -> Unit, private val post: (Runnable) -> Unit) {
    /** A job of [steps] steps under way; [cancelled] once it was called off. */
    class Job(val steps: Int) {
        @Volatile var cancelled = false
    }

    var job by mutableStateOf<Job?>(null)
        private set

    /** A job called off whose thread hasn't ended yet (the next waits for it). */
    var stopping by mutableStateOf<Job?>(null)
        private set

    /** How much of the job is done. */
    var done by mutableFloatStateOf(0f)

    /** What was made being copied where the user picked. */
    var saving by mutableStateOf(false)

    /** What was made, until it is saved, shared or let go. */
    var made by mutableStateOf<ExportResult?>(null)

    /** A job has just made it: the page hands it out (once it shows, when the job ended with it away). */
    var toShare by mutableStateOf(false)

    /** The share sheet is in front; a target was chosen in it. */
    var sharing by mutableStateOf(false)
    var chosen by mutableStateOf(false)

    /** The page's alert: its title, message and buttons (whether each is destructive). */
    var alert by mutableStateOf<Triple<String, String, List<Pair<String, Boolean>>>?>(null)

    /** The unsaved alert's buttons, as the core gives them (none for other alerts). */
    var choices by mutableStateOf<List<SaveChoice>>(emptyList())

    /** Something was made or is being made, and is nowhere yet. */
    val underWay get() = job != null || saving || made != null

    /** Whether another job may start. */
    val free get() = job == null && stopping == null && !saving && !toShare && alert == null

    /**
     * Starts [work], a job of [steps] steps: what it returns is [made], to hand out. Called off or
     * failed, [letGo] lets go of what it held; [failed] is told why it failed. False (nothing
     * started) while another job, or what it made, is still being dealt with.
     */
    fun start(steps: Int, work: (Job) -> ExportResult, letGo: () -> Unit, failed: (Throwable) -> Unit): Boolean {
        if (!free) return false
        val running = Job(steps)
        job = running
        done = 0f
        run(
            Runnable {
                val outcome = runCatching { work(running) }
                post(
                    Runnable {
                        if (stopping === running) stopping = null
                        // called off: the sheet went already, and nothing is shared or told
                        if (running.cancelled) {
                            letGo()
                            return@Runnable
                        }
                        job = null
                        outcome.onSuccess {
                            made = it
                            toShare = true
                        }.onFailure {
                            letGo()
                            failed(it)
                        }
                    },
                )
            },
        )
        return true
    }

    /** Calls the job off: its sheet goes at once, its thread stops at its next look. False with none. */
    fun cancel(): Boolean {
        val running = job ?: return false
        running.cancelled = true
        stopping = running
        job = null
        return true
    }
}
