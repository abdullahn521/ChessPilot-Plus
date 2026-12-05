package io.github.otakuweber.chesspilot

internal object OverlayLayout {
    const val TOUCH = 48
    const val WIDTH = TOUCH * 3
    const val CAPSULE = 33
    const val STATUS = 12
    const val HEIGHT = TOUCH * 2 + STATUS

    fun widthPx(touchPx: Int) = touchPx * 3
}

internal data class PaneRect(val left: Int, val top: Int, val right: Int, val bottom: Int) {
    fun contains(other: PaneRect) = left <= other.left && top <= other.top &&
        right >= other.right && bottom >= other.bottom

    fun overlaps(other: PaneRect) = left < other.right && right > other.left &&
        top < other.bottom && bottom > other.top

    fun expanded(by: Int) = PaneRect(left - by, top - by, right + by, bottom + by)
}

internal fun placePerformance(safe: PaneRect, control: PaneRect, board: PaneRect?,
                              width: Int, height: Int, gap: Int): PaneRect? {
    if (safe.right - safe.left < width || safe.bottom - safe.top < height) return null
    val x = control.left.coerceIn(safe.left, safe.right - width)
    val y = control.top.coerceIn(safe.top, safe.bottom - height)
    val sides = listOf(control.left - width - gap to y, control.right + gap to y)
    val vertical = listOf(x to control.top - gap - height, x to control.bottom + gap)
    val corners = listOf(safe.left to safe.top, safe.right - width to safe.top,
        safe.left to safe.bottom - height, safe.right - width to safe.bottom - height)
    return (if (board == null) sides + vertical + corners else vertical + sides + corners)
        .asSequence()
        .map { (left, top) -> PaneRect(left, top, left + width, top + height) }
        .firstOrNull { safe.contains(it) && board?.expanded(gap)?.overlaps(it) != true && !it.overlaps(control.expanded(gap)) }
}
