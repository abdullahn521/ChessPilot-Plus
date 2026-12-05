package io.github.otakuweber.chesspilot

internal object OverlayLayout {
    const val WIDTH = 156
    const val TOUCH = 48
    const val SIDE_PADDING = 5
    const val VERTICAL_PADDING = 2
    const val ROW_GAP = 2
}

internal fun recognitionDelay(missed: Int): Long? =
    if (missed >= 6) null else 3_000L shl missed.coerceIn(0, 3)

internal data class PaneRect(val left: Int, val top: Int, val right: Int, val bottom: Int) {
    fun contains(other: PaneRect) = left <= other.left && top <= other.top &&
        right >= other.right && bottom >= other.bottom

    fun overlaps(other: PaneRect) = left < other.right && right > other.left &&
        top < other.bottom && bottom > other.top

    fun expanded(by: Int) = PaneRect(left - by, top - by, right + by, bottom + by)
}

internal fun placePerformance(safe: PaneRect, control: PaneRect, board: PaneRect,
                              width: Int, height: Int, gap: Int): PaneRect? {
    if (safe.right - safe.left < width || safe.bottom - safe.top < height) return null
    val x = control.left.coerceIn(safe.left, safe.right - width)
    val y = control.top.coerceIn(safe.top, safe.bottom - height)
    val positions = listOf(
        x to control.bottom + gap, x to control.top - gap - height,
        control.left - width - gap to y, control.right + gap to y,
        safe.left to safe.top, safe.right - width to safe.top,
        safe.left to safe.bottom - height, safe.right - width to safe.bottom - height,
    )
    return positions.asSequence()
        .map { (left, top) -> PaneRect(left, top, left + width, top + height) }
        .firstOrNull { safe.contains(it) && !it.overlaps(board.expanded(gap)) && !it.overlaps(control.expanded(gap)) }
}
