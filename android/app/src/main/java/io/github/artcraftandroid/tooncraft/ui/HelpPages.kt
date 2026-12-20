package io.github.artcraftandroid.tooncraft.ui

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import io.github.artcraftandroid.tooncraft.canvas.CanvasViewModel
import io.github.artcraftandroid.tooncraft.core.helpPage
import io.github.artcraftandroid.tooncraft.core.helpPageFrame
import io.github.artcraftandroid.tooncraft.core.helpPageLooks
import io.github.artcraftandroid.tooncraft.core.reviewQuestion

/** The places of the Help card's rows Leave a Review's question leads to. */
private const val REPORT_ROW = 2u
private const val REVIEW_ROW = 3u

/** A Help card's row tapped (its place): its page, or ([ask]) Leave a Review's question first. */
fun CanvasViewModel.openHelp(row: Int, ask: Boolean) {
    if (ask) helpAsking = true else helpPage = row.toUInt()
}

/**
 * What shows over the screen from the Help card (the projects screen's and the editor's): Leave a
 * Review's question, then a row's page as a sheet: its title, Close, its words scrolling, its link's
 * button (opened in the browser). The words and the sheet's place are the core's.
 */
@Composable
fun HelpPages(vm: CanvasViewModel, w: Float, h: Float) {
    val context = LocalContext.current
    if (vm.helpAsking) {
        val q = remember { reviewQuestion() }
        Alert(w, h, q.title, q.message, listOf(q.report to false, q.review to false, q.cancel to false)) { i ->
            vm.helpAsking = false
            vm.helpPage = when (i) {
                0 -> REPORT_ROW
                1 -> REVIEW_ROW
                else -> null
            }
        }
        return
    }
    val row = vm.helpPage ?: return
    val page = remember(row) { helpPage(row) } ?: run {
        vm.helpPage = null
        return
    }
    val t = Look.theme
    val k = Look.projects
    val z = remember { helpPageLooks() }
    val f = helpPageFrame(w, h)
    Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = k.dim)).blockTouches())
    Box(
        Modifier.offset(f.x.dp, f.y.dp).size(f.width.dp, f.height.dp)
            .background(rgb(k.helpFill), RoundedCornerShape(z.radius.dp))
            .border(1.dp, rgb(k.helpBorder), RoundedCornerShape(z.radius.dp))
            .blockTouches(),
    ) {
        Column(Modifier.fillMaxSize()) {
            // the bar: the title in the middle, Close at the right, a line under them
            Box(Modifier.fillMaxWidth().height(z.bar.dp)) {
                Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                    Text(page.title, color = rgb(k.helpRow), fontSize = units(z.titleSize), fontFamily = Look.family, fontWeight = FontWeight.SemiBold)
                }
                Box(
                    Modifier.align(Alignment.CenterEnd).size(z.closeWidth.dp, z.bar.dp)
                        .clickable { vm.helpPage = null }
                        .padding(end = z.inset.dp),
                    contentAlignment = Alignment.CenterEnd,
                ) {
                    Text(z.close, color = rgb(k.helpRow), fontSize = units(z.titleSize), fontFamily = Look.family, fontWeight = FontWeight.Medium)
                }
            }
            Box(Modifier.fillMaxWidth().height(1.dp).background(rgb(k.helpBorder)))
            // the words, scrolling, and the link's button after them
            Column(
                Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(z.inset.dp),
                verticalArrangement = Arrangement.spacedBy(z.gap.dp),
            ) {
                for (para in page.paragraphs) {
                    val item = para.startsWith("- ")
                    if (item) {
                        // a list item: its bullet, its words hanging beside it
                        Row(Modifier.padding(start = z.indent.dp)) {
                            Text("• ", color = rgb(k.helpRow), fontSize = units(z.textSize), lineHeight = units(z.line), fontFamily = Look.family, fontWeight = FontWeight.Medium)
                            Text(para.removePrefix("- "), color = rgb(k.helpRow), fontSize = units(z.textSize), lineHeight = units(z.line), fontFamily = Look.family, fontWeight = FontWeight.Medium)
                        }
                    } else {
                        Text(para, color = rgb(k.helpRow), fontSize = units(z.textSize), lineHeight = units(z.line), fontFamily = Look.family, fontWeight = FontWeight.Medium)
                    }
                }
                page.link?.let { link ->
                    Spacer(Modifier.height((z.linkGap - z.gap).dp))
                    Box(
                        Modifier.fillMaxWidth().height(z.linkHeight.dp)
                            .background(rgb(t.accent1), RoundedCornerShape(z.linkRadius.dp))
                            .clickable { openUrl(context, link.url) },
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(link.label, color = Color.White, fontSize = units(z.textSize), fontFamily = Look.family, fontWeight = FontWeight.Medium)
                    }
                }
            }
        }
    }
}

/** Opens [url] in the browser (nothing when there is none). */
internal fun openUrl(context: Context, url: String) {
    try {
        context.startActivity(Intent(Intent.ACTION_VIEW, url.toUri()).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    } catch (_: ActivityNotFoundException) {
    }
}
