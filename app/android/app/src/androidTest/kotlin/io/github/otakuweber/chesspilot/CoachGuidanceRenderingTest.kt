package io.github.otakuweber.chesspilot

import android.graphics.Bitmap
import android.graphics.Canvas
import android.os.ParcelFileDescriptor
import android.os.SystemClock
import android.view.View
import android.view.ViewGroup
import android.widget.Switch
import android.widget.TextView
import androidx.test.platform.app.InstrumentationRegistry
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/** Actual Android drawing with a synthetic position; no capture or touch grants. */
class CoachGuidanceRenderingTest {
    private val fen = "rnbqkbnr/pppp1ppp/8/4p3/8/5P2/PPPPP1PP/RNBQKBNR w KQkq - 0 2"

    private fun export(bitmap: Bitmap, name: String) {
        // Gradle removes the test APK. Persist synthetic fixtures to emulator shell storage.
        require(name.matches(Regex("coach-guidance-(white|black|pane)\\.png")))
        val pipes = InstrumentationRegistry.getInstrumentation().uiAutomation.executeShellCommandRw(
            "dd of=/data/local/tmp/plynova-guidance-evidence/$name",
        )
        ParcelFileDescriptor.AutoCloseOutputStream(pipes[1]).use {
            assertTrue(bitmap.compress(Bitmap.CompressFormat.PNG, 100, it))
        }
        ParcelFileDescriptor.AutoCloseInputStream(pipes[0]).use { it.readBytes() }
    }

