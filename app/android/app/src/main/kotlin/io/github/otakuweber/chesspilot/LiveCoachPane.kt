package io.github.otakuweber.chesspilot

import android.content.Context
import android.graphics.Color
import android.graphics.Typeface
import android.os.Handler
import android.os.Looper
import android.view.View
import android.widget.Button
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import org.json.JSONArray
import org.json.JSONObject

/** Preview only. Questions are read-only and are bound to a confirmed capture. */
internal class LiveCoachPane(
    private val context: Context,
    private val request: (JSONObject) -> JSONObject?,
) {
    private val main = Handler(Looper.getMainLooper())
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
    private val questions = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }
    private val alternate = action("Next legal move") { advanceCandidate() }
    private val grade = action("Grade this move") { answer(startGrade = true) }
    private val optional = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }

    init {
        body.addView(move)
        body.addView(status)
        body.addView(detail)
        questions.addView(action("What’s happening?") { ask("overview") })
        questions.addView(action("Show tactics") { ask("threats") })
        questions.addView(action("Why this move?") { ask("why") })
        questions.addView(action("Check another move") { ask("candidate") })
        questions.addView(action("Read this aloud") {
            // Revalidate the approved target and exact root before speaking.
            completedRequest = null
            answer()
            val key = currentPosition ?: return@action
            val text = spoken ?: return@action
            val local = voice ?: HumanGmVoice(context).also { voice = it }
            local.setContext(key)
            local.setMuted(false)
            val result = local.speak(key, text)
            if (result == HumanGmVoice.SpeechResult.UNAVAILABLE) {
                detail.text = "No local speaking voice is available."
            }
        })
        questions.addView(action("Stop voice") { voice?.interrupt() })
        optional.addView(alternate)
        optional.addView(grade)
        optional.visibility = View.GONE
        body.addView(optional)
        body.addView(questions)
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
        minHeight = (48 * resources.displayMetrics.density).toInt()
        setTextColor(0xFFE4DFF0.toInt())
        setOnClickListener { click() }
    }

    private fun ask(topic: String) {
        this.topic = topic
        grading = false
        candidate = null
        candidates = JSONArray()
        answer()
    }

    private fun advanceCandidate() {
        if (candidates.length() == 0) return
        val current = (0 until candidates.length()).firstOrNull {
            candidates.optJSONObject(it)?.optString("uci") == candidate
        } ?: -1
        grading = false
        candidate = candidates.optJSONObject((current + 1) % candidates.length())?.optString("uci")
        answer()
    }

    private fun requestKey(state: JSONObject): String? {
        val identity = state.optJSONObject("capture_identity") ?: return null
        if (state.isNull("live_coach_scope") || state.isNull("confirmed_fen")) return null
        return "${identity.optLong("epoch")}:${identity.optLong("revision")}:" +
            "${state.optLong("live_coach_scope")}:${state.optLong("generation")}:${state.optString("confirmed_fen")}"
    }

    fun update(state: JSONObject) {
        if (closed || !showing) return
        snapshot = state
        val key = requestKey(state)
        if (currentPosition != key) {
            currentPosition = key
            if (grading) cancelGrade()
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
            status.text = "Open a verified practice board and confirm its position."
            questions.visibility = View.GONE
            main.removeCallbacks(refresh)
            queued = false
        } else {
            questions.visibility = View.VISIBLE
            if (!queued) {
                queued = true
                main.postDelayed(refresh, 120)
            }
        }
    }

    private fun answer(startGrade: Boolean = false) {
        if (closed) return
        val state = snapshot
        val key = requestKey(state) ?: return
        val search = state.optJSONObject("search_identity")
        val analysis = state.optJSONObject("analysis")
        val id = "$key:${search?.optLong("sequence")}:${search?.optString("phase")}:" +
            "${analysis?.optInt("depth")}:${analysis?.optString("best_move")}:" +
            "${state.optBoolean("auto_mode")}:${state.optBoolean("busy")}:$topic:$candidate"
        if (completedRequest == id && !startGrade && !grading) return
        val identity = state.optJSONObject("capture_identity") ?: return
        val args = JSONObject().put("epoch", identity.optLong("epoch"))
            .put("revision", identity.optLong("revision"))
            .put("scope", state.optLong("live_coach_scope"))
            .put("generation", state.optLong("generation"))
            .put("fen", state.optString("confirmed_fen"))
            .put("topic", topic).put("candidate", candidate).put("start_grade", startGrade)
        val response = runCatching { request(args) }.getOrNull()
        if (response == null || requestKey(snapshot) != key) {
            move.text = "Waiting for the confirmed board"
            status.text = ""
            detail.text = ""
            optional.visibility = View.GONE
            spoken = null
            voice?.interrupt()
            return
        }
        completedRequest = id
        val assessment = response.optJSONObject("grade")
        grading = assessment?.optString("phase") == "pending"
        grade.visibility = if (response.optBoolean("can_grade")) View.VISIBLE else View.GONE
        grade.isEnabled = !grading
        val pick = response.optJSONObject("pick")
        move.text = if (pick == null) "No current Stockfish suggestion" else
            "Stockfish suggests: ${pick.optString("text")} (${pick.optString("uci")})"
        val explanation = listOfNotNull(response.optString("message"), assessment?.optString("text")).joinToString("\n")
        status.text = explanation
        spoken = listOfNotNull(pick?.optString("text")?.let { "Stockfish suggests $it." }, explanation).joinToString(" ")
        val line = pick?.optJSONArray("line")
        val continuation = line?.let { (0 until it.length()).joinToString(", then ") { i -> it.optString(i) } }.orEmpty()
        detail.text = buildString {
            if (topic == "why" && pick != null) {
                append(pick.optString("note"))
                append("\n")
            }
            if (topic == "why" && continuation.isNotBlank()) append("Analysed line: $continuation\n")
            append("Last confirmed board · advice only")
        }
        candidates = response.optJSONArray("legal") ?: JSONArray()
        optional.visibility = if (topic == "candidate" && candidates.length() > 0) View.VISIBLE else View.GONE
        alternate.text = if (candidate == null) "Check first legal move" else "Check next legal move"
    }

    fun setShowing(enabled: Boolean) {
        showing = enabled
        if (!enabled) {
            voice?.interrupt()
            if (grading) cancelGrade()
            main.removeCallbacks(refresh)
            queued = false
        }
    }

    private fun cancelGrade() {
        grading = false
        runCatching { request(JSONObject().put("cancel_grade", true)) }
    }

    fun close() {
        if (grading) cancelGrade()
        closed = true
        voice?.close()
        voice = null
        spoken = null
        main.removeCallbacks(refresh)
        snapshot = JSONObject()
    }
}
