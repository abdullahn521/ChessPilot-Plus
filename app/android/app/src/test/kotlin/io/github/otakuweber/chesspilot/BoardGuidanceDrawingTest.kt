package io.github.otakuweber.chesspilot

import io.github.otakuweber.chesspilot.BoardGuidanceDrawing.Cell
import io.github.otakuweber.chesspilot.BoardGuidanceDrawing.Orientation
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class BoardGuidanceDrawingTest {
    private val start = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1"

    @Test fun flipMapsFilesAndRanksNotJustVerticalPosition() {
        val move = BoardGuidanceDrawing.parseMove("e2e4")!!
        assertEquals(Cell(4, 6), BoardGuidanceDrawing.cell(move.from, Orientation.WHITE))
        assertEquals(Cell(4, 4), BoardGuidanceDrawing.cell(move.to, Orientation.WHITE))
        assertEquals(Cell(3, 1), BoardGuidanceDrawing.cell(move.from, Orientation.BLACK))
        assertEquals(Cell(3, 3), BoardGuidanceDrawing.cell(move.to, Orientation.BLACK))
    }

    @Test fun rejectsMalformedAndImpossiblePromotionEncodings() {
        val invalid = listOf("e2e2", "E2e4", "e2e4q", "a7a8k", "a7c8q", "a9a8", "a7a8qq", " a7a8")
        for (uci in invalid) assertNull(uci, BoardGuidanceDrawing.parseMove(uci))
        assertEquals("a7b8n", BoardGuidanceDrawing.parseMove("a7b8n")?.uci)
        assertEquals("g2g1q", BoardGuidanceDrawing.parseMove("g2g1q")?.uci)
    }

    @Test fun invalidOrientationAndBoardCannotDrawStaleData() {
        assertNull(BoardGuidanceDrawing.position(start, "", "e2e4", "d2d4"))
        assertNull(BoardGuidanceDrawing.position(start, "w", null, null)?.best)
        assertNull(BoardGuidanceDrawing.position(start.replace("/8/8", "/9/8"), "w", "e2e4", null))
        assertNull(BoardGuidanceDrawing.position(start.replace("/8/8", "/7/8"), "b", "e2e4", null))
        assertNull(BoardGuidanceDrawing.position(start.replace(" w ", " ? "), "b", "e2e4", null))
    }

    @Test fun dropsSourceMismatchesAndContradictoryArrows() {
        val duplicate = BoardGuidanceDrawing.position(start, "w", "e2e4", "e2e4")!!
        assertEquals("e2e4", duplicate.best?.uci)
        assertNull(duplicate.warning)
        assertNull(BoardGuidanceDrawing.position(start, "w", "e7e5", null)?.best)
        assertNull(BoardGuidanceDrawing.position(start, "w", "e3e5", null)?.best)
        assertNull(BoardGuidanceDrawing.position(start, "w", "a1a2", null)?.best)
    }

    @Test fun describesArrowsWithoutRelyingOnColor() {
        val position = BoardGuidanceDrawing.position(start, "black", "e2e4", "d2d4")!!
        val description = BoardGuidanceDrawing.summary(position)
        assertTrue(description.contains("Black at the bottom"))
        assertTrue(description.contains("Best move arrow: e2e4"))
        assertTrue(description.contains("Warning arrow: d2d4"))
    }
}
