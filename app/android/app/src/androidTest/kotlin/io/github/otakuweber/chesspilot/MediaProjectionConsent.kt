package io.github.otakuweber.chesspilot

import android.app.Activity
import android.app.UiAutomation
import android.graphics.Rect
import android.os.SystemClock
import android.view.InputDevice
import android.view.MotionEvent
import android.view.accessibility.AccessibilityNodeInfo

/**
 * Instrumentation only: interact with Android's normal projection consent UI.
 * Never match a generic Start control in the source or target application.
 */
internal object MediaProjectionConsent {
    private const val SYSTEM_UI = "com.android.systemui"
    private val startLabels = setOf("Start", "Start now", "Start sharing", "Share")

    fun grant(automation: UiAutomation, fixture: RecognitionFixtureActivity) {
        val dialogDeadline = SystemClock.uptimeMillis() + 20_000
        var clicked = false
        while (!clicked && SystemClock.uptimeMillis() < dialogDeadline) {
            check(fixture.projectionResultCode == null) { "Projection consent closed before approval: ${fixture.projectionResultCode}" }
            val root = automation.rootInActiveWindow
            if (root?.packageName?.toString() == SYSTEM_UI) {
                val bounds = confirmButton(root)?.let { button ->
                    Rect().apply(button::getBoundsInScreen).takeUnless(Rect::isEmpty)
                }
                if (bounds != null && automation.rootInActiveWindow?.packageName?.toString() == SYSTEM_UI) {
                    tap(automation, bounds)
                    clicked = true
                }
            }
            if (!clicked) SystemClock.sleep(75)
        }
        check(clicked) {
            "Android projection approval button not actionable; active package=${automation.rootInActiveWindow?.packageName}"
        }
        val resultDeadline = SystemClock.uptimeMillis() + 20_000
        while (fixture.projectionResultCode == null && SystemClock.uptimeMillis() < resultDeadline) {
            SystemClock.sleep(75)
        }
        check(fixture.projectionResultCode == Activity.RESULT_OK && fixture.projectionHasResultIntent) {
            "Android projection consent did not return a usable token: result=${fixture.projectionResultCode}, " +
                "intent=${fixture.projectionHasResultIntent}, active package=${automation.rootInActiveWindow?.packageName}"
        }
    }

    private fun tap(automation: UiAutomation, bounds: Rect) {
        val downTime = SystemClock.uptimeMillis()
        for (action in listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP)) {
            val event = MotionEvent.obtain(
                downTime, SystemClock.uptimeMillis(), action,
                bounds.exactCenterX(), bounds.exactCenterY(), 0,
            )
            try {
                event.source = InputDevice.SOURCE_TOUCHSCREEN
                check(automation.injectInputEvent(event, true)) { "Android rejected consent touch: ${event.action}" }
            } finally {
                event.recycle()
            }
        }
    }

    private fun confirmButton(node: AccessibilityNodeInfo?): AccessibilityNodeInfo? {
        if (node == null) return null
        if (node.isVisibleToUser && node.isEnabled && node.isClickable &&
            node.packageName?.toString() == SYSTEM_UI &&
            listOfNotNull(node.text, node.contentDescription).any { it.toString().trim() in startLabels }) {
            return node
        }
        for (index in 0 until node.childCount) {
            confirmButton(node.getChild(index))?.let { return it }
        }
        return null
    }
}
