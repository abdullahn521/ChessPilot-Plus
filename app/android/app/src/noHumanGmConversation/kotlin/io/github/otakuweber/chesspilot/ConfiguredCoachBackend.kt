package io.github.otakuweber.chesspilot

import android.content.Context

/** Standard builds do not link a language-model runtime or bundle weights. */
internal object ConfiguredCoachBackend {
    @Suppress("UNUSED_PARAMETER")
    fun create(context: Context): EvidenceCoachProvider? = null
}
