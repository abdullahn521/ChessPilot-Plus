package io.github.otakuweber.chesspilot

import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.DashPathEffect
import android.graphics.Paint
import android.graphics.Path
import android.graphics.Typeface
import android.view.MotionEvent
import android.view.View
import kotlin.math.hypot
import kotlin.math.min
import kotlin.math.roundToInt

/** Local geometry only: authorization, move legality and root identity belong to the caller. */
internal object BoardGuidanceDrawing {
    enum class Orientation { WHITE, BLACK }
    data class Square(val file: Int, val rank: Int)
    data class Cell(val column: Int, val row: Int)
    data class Move(val from: Square, val to: Square, val uci: String)
    data class Position(
        val squares: List<Char>,
        val orientation: Orientation,
        val best: Move?,
        val warning: Move?,
    )

    private fun parseSquare(file: Char, rank: Char): Square? {
        if (file !in 'a'..'h' || rank !in '1'..'8') return null
        return Square(file - 'a', rank - '1')
    }

    fun cell(square: Square, orientation: Orientation): Cell =
        if (orientation == Orientation.WHITE) Cell(square.file, 7 - square.rank)
        else Cell(7 - square.file, square.rank)

    fun parseMove(uci: String): Move? {
        if (uci.length !in 4..5) return null
        val from = parseSquare(uci[0], uci[1]) ?: return null
        val to = parseSquare(uci[2], uci[3]) ?: return null
        if (from == to) return null
        if (uci.length == 5 && (uci[4] !in "qrbn" ||
                    !((from.rank == 6 && to.rank == 7) || (from.rank == 1 && to.rank == 0)) ||
                    kotlin.math.abs(from.file - to.file) > 1)
        ) return null
        return Move(from, to, uci)
    }

    fun position(
        fen: String, orientation: String, best: String?, warning: String?,
    ): Position? {
        if (fen.length !in 1..128) return null
        val side = when (orientation) {
            "w", "white" -> Orientation.WHITE
            "b", "black" -> Orientation.BLACK
            else -> return null
        }
        val fields = fen.split(' ')
        if (fields.size != 6 || fields[1] !in listOf("w", "b")) return null
        val ranks = fields[0].split('/')
        if (ranks.size != 8) return null
        val board = ArrayList<Char>(64)
        for (rank in ranks) {
            val start = board.size
            for (symbol in rank) {
                when (symbol) {
                    in '1'..'8' -> repeat(symbol - '0') { board.add(' ') }
                    in "pnbrqkPNBRQK" -> board.add(symbol)
                    else -> return null
                }
                if (board.size - start > 8) return null
            }
            if (board.size - start != 8) return null
        }
        fun checked(value: String?): Move? {
            val move = parseMove(value ?: return null) ?: return null
            val piece = board[(7 - move.from.rank) * 8 + move.from.file]
            val destination = board[(7 - move.to.rank) * 8 + move.to.file]
            if (piece == ' ' || piece.isUpperCase() != (fields[1] == "w") ||
                (destination != ' ' && destination.isUpperCase() == piece.isUpperCase())
            ) return null
            if (move.uci.length == 5 && (piece.lowercaseChar() != 'p' ||
                    (piece.isUpperCase() && move.to.rank != 7) ||
                    (piece.isLowerCase() && move.to.rank != 0))
            ) return null
            if (piece.lowercaseChar() == 'p' && move.to.rank in listOf(0, 7) && move.uci.length != 5) return null
            return move
        }
        val suggested = checked(best)
        val harmful = checked(warning)?.takeUnless {
            suggested?.from == it.from && suggested.to == it.to
        }
        return Position(board.toList(), side, suggested, harmful)
    }

    fun summary(position: Position): String = buildString {
        append("Last confirmed board. ")
        append(if (position.orientation == Orientation.WHITE) "White at the bottom. " else "Black at the bottom. ")
        append(position.best?.let { "Best move arrow: ${it.uci}. " } ?: "No best move arrow. ")
        append(position.warning?.let { "Warning arrow: ${it.uci}." } ?: "No warning arrow.")
    }
}

/**
 * Compact read-only mirror in the existing Coach pane, not an overlay on the
 * shared chessboard. This view never injects or handles gestures.
 */
internal class BoardGuidanceView(context: Context) : View(context) {
    private var diagram: BoardGuidanceDrawing.Position? = null
    private val fill = Paint(Paint.ANTI_ALIAS_FLAG)
    private val text = Paint(Paint.ANTI_ALIAS_FLAG).apply { typeface = Typeface.DEFAULT }
    private val route = Path()
    private val head = Path()
    private val recommendedColor = 0xff136fd9.toInt()
    private val warningColor = 0xffa94100.toInt()
    private val light = 0xffeee2cf.toInt()
    private val dark = 0xff917d6a.toInt()
    private val gutter = dp(4f)
    private val legendHeight = 3f * 16f * resources.displayMetrics.scaledDensity

    init {
        isClickable = false
        isLongClickable = false
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_YES
        visibility = GONE
    }

    fun render(fen: String, orientation: String, bestUci: String?, warningUci: String?): Boolean {
        val next = BoardGuidanceDrawing.position(fen, orientation, bestUci, warningUci)
        if (next == null) {
            clear()
            return false
        }
        if (next == diagram && visibility == VISIBLE) return true
        diagram = next
        contentDescription = BoardGuidanceDrawing.summary(next)
        visibility = VISIBLE
        invalidate()
        return true
    }

    fun clear() {
        diagram = null
        contentDescription = null
        visibility = GONE
        invalidate()
    }

