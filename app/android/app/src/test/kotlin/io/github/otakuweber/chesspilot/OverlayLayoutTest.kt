package io.github.otakuweber.chesspilot

import kotlin.math.roundToInt
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class OverlayLayoutTest {
    @Test fun threeIndependentTargetsFitAtCommonDisplayDensities() {
        for (density in listOf(.75f, 1f, 1.25f, 1.5f, 2f, 2.625f, 2.75f, 3f, 3.5f, 4f)) {
            val target = (OverlayLayout.TOUCH * density).roundToInt()
            assertEquals(target, OverlayLayout.widthPx(target) / 3)
        }
        assertEquals(144, OverlayLayout.WIDTH)
        assertEquals(108, OverlayLayout.HEIGHT)
        assertEquals(33, OverlayLayout.CAPSULE)
    }

    @Test fun unknownBoardStillAllowsANativePanel() {
        val safe = PaneRect(0, 0, 360, 720)
        val controls = PaneRect(216, 20, 360, 128)
        val panel = requireNotNull(placePerformance(safe, controls, null, 228, 118, 6))
        assertTrue(safe.contains(panel))
        assertTrue(!panel.overlaps(controls))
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
