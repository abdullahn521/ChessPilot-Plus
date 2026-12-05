package io.github.otakuweber.chesspilot

import android.net.Uri
import android.os.SystemClock
import org.json.JSONObject
import java.net.URL
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean
import javax.net.ssl.HttpsURLConnection

internal object CloudTablebase {
    private val owner = Executors.newSingleThreadExecutor()
    private val running = AtomicBoolean(false)

    fun poll() {
        val session = PilotRuntime.sessionId() ?: return
        if (!running.compareAndSet(false, true)) return
        val job = runCatching { PilotRuntime.commandFor(session, "tablebase_take")?.optJSONObject("job") }.getOrNull()
        if (job == null) {
            running.set(false)
            return
        }
        owner.execute {
            var status = 0
            var result: JSONObject? = null
            try {
                val url = Uri.parse("https://tablebase.lichess.ovh/standard").buildUpon()
                    .appendQueryParameter("fen", job.getString("fen")).build()
                val connection = URL(url.toString()).openConnection() as HttpsURLConnection
                try {
                    val deadline = SystemClock.elapsedRealtime() + 1_900
                    connection.connectTimeout = 1_200
                    connection.readTimeout = 1_200
                    connection.instanceFollowRedirects = false
                    connection.setRequestProperty("Accept", "application/json")
                    connection.setRequestProperty("User-Agent", "PlyNova/2.0")
                    status = connection.responseCode
                    if (status == 200) {
                        connection.inputStream.use { stream ->
                            val output = java.io.ByteArrayOutputStream()
                            val buffer = ByteArray(4096)
                            var completed = false
                            while (output.size() <= 65_536) {
                                if (SystemClock.elapsedRealtime() >= deadline) break
                                val count = stream.read(buffer)
                                if (count < 0) {
                                    completed = true
                                    break
                                }
                                output.write(buffer, 0, count)
                            }
                            if (completed && output.size() <= 65_536 && SystemClock.elapsedRealtime() < deadline) {
                                result = JSONObject(output.toString(Charsets.UTF_8.name()))
                            }
                        }
                    }
                } finally {
                    connection.disconnect()
                }
            } catch (_: Exception) {
                // Independent local search is the fallback for network and format failures.
            } finally {
                runCatching {
                    PilotRuntime.commandFor(session, "tablebase_complete", JSONObject().put("token", job.getLong("token"))
                        .put("status", status).put("response", result))
                }
                running.set(false)
            }
        }
    }
}
