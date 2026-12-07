package io.github.otakuweber.chesspilot

import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Color
import android.graphics.Typeface
import android.text.TextUtils
import android.view.Gravity
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.Switch
import android.widget.TextView
import org.json.JSONObject
import java.util.Locale
import kotlin.math.roundToInt

internal class OverlayIntelligence(
    private val context: Context, private val compact: Boolean, close: () -> Unit, minimise: () -> Unit,
    coachRequest: ((JSONObject) -> JSONObject?)? = null,
    coachInitiallyEnabled: Boolean = false,
    onCoachEnabledChange: (Boolean) -> Unit = {},
) {
    val view = LinearLayout(context).apply {
        orientation = LinearLayout.VERTICAL
        setPadding(px(8), px(3), px(8), px(2))
    }
    private var page = 0
    private val coach = coachRequest?.let { LiveCoachPane(context, it) }
    private var showingCoach = coach != null
    private var coachEnabled = coachInitiallyEnabled
    private val coachSwitch = coach?.let {
        Switch(context).apply {
            text = "Live Coach"
            textSize = 12f
            setTextColor(Color.WHITE)
            setTypeface(null, Typeface.BOLD)
            thumbTintList = ColorStateList(
                arrayOf(intArrayOf(android.R.attr.state_checked), intArrayOf()),
                intArrayOf(0xFFE4D7FF.toInt(), 0xFFB6ACC5.toInt()),
            )
            trackTintList = ColorStateList(
                arrayOf(intArrayOf(android.R.attr.state_checked), intArrayOf()),
                intArrayOf(0xFF8763C7.toInt(), 0xFF463D52.toInt()),
            )
            isSingleLine = true
            minHeight = px(48)
            isChecked = coachEnabled
            setOnCheckedChangeListener { _, checked ->
                coachEnabled = checked
                onCoachEnabledChange(checked)
                update(snapshot)
            }
        }
    }
    private val coachOff = line(11f, 0xFFE4DFF0.toInt()).apply {
        text = "Coach is off"
        visibility = android.view.View.GONE
    }
    private var metricsAdvance: TextView? = null
    private val enhancedStats = coachRequest != null
    private val stats = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }
    private val scrollStats = if (enhancedStats && !compact) {
        ScrollView(context).apply { addView(stats, android.widget.FrameLayout.LayoutParams(-1, -2)) }
    } else null
    private var snapshot = JSONObject()
    private val identity = line(10f, 0xFFC7B6F8.toInt())
    private val title = line(13f, Color.WHITE).apply {
        text = "PlyNova Intelligence"
        setTypeface(null, Typeface.BOLD)
    }
    private val details = List(if (compact) 3 else if (enhancedStats) 15 else 9) { line(11f, 0xFFE4DFF0.toInt()) }

    init {
        val toolbar = LinearLayout(context).apply { gravity = Gravity.CENTER_VERTICAL }
        title.setOnLongClickListener { minimise(); true }
        toolbar.addView(title, LinearLayout.LayoutParams(0, -2, 1f))
        coachSwitch?.let { toolbar.addView(it, LinearLayout.LayoutParams(0, -2, 1f)) }
        if (coach != null) {
            toolbar.addView(action("◈", "Switch between Coach and engine statistics") {
                showingCoach = !showingCoach
                update(snapshot)
            })
        }
        if (compact) {
            metricsAdvance = action("›", "Next intelligence page") {
                page = (page + 1) % (if (enhancedStats) 5 else 3)
                update(snapshot)
            }.also { toolbar.addView(it) }
        }
        toolbar.addView(action("×", "Close PlyNova Intelligence", close))
        view.addView(toolbar)
        view.addView(identity)
        for (detail in details) stats.addView(detail)
        if (scrollStats != null) view.addView(scrollStats, LinearLayout.LayoutParams(-1, 0, 1f))
        else view.addView(stats)
        if (coach != null) view.addView(coachOff)
        coach?.let { view.addView(it.view, LinearLayout.LayoutParams(-1, 0, 1f)) }
    }

    private fun px(dp: Int) = (context.resources.displayMetrics.density * dp).roundToInt()
    private fun line(size: Float, ink: Int) = TextView(context).apply {
        textSize = size
        setTextColor(ink)
        isSingleLine = true
        ellipsize = TextUtils.TruncateAt.END
        includeFontPadding = false
        setPadding(0, px(2), 0, 0)
    }

    private fun action(label: String, description: String, invoke: () -> Unit) = TextView(context).apply {
        text = label
        textSize = 22f
        setTextColor(0xFFD4C3FF.toInt())
        gravity = Gravity.CENTER
        contentDescription = description
        layoutParams = LinearLayout.LayoutParams(px(48), px(48))
        setOnClickListener { invoke() }
    }

    fun update(next: JSONObject) {
        snapshot = next
        fun visibility(show: Boolean) = if (show) android.view.View.VISIBLE else android.view.View.GONE
        val active = showingCoach && coachEnabled
        coach?.setShowing(active)
        coach?.view?.visibility = visibility(active)
        coachSwitch?.visibility = visibility(showingCoach)
        coachOff.visibility = visibility(showingCoach && !coachEnabled)
        title.visibility = visibility(!showingCoach)
        title.text = if (showingCoach) "Live Coach" else if (enhancedStats) "Engine Intelligence" else "PlyNova Intelligence"
        identity.visibility = visibility(!showingCoach)
        metricsAdvance?.visibility = visibility(!showingCoach)
        (scrollStats ?: stats).visibility = visibility(!showingCoach)
        if (showingCoach) {
            if (active) coach?.update(next)
            return
        }
        val search = next.optJSONObject("search_identity")
        val analysis = next.optJSONObject("analysis").takeIf { search != null }
        val metrics = analysis?.optJSONObject("metrics")
        val evaluation = analysis?.optJSONObject("score")?.let {
            if (it.optString("kind") == "mate") "M" + it.optInt("value")
            else String.format(Locale.ROOT, "%+.2f", it.optInt("value") / 100.0)
        } ?: "—"
        val pv = metrics?.optJSONArray("pv")
        val variation = pv?.let { (0 until minOf(it.length(), 5)).joinToString(" ") { index -> it.optString(index) } }
        val profile = next.optJSONObject("search")?.field("profile")?.replaceFirstChar { it.uppercase() }
        val phase = when {
            next.optBoolean("ponder_active") -> "Pondering"
            search?.optBoolean("live") == true -> "Live search"
            search?.field("phase") == "interrupted" -> "Interrupted search"
            search?.field("phase") == "completed" -> "Last completed search"
            else -> "Waiting for search"
        }
        val engine = next.field("engine_name") ?: "Engine unavailable"
        identity.setLine(listOfNotNull(engine, profile, phase).joinToString(" · "))
        val recognition = when (next.field("recognition_stage")) {
            "capture_unavailable" -> "Screen sharing unavailable"
            "capture_initialising" -> "Loading board detector"
            "scanning" -> "Checking fresh board frames"
            "confirmed" -> "Board position confirmed"
            else -> next.field("recognition_status") ?: "Board unconfirmed"
        }
        val endgame = when (next.optJSONObject("tablebase")?.field("status")) {
            "verified" -> "Syzygy · advisory"
            "cached" -> "Syzygy · cached"
            "pending" -> "Checking Syzygy"
            "unavailable" -> "Local · Syzygy unavailable"
            else -> "Local engine"
        }
        val predicted = analysis?.field("ponder_move") ?: "—"
        val recent = moves(next).joinToString(" ").ifBlank { "—" }
        val elapsed = metrics?.field("elapsed_ms")?.let { "$it ms" } ?: "—"
        val depth = analysis?.field("depth") ?: "—"
        val selective = metrics?.field("selective_depth") ?: "—"
        val nps = metrics?.field("nps") ?: "—"
        val nodes = metrics?.field("nodes") ?: "—"
        val reason = metrics?.field("reason") ?: "—"
        val line = variation?.ifBlank { "—" } ?: "—"
        val original = listOf(
            "Eval $evaluation   ·   Depth $depth/$selective",
            "Time $elapsed   ·   NPS $nps",
            "Nodes $nodes",
            "PV $line",
            "Reply $predicted",
            "Moves $recent",
            "Reason $reason",
            recognition,
            endgame,
        )
        val timing = next.optJSONObject("timing").takeIf {
            it?.optLong("generation", -1) == next.optLong("generation", -2)
        }
        val measured = listOfNotNull(
            timing?.field("recognition_ms")?.let { "Recognition $it ms" },
            timing?.field("validation_ms")?.let { "Validation $it ms" },
            timing?.field("confirmed_ms")?.let { "Confirmed $it ms" },
        ).joinToString(" · ").ifBlank { "Pipeline timing not recorded" }
        val value = if (!enhancedStats) original else original + listOf(
            next.field("engine_network_name")?.let { "UCI network $it" } ?: "Network not reported",
            next.field("engine_variant") ?: "Engine variant not reported",
            metrics?.field("engine_time_ms")?.let { "Engine calculation $it ms" } ?: "Calculation time not reported",
            if (next.optBoolean("ponder_active")) "Pondering a conditional reply"
                else "Ponder hits: ${next.optInt("ponder_hits")} · misses: ${next.optInt("ponder_misses")}",
            measured,
            next.field("startup_ms")?.let { "Engine startup $it ms" } ?: "Startup timing not recorded",
        )
        val start = if (compact) page * details.size else 0
        for ((index, detail) in details.withIndex()) detail.setLine(value[start + index])
    }

    fun invalidateCoach() { coach?.invalidateImmediately() }

    fun closeCoach() { coach?.close() }

    private fun TextView.setLine(value: String) {
        if (text != value) {
            text = value
            contentDescription = value
        }
    }

    companion object {
        private fun JSONObject.field(name: String): String? =
            if (isNull(name)) null else optString(name).ifBlank { null }

        fun moves(state: JSONObject): List<String> {
            val moves = state.optJSONArray("recent_moves") ?: return emptyList()
            return (0 until moves.length()).mapNotNull { index ->
                val move = moves.optJSONObject(index) ?: return@mapNotNull null
                val san = move.field("san") ?: move.field("uci") ?: return@mapNotNull null
                val number = move.field("number")
                if (number == null) san else number + if (move.field("side") == "b") "...$san" else ".$san"
            }
        }
    }
}
