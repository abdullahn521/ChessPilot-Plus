package io.github.otakuweber.chesspilot

import android.content.Context
import java.io.File

/** Explicitly enabled private test builds only. All loading stays on the provider worker. */
internal object ConfiguredCoachBackend {
    fun create(context: Context): EvidenceCoachProvider? {
        val root = HumanGmFiles.directory(context)
        val candidate = File(root, HumanGmFiles.coachName)
        if (!candidate.isFile || BuildConfig.HUMAN_GM_GEMMA_SHA.isBlank()) return null
        return EvidenceCoachProvider(object : EvidenceCoachProvider.Backend {
            private var local: LiteRtEvidenceCoachBackend? = null
            override fun select(prompt: String, cancelled: () -> Boolean): String {
                val backend = local ?: run {
                    val model = VerifiedCoachModel.verify(root, candidate,
                        BuildConfig.HUMAN_GM_GEMMA_SHA, HumanGmFiles.coachSize, cancelled) ?: return "[]"
                    LiteRtEvidenceCoachBackend(model, File(context.cacheDir, "local-coach")).also { local = it }
                }
                return backend.select(prompt, cancelled)
            }
            override fun lastInference() = local?.lastInference()
            override fun close() { local?.close(); local = null }
        })
    }
}
