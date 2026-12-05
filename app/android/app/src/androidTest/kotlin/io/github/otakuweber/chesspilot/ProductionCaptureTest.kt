package io.github.otakuweber.chesspilot

import android.app.Instrumentation
import android.app.UiAutomation
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Rect
import android.os.ParcelFileDescriptor
import android.os.SystemClock
import android.provider.Settings
import android.view.MotionEvent
import android.view.accessibility.AccessibilityNodeInfo
import androidx.test.platform.app.InstrumentationRegistry
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assume.assumeTrue
import org.junit.Test

class ProductionCaptureTest {
    @Test fun staticOfflineBoardUsesRealMediaProjectionAndNativeVision() {
        assumeTrue(InstrumentationRegistry.getArguments().getString("productionCapture") == "true")
        val instrument = InstrumentationRegistry.getInstrumentation()
        val context = instrument.targetContext
        val automation = instrument.getUiAutomation(UiAutomation.FLAG_DONT_SUPPRESS_ACCESSIBILITY_SERVICES)
        val opened = JSONObject(PilotRuntime.connect(context))
        val resources = opened.getJSONObject("resources")
        val activity = instrument.startActivitySync(
            Intent(context, RecognitionFixtureActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        ) as RecognitionFixtureActivity

        try {
            val opening = readBitmap(instrument, "recognition-opening.png")
            instrument.runOnMainSync { activity.showBoard(opening) }
            enableServiceThroughSettings(instrument, automation)
            instrument.runOnMainSync {
                context.startActivity(Intent(context, RecognitionFixtureActivity::class.java)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_REORDER_TO_FRONT))
            }
            await("Offline fixture did not return") { find(automation.rootInActiveWindow, "Offline practice board") != null }
            PilotRuntime.command("configure", JSONObject().put("auto_recognition", false))
            instrument.runOnMainSync { activity.requestProjection() }
            click(automation, "Start now")
            await("MediaProjection service did not attach") { PilotRuntime.captureEpoch != 0L }
            PilotRuntime.command("initialize_capture", resources)
            await("Native board detector did not load") { snapshot().optBoolean("capture_ready") }

            scan("scan_board")
            val initial = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR"
            assertEquals(initial, snapshot().getString("confirmed_fen").substringBefore(' '))
            assertEquals("confirmed", snapshot().getString("recognition_stage"))

            scan("calibrate_board")
            assertEquals(true, snapshot().optBoolean("calibrated"))
            PilotRuntime.command("new_game", JSONObject().put("color", "w"))
            val midgame = readBitmap(instrument, "recognition-midgame.png")
            instrument.runOnMainSync { activity.showBoard(midgame) }
            scan("scan_board")
            val pending = snapshot()
            val expected = "r1bqkb1r/1ppp1ppp/p1n2n2/4p3/B3P3/5N2/PPPP1PPP/RNBQK2R"
            assertEquals(expected, pending.getString("recognition_preview"))
            assertEquals("confirm_context", pending.getString("recognition_action"))
            assertEquals(false, pending.optBoolean("auto_available"))
            scan("confirm_turn", JSONObject().put("bottom", "w").put("reviewed_placement", expected))
            assertEquals(expected, snapshot().getString("confirmed_fen").substringBefore(' '))
            save(instrument, automation, "capture-board-confirmed")

            instrument.runOnMainSync { activity.endProjection() }
            await("Capture loss was not reflected in session readiness") {
                PilotRuntime.captureEpoch == 0L && !snapshot().optBoolean("capture_ready")
            }
        } catch (error: Throwable) {
            runCatching { save(instrument, automation, "capture-failure") }
            throw error
        } finally {
            instrument.runOnMainSync {
                activity.endProjection()
                activity.finish()
                PilotTouchService.current?.disableSelf()
            }
        }
    }

    private fun enableServiceThroughSettings(instrument: Instrumentation, automation: UiAutomation) {
        if (PilotTouchService.current != null) return
        instrument.targetContext.startActivity(
            Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        )
        await("Android Accessibility settings did not open") {
            automation.rootInActiveWindow?.packageName == "com.android.settings"
        }
        if (find(automation.rootInActiveWindow, "PlyNova touch control") == null) {
            for (label in listOf("Downloaded apps", "Installed apps", "Installed services")) {
                if (find(automation.rootInActiveWindow, label) != null) {
                    click(automation, label)
                    break
                }
            }
        }
        click(automation, "PlyNova touch control")
        click(automation, "Use PlyNova touch control")
        click(automation, "Allow")
        await("Android did not connect the PlyNova accessibility service") {
            PilotTouchService.current != null
        }
    }

    private fun snapshot(): JSONObject = PilotRuntime.command("status").getJSONObject("state")

    private fun scan(command: String, arguments: JSONObject = JSONObject()) {
        PilotRuntime.command(command, arguments)
        await("Recognition worker did not end: $command") { !snapshot().optBoolean("busy") }
        val status = snapshot()
        check(status.optInt("missed_scans") == 0) { status.optString("recognition_status") }
    }

    private fun readBitmap(instrument: Instrumentation, name: String): Bitmap =
        instrument.context.assets.open(name).use { checkNotNull(BitmapFactory.decodeStream(it)) }

    private fun await(message: String, test: () -> Boolean) {
        val deadline = SystemClock.uptimeMillis() + 20_000
        do {
            if (test()) return
            SystemClock.sleep(100)
        } while (SystemClock.uptimeMillis() < deadline)
        error(message)
    }

    private fun find(node: AccessibilityNodeInfo?, label: String): Rect? {
        if (node == null) return null
        if (node.isVisibleToUser && listOfNotNull(node.text, node.contentDescription).any {
                it.lineSequence().any { line -> line.trim() == label }
            }) {
            val rect = Rect().apply(node::getBoundsInScreen)
            if (!rect.isEmpty) return rect
        }
        for (index in 0 until node.childCount) {
            find(node.getChild(index), label)?.let { return it }
        }
        return null
    }

    private fun click(automation: UiAutomation, label: String) {
        var rect: Rect? = null
        await("Could not locate $label in the Android consent flow") {
            rect = find(automation.rootInActiveWindow, label)
            rect != null
        }
        val bounds = checkNotNull(rect)
        val now = SystemClock.uptimeMillis()
        for (action in listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP)) {
            val event = MotionEvent.obtain(now, SystemClock.uptimeMillis(), action,
                bounds.exactCenterX(), bounds.exactCenterY(), 0)
            try {
                check(automation.injectInputEvent(event, true))
            } finally {
                event.recycle()
            }
        }
    }

    private fun save(instrument: Instrumentation, automation: UiAutomation, name: String) {
        instrument.waitForIdleSync()
        val image = checkNotNull(automation.takeScreenshot())
        val pipes = automation.executeShellCommandRw("dd of=/data/local/tmp/plynova-evidence/$name.png")
        try {
            ParcelFileDescriptor.AutoCloseOutputStream(pipes[1]).use {
                check(image.compress(Bitmap.CompressFormat.PNG, 100, it))
            }
            ParcelFileDescriptor.AutoCloseInputStream(pipes[0]).use { it.readBytes() }
        } finally {
            image.recycle()
        }
    }
}
