package io.github.otakuweber.chesspilot

import android.content.Context

/** Presentation preferences only. Does not enable capture, moves or analysis. */
internal class CoachGuidancePreferences(context: Context) {
    private val data = context.getSharedPreferences("coach_guidance", Context.MODE_PRIVATE)
    var arrows: Boolean
        get() = data.getBoolean("arrows", true)
        set(value) { data.edit().putBoolean("arrows", value).apply() }
    var commentary: Boolean
        get() = data.getBoolean("commentary", true)
        set(value) { data.edit().putBoolean("commentary", value).apply() }
    var voice: Boolean
        get() = data.getBoolean("voice", false)
        set(value) { data.edit().putBoolean("voice", value).apply() }
}
