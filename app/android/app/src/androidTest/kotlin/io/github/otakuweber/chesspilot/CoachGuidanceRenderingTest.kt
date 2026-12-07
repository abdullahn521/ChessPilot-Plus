package io.github.otakuweber.chesspilot

import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Actual Android drawing with a synthetic position; no capture or touch grants. */
class CoachGuidanceRenderingTest {
    @Test fun rendersBothArrowsInBothOrientationsAndClearsStaleGuidance() {
        val instrument = InstrumentationRegistry.getInstrumentation()
        val context = instrument.targetContext
        instrument.runOnMainSync {
            val board = BoardGuidanceView(context)
            val fen = "rnbqkbnr/pppp1ppp/8/4p3/8/5P2/PPPPP1PP/RNBQKBNR w KQkq - 0 2"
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
                context.openFileOutput(name, 0).use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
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

    @Test fun presentationPreferencesPersistIndependently() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val store = CoachGuidancePreferences(context)
        val orig = listOf(store.arrows, store.commentary, store.voice)
        try {
            store.arrows = false
            store.commentary = true
            store.voice = true
            val reopened = CoachGuidancePreferences(context)
            assertFalse(reopened.arrows)
            assertTrue(reopened.commentary)
            assertTrue(reopened.voice)
            reopened.voice = false
            val unchanged = CoachGuidancePreferences(context)
            assertFalse(unchanged.arrows)
            assertTrue(unchanged.commentary)
            assertFalse(unchanged.voice)
        } finally {
            store.arrows = orig[0]
            store.commentary = orig[1]
            store.voice = orig[2]
        }
    }
}
