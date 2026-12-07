package io.github.otakuweber.chesspilot

import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.os.Handler
import android.os.Looper
import android.view.View
import android.widget.Button
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Switch
import org.json.JSONArray
import org.json.JSONObject
import java.util.concurrent.Executors

/** Preview only. Questions are read-only and are bound to a confirmed capture. */
internal class LiveCoachPane(
    private val context: Context,
    private val request: (JSONObject) -> JSONObject?,
    private val allowGuidance: Boolean = true,
) {
    private val main = Handler(Looper.getMainLooper())
    private val preferences = CoachGuidancePreferences(context)
    private val worker = Executors.newSingleThreadExecutor { job ->
        Thread(job, "PlyNova Coach panel").apply { isDaemon = true }
    }
    private data class Query(
        val id: String, val position: String, val authority: String, val version: Long, val args: JSONObject,
        val announce: Boolean, val forceSpeak: Boolean,
    )
    private var inFlight: Query? = null
    private var pending: Query? = null
    private var version = 0L
    private data class Guidance(val fen: String, val orientation: String, val best: String?, val warning: String?)
    private var reported: Guidance? = null
    private var spokenPosition: String? = null
    private var manualQuestion = false
    private var closed = false
    private var snapshot = JSONObject()
    private var topic = "overview"
    private var candidate: String? = null
    private var candidates = JSONArray()
    private var currentPosition: String? = null
    private var completedRequest: String? = null
    private var voice: HumanGmVoice? = null
    private var spoken: String? = null
    private var grading = false
    private var queued = false
    private var showing = true
    private val refresh = Runnable {
        queued = false
        if (showing) answer()
    }
    private val body = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }
    val view = ScrollView(context).apply {
        isFillViewport = true
        addView(body, android.widget.FrameLayout.LayoutParams(-1, -2))
    }
    private val move = label(true)
    private val status = label(false)
    private val detail = label(false)
    private val bestCard = MoveCard("Best move", 0xFF8DBAFF.toInt())
    private val warningCard = MoveCard("Move to avoid", 0xFFFFAE78.toInt())
    private val diagram = BoardGuidanceView(context)
    private val settings = LinearLayout(context).apply {
        orientation = LinearLayout.VERTICAL
        visibility = View.GONE
    }
    private val questions = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }
    private val tools = LinearLayout(context).apply {
        orientation = LinearLayout.VERTICAL
        visibility = View.GONE
    }
    private val toolsToggle = action("Coach tools ▾") {
        val open = tools.visibility != View.VISIBLE
        tools.visibility = if (open) View.VISIBLE else View.GONE
        toolsToggleLabel(open)
    }

    private fun toolsToggleLabel(open: Boolean) {
        toolsToggle.text = if (open) "Coach tools ▴" else "Coach tools ▾"
    }
    private val alternate = action("Next legal move") { advanceCandidate() }
    private val grade = action("Grade this move") { answer(startGrade = true) }
    private val optional = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }

    init {
        body.addView(bestCard.view)
        body.addView(warningCard.view)
        body.addView(move)
        body.addView(status)
        body.addView(detail)
        questions.addView(action("What’s happening?") { ask("overview") })
        questions.addView(action("Show tactics") { ask("threats") })
        questions.addView(action("Why this move?") { ask("why") })
        questions.addView(action("Check another move") { ask("candidate") })
        questions.addView(action("Read this aloud") { answer(forceSpeak = true) })
        questions.addView(action("Stop voice") { voice?.interrupt() })
        questions.addView(action("Coach settings") {
            settings.visibility = if (settings.visibility == View.VISIBLE) View.GONE else View.VISIBLE
        })
        settings.addView(toggle("Best-move arrow", preferences.bestArrow) {
            preferences.bestArrow = it
            renderGuidance(reported)
        })
        settings.addView(toggle("Blunder-warning arrow", preferences.warningArrow) {
            preferences.warningArrow = it
            renderGuidance(reported)
        })
        settings.addView(toggle("Automatic commentary", preferences.commentary) {
            preferences.commentary = it
            updateCommentaryVisibility()
        })
        settings.addView(toggle("Guided coach questions", preferences.conversation) {
            preferences.conversation = it
            updateQuestionVisibility(requestKey(snapshot) != null)
        })
        settings.addView(toggle("Speak automatic commentary", preferences.voice) {
            preferences.voice = it
            if (!it) voice?.interrupt()
        })
        optional.addView(alternate)
        optional.addView(grade)
        optional.visibility = View.GONE
        tools.addView(optional)
        tools.addView(questions)
        tools.addView(settings)
        body.addView(toolsToggle)
        body.addView(tools)
        diagram.visibility = View.GONE
        if (allowGuidance) body.addView(diagram, LinearLayout.LayoutParams(-1, -2))
        updateQuestionVisibility(false)
    }

    private fun updateQuestionVisibility(verified: Boolean) {
        toolsToggle.visibility = if (verified) View.VISIBLE else View.GONE
        questions.visibility = if (verified) View.VISIBLE else View.GONE
        for (index in 0..3) {
            questions.getChildAt(index).visibility =
                if (preferences.conversation) View.VISIBLE else View.GONE
        }
        if (!verified) {
            tools.visibility = View.GONE
            toolsToggleLabel(false)
        }
        if (!preferences.conversation) optional.visibility = View.GONE
    }

    private fun dp(size: Int) = (size * context.resources.displayMetrics.density).toInt()

    private inner class MoveCard(title: String, accent: Int) {
        val view = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(12), dp(8), dp(12), dp(8))
            background = GradientDrawable().apply {
                setColor(0xFF1C1823.toInt())
                cornerRadius = dp(12).toFloat()
                setStroke(dp(1), 0xFF3C3249.toInt())
            }
            layoutParams = LinearLayout.LayoutParams(-1, -2).apply { bottomMargin = dp(6) }
            visibility = View.GONE
        }
        private val moveLine = label(true).apply { textSize = 17f }
        private val squares = label(true).apply { setTextColor(accent) }
        private val explanation = label(false)
        init {
            view.addView(label(true).apply {
                text = title
                textSize = 12f
                setTextColor(accent)
            })
            view.addView(moveLine)
            view.addView(squares)
            view.addView(explanation)
        }

        fun show(move: LiveCoachCardMove?, reason: String?) {
            moveLine.text = move?.let { "${it.icon}  ${it.piece}" }.orEmpty()
            squares.text = move?.let { "${it.from} → ${it.to}" }.orEmpty()
            squares.contentDescription = move?.let { "From ${it.from} to ${it.to}" }
            explanation.text = reason.orEmpty()
            explanation.visibility = if (reason == null) View.GONE else View.VISIBLE
            view.visibility = if (move == null) View.GONE else View.VISIBLE
        }
    }

    private fun clearCards() {
        bestCard.show(null, null)
        warningCard.show(null, null)
    }

    private fun label(bold: Boolean) = TextView(context).apply {
        textSize = if (bold) 15f else 13f
        setTextColor(if (bold) Color.WHITE else 0xFFE4DFF0.toInt())
        if (bold) setTypeface(null, Typeface.BOLD)
        val padding = (4 * resources.displayMetrics.density).toInt()
        setPadding(0, padding, 0, padding)
    }

    private fun action(text: String, click: () -> Unit) = Button(context).apply {
        this.text = text
        textSize = 12f
        isAllCaps = false
        minHeight = dp(48)
        background = RippleDrawable(ColorStateList.valueOf(0x446E59A3), GradientDrawable().apply {
            setColor(0xFF252031.toInt())
            cornerRadius = dp(10).toFloat()
            setStroke(dp(1), 0xFF514364.toInt())
        }, null)
        layoutParams = LinearLayout.LayoutParams(-1, -2).apply { bottomMargin = dp(5) }
        setTextColor(0xFFE4DFF0.toInt())
        setOnClickListener { click() }
    }

    private fun updateCommentaryVisibility() {
        status.visibility = if ((preferences.commentary || manualQuestion) && status.text.isNotBlank())
            View.VISIBLE else View.GONE
    }

    private fun toggle(label: String, selected: Boolean, changed: (Boolean) -> Unit) =
        Switch(context).apply {
            text = label
            setTextColor(0xFFE4DFF0.toInt())
            isChecked = selected
            setOnCheckedChangeListener { _, value -> changed(value) }
        }

    private fun ask(topic: String) {
        version++
        manualQuestion = true
        this.topic = topic
        grading = false
        clearDiagram()
        reported = null
        candidate = null
        candidates = JSONArray()
        answer()
    }

    private fun advanceCandidate() {
        if (candidates.length() == 0) return
        val current = (0 until candidates.length()).firstOrNull {
            candidates.optJSONObject(it)?.optString("uci") == candidate
        } ?: -1
        version++
        manualQuestion = true
        grading = false
        clearDiagram()
        reported = null
        candidate = candidates.optJSONObject((current + 1) % candidates.length())?.optString("uci")
        answer()
    }

    private fun requestKey(state: JSONObject): String? {
        val identity = state.optJSONObject("capture_identity") ?: return null
        if (state.isNull("live_coach_scope") || state.isNull("confirmed_fen")) return null
        return "${identity.optLong("epoch")}:${identity.optLong("revision")}:" +
            "${state.optLong("live_coach_scope")}:${state.optLong("generation")}:${state.optString("orientation")}:${state.optString("confirmed_fen")}"
    }

    private fun authority(state: JSONObject): String {
        val search = state.optJSONObject("search_identity")
        return "${search?.optLong("sequence")}:${search?.optString("phase")}:${state.optBoolean("auto_mode")}"
    }

    fun update(state: JSONObject) {
        if (closed || !showing) return
        if (authority(snapshot) != authority(state)) {
            reported = null
            clearDiagram()
        }
        snapshot = state
        val key = requestKey(state)
        if (currentPosition != key) {
            currentPosition = key
            if (grading || inFlight?.args?.optBoolean("start_grade") == true) cancelGrade()
            version++
            pending = null
            manualQuestion = false
            topic = "overview"
            reported = null
            clearDiagram()
            spokenPosition = null
            spoken = null
            voice?.setContext(key)
            candidates = JSONArray()
            candidate = null
            completedRequest = null
            optional.visibility = View.GONE
            move.text = if (key == null) "Coach unavailable" else "Updating confirmed position…"
            status.text = ""
            detail.text = ""
        }
        if (key == null) {
            move.text = "Coach unavailable"
            status.visibility = View.VISIBLE
            status.text = if (state.optBoolean("auto_mode"))
                "Auto is waiting for the board to be verified."
            else "Open a verified practice board and confirm its position."
            updateQuestionVisibility(false)
            main.removeCallbacks(refresh)
            queued = false
        } else {
            updateQuestionVisibility(true)
            if (!queued) {
                queued = true
                main.postDelayed(refresh, 120)
            }
        }
    }

    private fun answer(startGrade: Boolean = false, forceSpeak: Boolean = false) {
        if (closed || !showing) return
        val state = snapshot
        val key = requestKey(state) ?: return
        val search = state.optJSONObject("search_identity")
        val analysis = state.optJSONObject("analysis")
        val id = "$key:${search?.optLong("sequence")}:${search?.optString("phase")}:" +
            "${analysis?.optInt("depth")}:${analysis?.optString("best_move")}:" +
            "${state.optBoolean("auto_mode")}:${state.optBoolean("busy")}:$topic:$candidate"
        if (completedRequest == id && !startGrade && !grading && !forceSpeak) return
        val identity = state.optJSONObject("capture_identity") ?: return
        val args = JSONObject().put("epoch", identity.optLong("epoch"))
            .put("revision", identity.optLong("revision"))
            .put("scope", state.optLong("live_coach_scope"))
            .put("generation", state.optLong("generation"))
            .put("fen", state.optString("confirmed_fen"))
            .put("topic", topic).put("candidate", candidate).put("start_grade", startGrade)
        val query = Query(id, key, authority(state), version, args, preferences.voice, forceSpeak)
        if (inFlight != null) {
            val queued = pending
            if (queued == null || !queued.args.optBoolean("start_grade") || startGrade || queued.version != version) {
                if (inFlight?.id != id || inFlight?.version != version || startGrade || forceSpeak) pending = query
            }
            return
        }
        fetch(query)
    }

    private fun fetch(query: Query) {
        inFlight = query
        worker.execute {
            val response = runCatching { request(query.args) }.getOrNull()
            main.post {
                inFlight = null
                if (closed) return@post
                if (showing && query.version == version && requestKey(snapshot) == query.position && authority(snapshot) == query.authority) {
                    render(query, response)
                }
                val next = pending
                pending = null
                if (showing && next != null && next.version == version && requestKey(snapshot) == next.position && authority(snapshot) == next.authority) fetch(next)
            }
        }
    }

    private fun render(query: Query, response: JSONObject?) {
        if (response == null) {
            clearDiagram()
            move.text = "Waiting for the confirmed board"
            status.text = ""
            detail.text = ""
            optional.visibility = View.GONE
            reported = null
            spoken = null
            voice?.interrupt()
            grading = false
            return
        }
        completedRequest = query.id
        val assessment = response.optJSONObject("grade")
        grading = assessment?.optString("phase") == "pending"
        grade.visibility = if (response.optBoolean("can_grade")) View.VISIBLE else View.GONE
        grade.isEnabled = !grading
        val pick = response.optJSONObject("pick")
        val guidance = response.optJSONObject("guidance")
        val orientation = snapshot.value("orientation")
        val fen = verifiedLiveCoachGuidanceFen(
            query.args.value("fen"), orientation, guidance?.value("fen"), guidance?.value("orientation"),
        )
        val warningData = listOfNotNull(assessment, response.optJSONObject("warning")).firstOrNull {
            it.value("phase") == "done" && it.value("quality") == "Blunder" &&
                it.value("uci") == guidance?.value("warning")
        }
        val bestMove = verifiedLiveCoachCardMove(fen, guidance?.value("best"), pick?.value("uci"))
        val warningMove = verifiedLiveCoachCardMove(fen, guidance?.value("warning"), warningData?.value("uci"))
        bestCard.show(bestMove, pick?.value("reason") ?: pick?.value("note"))
        warningCard.show(warningMove, warningData?.value("reason") ?: warningData?.value("text"))
        move.text = when {
            bestMove != null -> ""
            pick != null -> "Stockfish is still comparing moves."
            else -> "No verified Stockfish recommendation yet."
        }
        move.visibility = if (bestMove == null) View.VISIBLE else View.GONE
        val confirmed = response.optJSONObject("confirmed_move")?.value("san")
        val activity = response.value("engine_activity")
        val positionNote = response.value("message")
        val threat = response.value("opponent_threat")
        val feedback = response.value("latest_move_feedback")
        val explanation = listOfNotNull(
            threat?.let { "Opponent threat: $it" },
            positionNote,
            feedback ?: confirmed?.let { "Last confirmed move: $it." },
            activity,
            assessment?.value("text")?.takeIf { warningMove == null },
        ).distinct().joinToString("\n")
        status.text = explanation
        updateCommentaryVisibility()
        reported = if (fen != null && orientation != null) Guidance(
            fen, orientation,
            guidance?.value("best")?.takeIf { bestMove != null },
            guidance?.value("warning")?.takeIf { warningMove != null },
        ) else null
        spoken = listOfNotNull(bestMove?.let { "Stockfish recommends ${it.piece} from ${it.from} to ${it.to}." }, warningMove?.let { "Avoid moving ${it.piece} from ${it.from} to ${it.to}." }, explanation).joinToString(" ")
        val line = pick?.optJSONArray("line")
        val continuation = line?.let { (0 until it.length()).joinToString(", then ") { i -> it.optString(i) } }.orEmpty()
        detail.text = buildString {
            if (topic == "why" && pick != null) {
                append(pick.optString("note"))
                append("\n")
            }
            if (topic == "why" && continuation.isNotBlank()) append("Analysed line: $continuation\n")
            if (bestMove != null || warningMove != null) append("Stockfish advice · not a played move")
        }
        renderGuidance(reported)
        candidates = response.optJSONArray("legal") ?: JSONArray()
        optional.visibility = if (preferences.conversation && topic == "candidate" && candidates.length() > 0) View.VISIBLE else View.GONE
        alternate.text = if (candidate == null) "Check first legal move" else "Check next legal move"
        if (query.forceSpeak || (query.announce && preferences.voice
                    && spokenPosition != query.position && topic == "overview")) {
            speak(query.position)
        }
    }

    private fun JSONObject.value(name: String): String? = optString(name)
        .takeUnless { it.isBlank() || it == "null" }

    private fun renderGuidance(data: Guidance?) {
        val best = data?.best.takeIf { preferences.bestArrow }
        val warning = data?.warning.takeIf { preferences.warningArrow }
        if (!allowGuidance || data == null || (best == null && warning == null)) {
            diagram.clear()
            diagram.visibility = View.GONE
        } else {
            diagram.visibility = if (diagram.render(data.fen, data.orientation, best, warning)) View.VISIBLE else View.GONE
        }
        detail.visibility = if (detail.text.isNotBlank()) View.VISIBLE else View.GONE
    }

    private fun speak(key: String) {
        val text = spoken ?: return
        if (currentPosition != key) return
        val local = voice ?: HumanGmVoice(context).also { voice = it }
        local.setContext(key)
        local.setMuted(false)
        spokenPosition = key
        if (local.speak(key, text) == HumanGmVoice.SpeechResult.UNAVAILABLE) {
            detail.text = "No local speaking voice is available."
        }
    }

    fun setShowing(enabled: Boolean) {
        if (showing == enabled) return
        showing = enabled
        if (!enabled) {
            version++
            pending = null
            reported = null
            clearDiagram()
            completedRequest = null
            currentPosition = null
            spoken = null
            spokenPosition = null
            voice?.setContext(null)
            if (grading || inFlight?.args?.optBoolean("start_grade") == true) cancelGrade()
            main.removeCallbacks(refresh)
            queued = false
        }
    }

    /** Called synchronously before dispatch or when the approved window is revoked.
     * Only clears local UI state here: speech shutdown and engine cancellation
     * must not enter the touch dispatch's critical path. */
    fun invalidateImmediately() {
        if (closed) return
        version++
        snapshot = JSONObject()
        currentPosition = null
        topic = "overview"
        manualQuestion = false
        pending = null
        completedRequest = null
        spoken = null
        spokenPosition = null
        reported = null
        clearDiagram()
        move.text = "Waiting for a verified position"
        status.text = ""
        status.visibility = View.GONE
        detail.text = ""
        detail.visibility = View.GONE
        optional.visibility = View.GONE
        updateQuestionVisibility(false)
        main.removeCallbacks(refresh)
        queued = false
        val revoked = version
        main.post { if (!closed && version == revoked) voice?.setContext(null) }
        if (grading || inFlight?.args?.optBoolean("start_grade") == true) cancelGrade()
    }

    private fun clearDiagram() {
        clearCards()
        move.visibility = View.VISIBLE
        move.text = "Updating confirmed analysis…"
        status.text = ""
        detail.text = ""
        diagram.clear()
        diagram.visibility = View.GONE
    }

    private fun cancelGrade() {
        grading = false
        if (!worker.isShutdown) worker.execute {
            runCatching { request(JSONObject().put("cancel_grade", true)) }
        }
    }

    fun close() {
        if (grading || inFlight?.args?.optBoolean("start_grade") == true) cancelGrade()
        closed = true
        version++
        pending = null
        reported = null
        clearDiagram()
        worker.shutdown()
        voice?.close()
        voice = null
        spoken = null
        main.removeCallbacks(refresh)
        snapshot = JSONObject()
    }
}
