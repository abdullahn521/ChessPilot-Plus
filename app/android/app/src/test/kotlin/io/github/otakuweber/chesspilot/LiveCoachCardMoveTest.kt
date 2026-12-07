package io.github.otakuweber.chesspilot

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class LiveCoachCardMoveTest {
    private val placement = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR"

    @Test fun rendersFullPieceAndSquaresForEitherSide() {
        val white = verifiedLiveCoachCardMove("$placement w KQkq - 0 1", "g1f3", "g1f3")
        assertEquals(LiveCoachCardMove("Knight", "♘", "g1", "f3"), white)
        val black = verifiedLiveCoachCardMove("$placement b KQkq - 0 1", "e7e5", "e7e5")
        assertEquals(LiveCoachCardMove("Pawn", "♟", "e7", "e5"), black)
    }

    @Test fun suppressesUnverifiedOrMismatchedSuggestions() {
        val fen = "$placement w KQkq - 0 1"
        assertNull(verifiedLiveCoachCardMove(fen, null, "g1f3"))
        assertNull(verifiedLiveCoachCardMove(fen, "g1f3", "g1h3"))
        assertNull(verifiedLiveCoachCardMove(null, "g1f3", "g1f3"))
    }

    @Test fun rejectsBadSquaresEmptySourceWrongSideAndMalformedBoards() {
        val fen = "$placement w KQkq - 0 1"
        for (move in arrayOf("g1f9", "g1g1", "g3f3", "e7e5")) {
            assertNull(verifiedLiveCoachCardMove(fen, move, move))
        }
        assertNull(verifiedLiveCoachCardMove("8/8/8 w", "g1f3", "g1f3"))
    }

    @Test fun guidanceRequiresTheSamePositionAndConfirmedOrientation() {
        val fen = "$placement w KQkq - 0 1"
        assertEquals(fen, verifiedLiveCoachGuidanceFen(fen, "w", fen, "w"))
        assertEquals(fen, verifiedLiveCoachGuidanceFen(fen, "b", fen, "b"))
        assertNull(verifiedLiveCoachGuidanceFen(fen, "w", fen, "b"))
        assertNull(verifiedLiveCoachGuidanceFen(fen, "unknown", fen, "unknown"))
        assertNull(verifiedLiveCoachGuidanceFen(fen, "w", "$placement b KQkq - 0 1", "w"))
        assertNull(verifiedLiveCoachGuidanceFen(fen, "w", fen, null))
    }
}
