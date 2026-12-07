package io.github.otakuweber.chesspilot

import android.content.Context
import android.net.Uri
import java.io.File
import java.security.MessageDigest

/** User-chosen privately obtained ONNX file, never included in an APK. */
internal object HumanGmFiles {
    const val coachName = "gemma3-1b-it-int4.litertlm"
    const val coachSize = 584_417_280L
    fun directory(context: Context) = File(context.noBackupFilesDir, "human-gm-models")
    private data class Asset(val filename: String, val length: Long, val digest: String)
    private val accepted = listOf(
        Asset("maia3-23m.history.fp32.onnx", 92_179_551, "6ca0f6c8753f75848b42723d8481cfcebb58a13278524cc0a1034a2c61777a21"),
        Asset("maia3-5m.history.fp32.onnx", 21_344_594, "1dcb18be81f72abbdbfdcb6bfe614ee024e7255e28cead561e74734d19f092bf"),
    )

    @Synchronized fun import(context: Context, uri: Uri, gemma: Boolean = false): String {
        val assets = if (gemma) {
            check(BuildConfig.HUMAN_GM_LOCAL_COACH && BuildConfig.HUMAN_GM_GEMMA_SHA.length == 64)
            listOf(Asset(coachName, coachSize, BuildConfig.HUMAN_GM_GEMMA_SHA))
        } else accepted
        val limit = assets.maxOf { it.length }
        require(uri.scheme == "content") { "Select a file using the Android document picker." }
        val dir = directory(context)
        check(dir.isDirectory || dir.mkdirs()) { "Cannot create private model directory" }
        val draft = File.createTempFile("model-", ".pending", dir)
        try {
            val digest = MessageDigest.getInstance("SHA-256")
            var total = 0L
            val source = context.contentResolver.openInputStream(uri) ?: error("Cannot read selected file")
            source.use { input ->
                draft.outputStream().use { out ->
                    val buffer = ByteArray(64 * 1024)
                    while (true) {
                        val count = input.read(buffer)
                        if (count < 0) break
                        total += count
                        require(total <= limit) { "Selected model exceeds the supported size" }
                        digest.update(buffer, 0, count)
                        out.write(buffer, 0, count)
                    }
                    out.fd.sync()
                }
            }
            val sha = digest.digest().joinToString("") { "%02x".format(it.toInt() and 0xFF) }
            val asset = assets.firstOrNull { it.length == total && it.digest == sha }
                ?: error("The selected file does not match the trusted model digest and size")
            // Android/Linux rename is atomic within the private directory.
            android.system.Os.rename(draft.absolutePath, File(dir, asset.filename).absolutePath)
            return asset.filename
        } finally { draft.delete() }
    }
}
