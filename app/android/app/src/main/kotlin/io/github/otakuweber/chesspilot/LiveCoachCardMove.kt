package io.github.otakuweber.chesspilot

internal data class LiveCoachCardMove(val piece: String, val icon: String, val from: String, val to: String)

/** Cards and arrows must use the same confirmed position, orientation and move evidence. */
internal fun verifiedLiveCoachGuidanceFen(
    currentFen: String?,
    currentOrientation: String?,
    guidanceFen: String?,
    guidanceOrientation: String?,
): String? = guidanceFen?.takeIf {
    it == currentFen && (currentOrientation == "w" || currentOrientation == "b") &&
        currentOrientation == guidanceOrientation
}

/** The renderer describes exactly the move verified by the guidance authority. */
internal fun verifiedLiveCoachCardMove(
    fen: String?,
    verified: String?,
    candidate: String?,
): LiveCoachCardMove? {
    if (fen == null || verified == null || verified != candidate) return null
    if (!Regex("^[a-h][1-8][a-h][1-8][qrbn]?$").matches(verified)) return null
    val from = verified.substring(0, 2)
    val to = verified.substring(2, 4)
    if (from == to) return null
    val fenFields = fen.split(' ')
    val side = fenFields.getOrNull(1)
    if (side != "w" && side != "b") return null
    val board = fenFields[0].split('/')
    if (board.size != 8) return null
    val file = from[0] - 'a'
    val rank = '8' - from[1]
    var source: Char? = null
    for ((row, pieces) in board.withIndex()) {
        var index = 0
        for (character in pieces) {
            when (character) {
                in '1'..'8' -> index += character - '0'
                in "pnbrqkPNBRQK" -> {
                    if (row == rank && index == file) source = character
                    index++
                }
                else -> return null
            }
            if (index > 8) return null
        }
        if (index != 8) return null
    }
    val piece = source ?: return null
    if (piece.isUpperCase() != (side == "w")) return null
    val (name, icons) = when (piece.lowercaseChar()) {
        'p' -> "Pawn" to "♙♟"
        'n' -> "Knight" to "♘♞"
        'b' -> "Bishop" to "♗♝"
        'r' -> "Rook" to "♖♜"
        'q' -> "Queen" to "♕♛"
        'k' -> "King" to "♔♚"
        else -> return null
    }
    return LiveCoachCardMove(name, icons[if (side == "w") 0 else 1].toString(), from, to)
}