    @Test fun rendersBothArrowsInBothOrientationsAndClearsStaleGuidance() {
        val instrument = InstrumentationRegistry.getInstrumentation()
        val context = instrument.targetContext
        instrument.runOnMainSync {
            val board = BoardGuidanceView(context)
            val size = (216 * context.resources.displayMetrics.density).toInt()
            val width = View.MeasureSpec.makeMeasureSpec(size, View.MeasureSpec.EXACTLY)
            val height = View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED)
            fun snapshot(name: String, orientation: String): Bitmap {
                // The blue arrow is a fixture recommendation, not a strength claim.
                assertTrue(board.render(fen, orientation, "b1c3", "g2g4"))
                board.measure(width, height)
                board.layout(0, 0, board.measuredWidth, board.measuredHeight)
                val bitmap = Bitmap.createBitmap(board.width, board.height, Bitmap.Config.ARGB_8888)
                board.draw(Canvas(bitmap))
                export(bitmap, name)
                return bitmap
            }
            val white = snapshot("coach-guidance-white.png", "w")
            val black = snapshot("coach-guidance-black.png", "b")
            val legend = board.contentDescription.toString()
            assertTrue(legend.contains("Best move arrow: b1c3"))
            assertTrue(legend.contains("Warning arrow: g2g4"))
            assertFalse(board.isClickable)
            fun arrowColumn(bitmap: Bitmap, color: Int): Float {
                val limit = (175 * context.resources.displayMetrics.density).toInt().coerceAtMost(bitmap.height)
                val xs = mutableListOf<Int>()
                for (y in 0 until limit) for (x in 0 until bitmap.width) {
                    if (bitmap.getPixel(x, y) == color) xs.add(x)
                }
                assertTrue("Arrow needs a visible drawn body; got ${xs.size} pixels", xs.size >= 8)
                return xs.average().toFloat()
            }
            val blue = 0xff136fd9.toInt()
            val orange = 0xffa94100.toInt()
            assertTrue(arrowColumn(white, blue) < arrowColumn(white, orange))
            assertTrue(arrowColumn(black, blue) > arrowColumn(black, orange))
            white.recycle()
            black.recycle()
            assertFalse(board.render(fen, "unknown", "b1c3", "g2g4"))
            assertEquals(View.GONE, board.visibility)
            assertEquals(null, board.contentDescription)
        }
    }

    @Test fun coachShowsVerifiedAdviceBeforeToolsAndDropsMismatchedGuidance() {
        val instrument = InstrumentationRegistry.getInstrumentation()
        val context = instrument.targetContext
        val prefs = CoachGuidancePreferences(context)
        val orig = listOf(prefs.bestArrow, prefs.warningArrow, prefs.commentary, prefs.voice, prefs.conversation)
        lateinit var pane: LiveCoachPane
        fun state(orientation: String, revision: Long) = JSONObject()
            .put("capture_identity", JSONObject().put("epoch", 1).put("revision", revision))
            .put("live_coach_scope", 1).put("generation", 1).put("orientation", orientation)
            .put("confirmed_fen", fen)
        fun visible(root: View): List<View> = if (root.visibility != View.VISIBLE) emptyList()
            else listOf(root) + if (root is ViewGroup) (0 until root.childCount).flatMap {
                visible(root.getChildAt(it))
            } else emptyList()
        fun labels() = visible(pane.view).filterIsInstance<TextView>().map { it.text.toString() }
        fun await(label: String, condition: () -> Boolean) {
            val stop = SystemClock.uptimeMillis() + 5_000
            var ready = false
            while (!ready && SystemClock.uptimeMillis() < stop) {
                instrument.runOnMainSync { ready = condition() }
                if (!ready) SystemClock.sleep(30)
            }
            assertTrue(label, ready)
        }
        try {
            prefs.bestArrow = true
            prefs.warningArrow = true
            prefs.commentary = true
            prefs.voice = false
            prefs.conversation = true
            instrument.runOnMainSync {
                pane = LiveCoachPane(context, request = {
                    JSONObject()
                        .put("pick", JSONObject().put("uci", "b1c3").put("reason", "Develops the knight."))
                        .put("warning", JSONObject().put("phase", "done").put("quality", "Blunder")
                            .put("uci", "g2g4").put("reason", "Allows queen to h4, checkmate."))
                        .put("guidance", JSONObject().put("fen", fen).put("orientation", "w")
                            .put("best", "b1c3").put("warning", "g2g4"))
                })
                pane.update(state("w", 1L))
            }
            await("Coach should automatically show both verified cards") { labels().contains("g2 → g4") }
            instrument.runOnMainSync {
                val texts = labels()
                assertTrue(texts.any { it.contains("Knight") })
                assertTrue(texts.contains("b1 → c3"))
                assertTrue(texts.contains("Allows queen to h4, checkmate."))
                assertTrue(texts.any { it.startsWith("Coach tools") })
                assertFalse(texts.contains("Check another move"))
                assertTrue(visible(pane.view).filterIsInstance<BoardGuidanceView>().any {
                    it.contentDescription.toString().contains("Warning arrow: g2g4")
                })
                val density = context.resources.displayMetrics.density
                val width = (290 * density).toInt()
                val height = (580 * density).toInt()
                pane.view.measure(View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(height, View.MeasureSpec.EXACTLY))
                pane.view.layout(0, 0, width, height)
                val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
                try {
                    val canvas = Canvas(bitmap)
                    canvas.drawColor(0xff15121b.toInt())
                    pane.view.draw(canvas)
                    export(bitmap, "coach-guidance-pane.png")
                } finally {
                    bitmap.recycle()
                }
                pane.update(state("b", 2L))
                assertFalse(labels().contains("b1 → c3"))
                assertTrue(visible(pane.view).filterIsInstance<BoardGuidanceView>().isEmpty())
            }
            // The simulated worker still returns white-oriented guidance; neither card nor arrow may reappear.
            await("Mismatched orientation should retain the pending text only") {
                labels().contains("Stockfish is still comparing moves.")
            }
            instrument.runOnMainSync {
                assertFalse(labels().contains("g2 → g4"))
                assertTrue(visible(pane.view).filterIsInstance<BoardGuidanceView>().isEmpty())
            }
        } finally {
            instrument.runOnMainSync { runCatching { pane.close() } }
            prefs.bestArrow = orig[0]
            prefs.warningArrow = orig[1]
            prefs.commentary = orig[2]
            prefs.voice = orig[3]
            prefs.conversation = orig[4]
        }
    }

    @Test fun overlaySwitchIsOffByDefaultAndDropsAnInFlightReplyWhenDisabled() {
        val instrument = InstrumentationRegistry.getInstrumentation()
        val entered = CountDownLatch(1)
        val release = CountDownLatch(1)
        val completed = CountDownLatch(1)
        lateinit var overlay: OverlayIntelligence
        lateinit var toggle: Switch
        val changes = mutableListOf<Boolean>()
        val state = JSONObject()
            .put("capture_identity", JSONObject().put("epoch", 1).put("revision", 1))
            .put("live_coach_scope", 1).put("generation", 1).put("orientation", "w")
            .put("confirmed_fen", fen)
        try {
            instrument.runOnMainSync {
                overlay = OverlayIntelligence(
                    instrument.targetContext, false, {}, {},
                    coachRequest = {
                        entered.countDown()
                        release.await(5, TimeUnit.SECONDS)
                        completed.countDown()
                        JSONObject()
                    },
                    onCoachEnabledChange = { changes.add(it) },
                )
                val toolbar = overlay.view.getChildAt(0) as ViewGroup
                toggle = (0 until toolbar.childCount).map(toolbar::getChildAt).filterIsInstance<Switch>().single()
                overlay.update(state)
                assertFalse(toggle.isChecked)
            }
            assertFalse("Off must not issue Coach requests", entered.await(400, TimeUnit.MILLISECONDS))
            instrument.runOnMainSync { toggle.performClick() }
            assertTrue("On must start a request", entered.await(5, TimeUnit.SECONDS))
            instrument.runOnMainSync { toggle.performClick() }
            release.countDown()
            assertTrue(completed.await(5, TimeUnit.SECONDS))
            instrument.runOnMainSync {
                assertFalse(toggle.isChecked)
                assertEquals(listOf(true, false), changes)
                val pane = overlay.view.getChildAt(overlay.view.childCount - 1)
                assertEquals(View.GONE, pane.visibility)
            }
        } finally {
            release.countDown()
            instrument.runOnMainSync { runCatching { overlay.closeCoach() } }
        }
    }

    @Test fun presentationPreferencesPersistIndependently() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val store = CoachGuidancePreferences(context)
        val orig = listOf(store.bestArrow, store.warningArrow, store.commentary, store.voice,
            store.conversation, store.humanGmSelected)
        try {
            store.bestArrow = false
            store.warningArrow = true
            store.commentary = true
            store.voice = true
            store.conversation = false
            store.humanGmSelected = true
            val reopened = CoachGuidancePreferences(context)
            assertFalse(reopened.bestArrow)
            assertTrue(reopened.warningArrow)
            assertTrue(reopened.commentary)
            assertTrue(reopened.voice)
            assertFalse(reopened.conversation)
            assertTrue(reopened.humanGmSelected)
            reopened.voice = false
            val unchanged = CoachGuidancePreferences(context)
            assertFalse(unchanged.bestArrow)
            assertTrue(unchanged.warningArrow)
            assertTrue(unchanged.commentary)
            assertFalse(unchanged.voice)
        } finally {
            store.bestArrow = orig[0]
            store.warningArrow = orig[1]
            store.commentary = orig[2]
            store.voice = orig[3]
            store.conversation = orig[4]
            store.humanGmSelected = orig[5]
        }
    }
}