    override fun onTouchEvent(event: MotionEvent): Boolean = false

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val measuredWidth = resolveSize(dp(196f).roundToInt(), widthMeasureSpec)
        val desiredHeight = min(measuredWidth.toFloat(), dp(196f)) + legendHeight + 2 * gutter
        setMeasuredDimension(measuredWidth, resolveSize(desiredHeight.roundToInt(), heightMeasureSpec))
    }

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        val position = diagram ?: return
        val boardSide = min(dp(196f), min(width.toFloat(), height.toFloat() - legendHeight) - 2 * gutter)
        if (boardSide <= 0f) return
        val left = (width - boardSide) / 2f
        val top = gutter
        val step = boardSide / 8f
        val boardBottom = top + boardSide
        for (rank in 0..7) for (file in 0..7) {
            val cell = BoardGuidanceDrawing.cell(BoardGuidanceDrawing.Square(file, rank), position.orientation)
            val x = left + cell.column * step
            val y = top + cell.row * step
            fill.style = Paint.Style.FILL
            fill.color = if ((file + rank) % 2 == 0) dark else light
            canvas.drawRect(x, y, x + step, y + step, fill)
            val piece = position.squares[(7 - rank) * 8 + file]
            val index = "KQRBNPkqrbnp".indexOf(piece)
            if (index >= 0) drawPiece(canvas, "♔♕♖♗♘♙♚♛♜♝♞♟"[index], piece.isUpperCase(), x, y, step)
        }

        position.warning?.let { arrow(canvas, it, position.orientation, left, top, step, true) }
        position.best?.let { arrow(canvas, it, position.orientation, left, top, step, false) }

        text.textAlign = Paint.Align.CENTER
        text.style = Paint.Style.FILL
        text.typeface = Typeface.DEFAULT
        text.color = Color.WHITE
        text.textSize = min(width / 23f, 12f * resources.displayMetrics.scaledDensity)
        val legendStep = legendHeight / 3f
        canvas.drawText(
            if (position.orientation == BoardGuidanceDrawing.Orientation.WHITE)
                "Last confirmed · White below" else "Last confirmed · Black below",
            width / 2f, boardBottom + legendStep * .76f, text,
        )
        position.best?.let {
            canvas.drawText("Solid › Best: ${it.uci}", width / 2f, boardBottom + legendStep * 1.76f, text)
        }
        position.warning?.let {
            canvas.drawText("Dashed › Warning: ${it.uci}", width / 2f, boardBottom + legendStep * 2.76f, text)
        }
    }

    private fun drawPiece(canvas: Canvas, glyph: Char, isWhite: Boolean, x: Float, y: Float, step: Float) {
        text.textSize = step * .74f
        text.typeface = Typeface.DEFAULT
        text.textAlign = Paint.Align.CENTER
        val baseline = y + (step - text.ascent() - text.descent()) / 2f
        val symbol = "$glyph\uFE0E" // Text variation, never platform emoji style.
        text.style = Paint.Style.STROKE
        text.strokeWidth = step * .065f
        text.color = if (isWhite) Color.BLACK else 0xfff3e7d7.toInt()
        canvas.drawText(symbol, x + step / 2f, baseline, text)
        text.style = Paint.Style.FILL
        text.color = if (isWhite) Color.WHITE else Color.BLACK
        canvas.drawText(symbol, x + step / 2f, baseline, text)
    }

    private fun arrow(
        canvas: Canvas, move: BoardGuidanceDrawing.Move, side: BoardGuidanceDrawing.Orientation,
        left: Float, top: Float, step: Float, warning: Boolean,
    ) {
        val from = BoardGuidanceDrawing.cell(move.from, side)
        val to = BoardGuidanceDrawing.cell(move.to, side)
        val x1 = left + (from.column + .5f) * step
        val y1 = top + (from.row + .5f) * step
        val x2 = left + (to.column + .5f) * step
        val y2 = top + (to.row + .5f) * step
        val length = hypot(x2 - x1, y2 - y1)
        if (length < 1f) return
        val ux = (x2 - x1) / length
        val uy = (y2 - y1) / length
        val headLength = step * .37f
        val width = step * .20f
        val color = if (warning) warningColor else recommendedColor
        val endX = x2 - ux * headLength
        val endY = y2 - uy * headLength

        route.reset()
        route.moveTo(x1, y1)
        route.lineTo(endX, endY)
        head.reset()
        head.moveTo(x2, y2)
        head.lineTo(endX - uy * width, endY + ux * width)
        head.lineTo(endX + uy * width, endY - ux * width)
        head.close()

        fill.strokeCap = Paint.Cap.ROUND
        fill.strokeJoin = Paint.Join.ROUND
        fill.style = Paint.Style.STROKE
        fill.pathEffect = if (warning) DashPathEffect(floatArrayOf(step * .32f, step * .30f), 0f) else null
        fill.strokeWidth = step * .22f
        fill.color = Color.WHITE
        canvas.drawPath(route, fill)
        fill.strokeWidth = step * .11f
        fill.color = color
        canvas.drawPath(route, fill)
        fill.pathEffect = null

        fill.color = Color.WHITE
        fill.strokeWidth = step * .12f
        canvas.drawPath(head, fill)
        fill.color = color
        fill.strokeWidth = step * .07f
        fill.style = if (warning) Paint.Style.STROKE else Paint.Style.FILL
        canvas.drawPath(head, fill)
        fill.style = Paint.Style.FILL
    }

    private fun dp(value: Float) = value * resources.displayMetrics.density
}
