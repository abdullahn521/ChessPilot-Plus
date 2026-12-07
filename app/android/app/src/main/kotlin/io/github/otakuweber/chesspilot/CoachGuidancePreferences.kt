package io.github.otakuweber.chesspilot

import android.content.Context

/** Presentation preferences only. Does not enable capture, moves or analysis. */
internal class CoachGuidancePreferences(context: Context) {
    private val data = context.getSharedPreferences("coach_guidance", Context.MODE_PRIVATE)
    // Migrate the old single switch without overriding either new choice.
    private fun legacyArrows() = data.getBoolean("arrows", true)
    var bestArrow: Boolean
        get() = data.getBoolean("best_arrow", legacyArrows())
        set(value) { data.edit().putBoolean("best_arrow", value).apply() }
    var warningArrow: Boolean
        get() = data.getBoolean("warning_arrow", legacyArrows())
        set(value) { data.edit().putBoolean("warning_arrow", value).apply() }
    var arrows: Boolean
        get() = bestArrow && warningArrow
        set(value) { data.edit().putBoolean("best_arrow", value).putBoolean("warning_arrow", value).apply() }
    var conversation: Boolean
        get() = data.getBoolean("conversation", true)
        set(value) { data.edit().putBoolean("conversation", value).apply() }
    var humanGmSelected: Boolean
        get() = data.getBoolean("select_human_gm", false)
        set(value) { data.edit().putBoolean("select_human_gm", value).apply() }
    var commentary: Boolean
        get() = data.getBoolean("commentary", true)
        set(value) { data.edit().putBoolean("commentary", value).apply() }
    var voice: Boolean
        get() = data.getBoolean("voice", false)
        set(value) { data.edit().putBoolean("voice", value).apply() }
}
