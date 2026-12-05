package io.github.otakuweber.chesspilot

import android.content.Intent
import android.view.WindowManager
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.UiDevice
import androidx.test.uiautomator.UiObject2
import androidx.test.uiautomator.Until
import org.json.JSONObject
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File

@RunWith(AndroidJUnit4::class)
class OverlayInteractionTest {
    @Test fun chevronRevealsAndClosesTheRealNativePanel() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val device = UiDevice.getInstance(instrumentation)
        val context = instrumentation.targetContext
        context.getSharedPreferences("phone_controls", 0).edit().clear().commit()
        val output = File(context.getExternalFilesDir(null), "plynova-evidence").apply { mkdirs() }
        var overlay: PhoneOverlay? = null
        val activity = instrumentation.startActivitySync(
            Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        ) as MainActivity
        try {
            label(device, "PlyNova Intelligence", 40_000)
            assertTrue(device.takeScreenshot(File(output, "home.png")))
            for (screen in listOf("Engine", "History", "Settings")) {
                label(device, screen).click()
                device.waitForIdle()
                assertTrue(device.takeScreenshot(File(output, "${screen.lowercase()}.png")))
            }
            label(device, "Home").click()
            instrumentation.runOnMainSync {
                overlay = PhoneOverlay(activity, activity.windowManager, WindowManager.LayoutParams.TYPE_APPLICATION_PANEL,
                    activity.window.decorView.windowToken).apply {
                    update(JSONObject("""
                    {"color":"b","automation_ready":true,"engine_ready":true,"turn_confirmed":true,
                    "board":{"left":0,"top":1100,"size":500},
                    "auto_available":true,"overlay_animations":true,"status":"Ready",
                    "engine_name":"Stockfish 19","search":{"profile":"blitz"},
                    "recent_moves":[{"number":1,"side":"b","san":"e5"}],
                    "search_identity":{"phase":"completed","live":false},
                    "analysis":{"depth":17,"score":{"kind":"cp","value":12},"ponder_move":"b8c6",
                      "metrics":{"selective_depth":22,"elapsed_ms":191,"nodes":4500,"nps":23560,"pv":["g1f3","b8c6"],"reason":"stable"}}}
                    """))
                }
            }
            val expand = By.desc("Expand PlyNova Intelligence")
            assertTrue(device.wait(Until.hasObject(expand), 5_000))
            val button = device.findObject(expand)
            val density = context.resources.displayMetrics.density
            assertTrue(button.visibleBounds.width() >= (48 * density).toInt())
            assertTrue(device.takeScreenshot(File(output, "overlay-closed.png")))
            button.click()
            val close = By.desc("Close PlyNova Intelligence")
            assertTrue(device.wait(Until.hasObject(close), 5_000))
            assertTrue(device.wait(Until.hasObject(By.textContains("Eval")), 5_000))
            assertTrue(device.takeScreenshot(File(output, "overlay-expanded.png")))
            device.findObject(By.desc("Collapse PlyNova Intelligence")).click()
            assertTrue(device.wait(Until.gone(close), 5_000))
            assertTrue(device.hasObject(expand))
            instrumentation.runOnMainSync { overlay?.update(JSONObject()) }
            device.findObject(expand).click()
            assertTrue(device.wait(Until.hasObject(By.desc("Next intelligence page")), 5_000))
            assertTrue(device.takeScreenshot(File(output, "overlay-compact.png")))
            device.findObject(close).click()
            assertTrue(device.wait(Until.gone(close), 5_000))
        } finally {
            instrumentation.runOnMainSync {
                overlay?.close()
                activity.finish()
            }
        }
    }
    private fun label(device: UiDevice, value: String, timeout: Long = 10_000): UiObject2 =
        requireNotNull(device.wait(Until.findObject(By.text(value)), timeout / 2)
            ?: device.wait(Until.findObject(By.descContains(value)), timeout / 2)) {
            "Could not find Android accessibility label: $value"
        }
}
