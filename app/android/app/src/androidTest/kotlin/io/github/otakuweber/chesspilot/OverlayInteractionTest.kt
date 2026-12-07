package io.github.otakuweber.chesspilot

import android.accessibilityservice.AccessibilityServiceInfo
import android.app.Instrumentation
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Rect
import android.os.SystemClock
import android.os.ParcelFileDescriptor
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.WindowManager
import android.view.accessibility.AccessibilityNodeInfo
import androidx.test.platform.app.InstrumentationRegistry
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import kotlin.math.roundToInt

class OverlayInteractionTest {
    @Test fun coachReusesTheExistingFloatingPanelThroughSwitchAndDrag() {
        assumeTrue(BuildConfig.HUMAN_GM_PREVIEW)
        val instrument = InstrumentationRegistry.getInstrumentation()
        val automation = instrument.uiAutomation
        automation.serviceInfo = automation.serviceInfo.apply {
            flags = flags or AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS
        }
        val context = instrument.targetContext
        context.getSharedPreferences("phone_controls", 0).edit().clear().commit()
        val activity = instrument.startActivitySync(
            Intent(context, RecognitionFixtureActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        ) as RecognitionFixtureActivity
        val large = mutableListOf<View>()
        var floating: PhoneOverlay? = null
        val windows = object : WindowManager by activity.windowManager {
            // Kotlin delegation does not forward Java interface default methods.
            override fun getMaximumWindowMetrics(): android.view.WindowMetrics =
                activity.windowManager.maximumWindowMetrics

            override fun addView(view: View, params: ViewGroup.LayoutParams) {
                activity.windowManager.addView(view, params)
                large.add(view)
            }
        }
        fun snapshot(): Rect {
            var result = Rect()
            instrument.runOnMainSync {
                assertEquals("Exactly one Coach/Intelligence window plus controls", 2, large.size)
                val pane = large.last()
                val position = IntArray(2)
                pane.getLocationOnScreen(position)
                result = Rect(position[0], position[1], position[0] + pane.width, position[1] + pane.height)
            }
            return result
        }
        fun dp(n: Int) = (n * context.resources.displayMetrics.density).roundToInt()
        try {
            instrument.runOnMainSync {
                floating = PhoneOverlay(activity, windows, WindowManager.LayoutParams.TYPE_APPLICATION_PANEL,
                    activity.window.decorView.windowToken).apply {
                    update(JSONObject("""{"board":{"left":0,"top":1100,"size":500},"overlay_animations":false}"""))
                }
            }
            tap(instrument, label(instrument, "Expand Live Coach"))
            label(instrument, "Live Coach")
            label(instrument, "Coach is off")
            val initial = snapshot()
            tap(instrument, label(instrument, "Live Coach"))
            label(instrument, "Coach unavailable")
            assertEquals("Turning Coach on must not resize the panel", initial, snapshot())
            tap(instrument, label(instrument, "Live Coach"))
            label(instrument, "Coach is off")
            assertEquals("Turning Coach off must not resize the panel", initial, snapshot())
            tap(instrument, label(instrument, "Live Coach"))
            label(instrument, "Coach unavailable")
            assertEquals(dp(228), initial.width())
            assertEquals(dp(208), initial.height())
            tap(instrument, label(instrument, "Switch between Coach and engine statistics"))
            label(instrument, "Engine Intelligence")
            assertEquals("Engine statistics must not move or resize the window", initial, snapshot())
            tap(instrument, label(instrument, "Switch between Coach and engine statistics"))
            label(instrument, "Live Coach")
            label(instrument, "Coach unavailable")
            assertEquals(initial, snapshot())
            drag(instrument, label(instrument, "Collapse Live Coach"), dp(60))
            instrument.waitForIdleSync()
            val moved = snapshot()
            assertEquals(initial.width(), moved.width())
            assertEquals(initial.height(), moved.height())
            assertTrue("The Coach should follow the moved floating controls", initial.top != moved.top)
            photograph(instrument, "coach-window")
            tap(instrument, label(instrument, "Collapse Live Coach"))
            label(instrument, "Expand Live Coach")
            assertTrue(find(instrument, "Live Coach", false) == null)
        } finally {
            instrument.runOnMainSync { floating?.close(); activity.finish() }
        }
    }

    @Test fun chevronRevealsAndClosesTheRealNativePanel() {
        val instrument = InstrumentationRegistry.getInstrumentation()
        val automation = instrument.uiAutomation
        automation.serviceInfo = automation.serviceInfo.apply {
            flags = flags or AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS
        }
        val context = instrument.targetContext
        context.getSharedPreferences("phone_controls", 0).edit().clear().commit()
        var overlay: PhoneOverlay? = null
        val activity = instrument.startActivitySync(
            Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        ) as MainActivity
        try {
            label(instrument, "Home", timeoutMs = 90_000)
            label(instrument, "PlyNova Intelligence", contains = true, timeoutMs = 10_000)
            for (screen in listOf("Engine", "History", "Settings")) {
                tap(instrument, label(instrument, screen))
                instrument.waitForIdleSync()
                SystemClock.sleep(300)
                photograph(instrument, screen.lowercase())
            }
            tap(instrument, label(instrument, "Home"))
            label(instrument, "PlyNova Intelligence", contains = true)
            instrument.waitForIdleSync()
            SystemClock.sleep(300)
            photograph(instrument, "home")
            instrument.runOnMainSync {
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
                          "metrics":{"selective_depth":22,"elapsed_ms":191,"nodes":4500,"nps":23560,
                          "pv":["g1f3","b8c6"],"reason":"stable"}}}
                    """))
                }
            }
            val target = (48 * context.resources.displayMetrics.density).roundToInt()
            val minimise = label(instrument, "Minimise PlyNova controls")
            assertTrue("Minimise retains a 48dp touch target",
                minimise.width() >= target && minimise.height() >= target)
            tap(instrument, minimise)
            label(instrument, "Expand PlyNova controls")
            assertTrue(find(instrument, "Minimise PlyNova controls", false) == null)
            tap(instrument, label(instrument, "Expand PlyNova controls"))
            label(instrument, "Minimise PlyNova controls")
            val button = label(instrument, "Expand PlyNova Intelligence")
            assertTrue("Chevron touch target was $button at density-scaled target $target",
                button.width() >= target && button.height() >= target)
            photograph(instrument, "overlay-closed")
            tap(instrument, button)
            label(instrument, "Close PlyNova Intelligence")
            label(instrument, "Eval ", contains = true)
            photograph(instrument, "overlay-expanded")
            tap(instrument, label(instrument, "Collapse PlyNova Intelligence"))
            label(instrument, "Expand PlyNova Intelligence")
            assertTrue(find(instrument, "Close PlyNova Intelligence", false) == null)

            instrument.runOnMainSync { overlay?.update(JSONObject()) }
            tap(instrument, label(instrument, "Expand PlyNova Intelligence"))
            label(instrument, "Next intelligence page")
            photograph(instrument, "overlay-compact")
            tap(instrument, label(instrument, "Close PlyNova Intelligence"))
            label(instrument, "Expand PlyNova Intelligence")
            assertTrue(find(instrument, "Close PlyNova Intelligence", false) == null)
        } catch (failure: Throwable) {
            runCatching { photograph(instrument, "failure") }
            val visible = instrument.uiAutomation.windows.mapNotNull { it.root }.joinToString("\n") {
                "${it.packageName}: ${it.className}"
            }
            runCatching {
                saveEvidence(instrument, "failure.txt") {
                    it.write("${failure.stackTraceToString()}\n$visible".toByteArray())
                }
            }
            throw failure
        } finally {
            instrument.runOnMainSync {
                overlay?.close()
                activity.finish()
            }
        }
    }

    private fun label(instrument: Instrumentation, value: String, contains: Boolean = false, timeoutMs: Long = 8_000): Rect {
        val deadline = SystemClock.uptimeMillis() + timeoutMs
        do {
            find(instrument, value, contains)?.let { return it }
            SystemClock.sleep(100)
        } while (SystemClock.uptimeMillis() < deadline)
        error("Could not locate $value in the PlyNova Android view")
    }

    private fun find(instrument: Instrumentation, value: String, contains: Boolean): Rect? {
        val app = instrument.targetContext.packageName
        val automation = instrument.uiAutomation
        val roots = automation.windows.mapNotNull { it.root } + listOfNotNull(automation.rootInActiveWindow)
        fun visit(node: AccessibilityNodeInfo): Rect? {
            val labels = listOfNotNull(node.text, node.contentDescription)
            val matches = labels.any { label ->
                if (contains) label.contains(value) else label.lineSequence().any { it.trim() == value }
            }
            if (node.isVisibleToUser && matches) {
                val bounds = Rect().apply(node::getBoundsInScreen)
                if (!bounds.isEmpty) return bounds
            }
            for (index in 0 until node.childCount) {
                node.getChild(index)?.let { child -> visit(child)?.let { return it } }
            }
            return null
        }
        return roots.asSequence().filter { it.packageName == app }.firstNotNullOfOrNull(::visit)
    }

    private fun tap(instrument: Instrumentation, bounds: Rect) {
        val now = SystemClock.uptimeMillis()
        for (action in listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP)) {
            val event = MotionEvent.obtain(now, SystemClock.uptimeMillis(), action,
                bounds.exactCenterX(), bounds.exactCenterY(), 0)
            instrument.sendPointerSync(event)
            event.recycle()
        }
    }

    private fun drag(instrument: Instrumentation, bounds: Rect, dy: Int) {
        val now = SystemClock.uptimeMillis()
        for ((action, delta) in listOf(MotionEvent.ACTION_DOWN to 0, MotionEvent.ACTION_MOVE to dy / 2,
            MotionEvent.ACTION_MOVE to dy, MotionEvent.ACTION_UP to dy)) {
            val event = MotionEvent.obtain(now, SystemClock.uptimeMillis(), action,
                bounds.exactCenterX(), bounds.exactCenterY() + delta, 0)
            try { instrument.sendPointerSync(event) } finally { event.recycle() }
        }
    }

    private fun photograph(instrument: Instrumentation, name: String) {
        instrument.waitForIdleSync()
        val screenshot = requireNotNull(instrument.uiAutomation.takeScreenshot())
        try {
            saveEvidence(instrument, "$name.png") { stream ->
                assertTrue(screenshot.compress(Bitmap.CompressFormat.PNG, 100, stream))
            }
        } finally {
            screenshot.recycle()
        }
    }

    private fun saveEvidence(instrument: Instrumentation, name: String, write: (java.io.OutputStream) -> Unit) {
        // The tested APK may be uninstalled before Gradle returns. Keep instrumentation evidence
        // with the emulator shell, outside both installed packages and without storage permissions.
        require(name.matches(Regex("[a-z-]+\\.(png|txt)")))
        val pipes = instrument.uiAutomation.executeShellCommandRw("dd of=/data/local/tmp/plynova-evidence/$name")
        ParcelFileDescriptor.AutoCloseOutputStream(pipes[1]).use(write)
        ParcelFileDescriptor.AutoCloseInputStream(pipes[0]).use { it.readBytes() }
    }
}
