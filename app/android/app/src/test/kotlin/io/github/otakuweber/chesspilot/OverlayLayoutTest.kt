package io.github.otakuweber.chesspilot

import kotlin.math.roundToInt
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class OverlayLayoutTest {
    @Test fun missingBoardScansBackOffWithABoundedInterval() {
        assertEquals(listOf(3000L, 3000L, 6000L, 12000L, 24000L, 24000L, null, null),
            listOf(-1, 0, 1, 2, 3, 5, 6, 200).map(::recognitionDelay))
    }
    @Test fun threeIndependentTargetsFitAtCommonDisplayDensities() {
        for (density in listOf(.75f, 1f, 1.25f, 1.5f, 2f, 2.625f, 2.75f, 3f, 3.5f, 4f)) {
            fun px(dp: Int) = (dp * density).roundToInt()
            val available = px(OverlayLayout.WIDTH) - 2 * px(OverlayLayout.SIDE_PADDING)
            assertTrue("Density $density", available / 3 >= px(OverlayLayout.TOUCH))
        }
        val height = 2 * OverlayLayout.TOUCH + 2 * OverlayLayout.VERTICAL_PADDING + OverlayLayout.ROW_GAP
        assertTrue(height in 102..106)
    }
    @Test fun performanceNeverCoversTheBoardOrControls() {
        val safe = PaneRect(0, 0, 360, 720)
        val controls = PaneRect(204, 20, 360, 122)
        val board = PaneRect(0, 145, 360, 505)
        val panel = requireNotNull(placePerformance(safe, controls, board, 156, 110, 8))
        assertTrue(safe.contains(panel))
        assertTrue(!panel.overlaps(controls))
        assertTrue(!panel.overlaps(board))
        assertTrue(placePerformance(safe, controls, safe, 156, 110, 8) == null)
    }
}
