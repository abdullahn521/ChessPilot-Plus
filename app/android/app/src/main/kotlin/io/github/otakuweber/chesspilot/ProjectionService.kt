package io.github.otakuweber.chesspilot

import android.app.*
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.BroadcastReceiver
import android.content.pm.ServiceInfo
import android.graphics.PixelFormat
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.media.Image
import android.media.ImageReader
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.os.*
import android.util.DisplayMetrics
import android.view.Display
import android.view.WindowManager
import org.json.JSONObject
import java.util.concurrent.atomic.AtomicBoolean

class ProjectionService : Service() {
    companion object {
        @Volatile private var current: ProjectionService? = null
        fun geometryIsCurrent() = current?.geometryMatches() == true
        const val START = "start_capture"
        const val END = "end_capture"
        const val STOP = "stop_moves"
        const val PLAY = "play"
        const val AUTO = "auto"
        const val EXIT = "exit_app"
        private const val CHANNEL = "screen_capture"
        private const val NOTIFICATION = 1
    }
    private val main = Handler(Looper.getMainLooper())
    private val worker = HandlerThread("PlyNova capture")
    private lateinit var frames: Handler
    private var projection: MediaProjection? = null
    private var display: VirtualDisplay? = null
    private var reader: ImageReader? = null
    private var standbyReader: ImageReader? = null
    private var refreshCount = 0L
    private var traceRequestAt = 0L // Debug capture-loop timing only.
    private var traceEvents = 0
    private var awaitingRequestedImage = false // Capture handler only.
    private var epoch = 0L
    private var dimensions = Pair(0, 0)
    private var rotation = 0
    private val closing = AtomicBoolean(false)
    private val screenOff = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) { end("Display locked or switched off; restart capture") }
    }
    private var lastFrame = 0L
    private var lastImageTimestamp = Long.MIN_VALUE
    private var duplicateFrames = 0L
    private var staleFrames = 0L
    private var loggedFrameFormat = false
    private val refresh = object : Runnable {
        override fun run() {
            if (closing.get()) return
            try {
                if (PlatformBridge.takeFrameRequest(epoch)) {
                    awaitingRequestedImage = true
                    traceRequestAt = System.nanoTime()
                    traceFrame("request taken", traceRequestAt)
                    // A detach and reattach to the same producer can coalesce in a single
                    // display traversal. Give the compositor a distinct output surface.
                    val target = checkNotNull(display)
                    val next = standbyReader ?: newReader()
                    standbyReader = reader
                    reader = next
                    target.surface = next.surface
                    traceFrame("output surface attached", System.nanoTime())
                    refreshCount++
                    if (refreshCount <= 3 || refreshCount % 64 == 0L) {
                        captureNote("refresh=$refreshCount previous_ts_ns=$lastImageTimestamp")
                    }
                }
            } catch (error: Exception) { end("Capture refresh failed: ${error.message}") }
            frames.postDelayed(this, 50)
        }
    }
    private val displays by lazy { getSystemService(DisplayManager::class.java) }
    private val listener = object : DisplayManager.DisplayListener {
        override fun onDisplayAdded(id: Int) = Unit
        override fun onDisplayRemoved(id: Int) { if (id == Display.DEFAULT_DISPLAY) end("Display disconnected") }
        override fun onDisplayChanged(id: Int) {
            if (id == Display.DEFAULT_DISPLAY && epoch != 0L && !geometryMatches()) {
                end("Display size or rotation changed; restart capture")
            }
        }
    }
    private val callback = object : MediaProjection.Callback() {
        override fun onStop() { end("Screen sharing ended; restart capture to continue") }
        override fun onCapturedContentResize(width: Int, height: Int) {
            if (Pair(width, height) != dimensions) end("Capture source changed; share the entire display again")
        }
    }
    override fun onCreate() {
        super.onCreate()
        worker.start()
        frames = Handler(worker.looper)
        displays.registerDisplayListener(listener, main)
        if (Build.VERSION.SDK_INT >= 33) registerReceiver(screenOff, IntentFilter(Intent.ACTION_SCREEN_OFF), RECEIVER_NOT_EXPORTED)
        else @Suppress("DEPRECATION") registerReceiver(screenOff, IntentFilter(Intent.ACTION_SCREEN_OFF))
    }
    @Suppress("DEPRECATION")
    private fun screenSize(): Pair<Int, Int> {
        val manager = getSystemService(WindowManager::class.java)
        if (Build.VERSION.SDK_INT >= 30) {
            val bounds = manager.maximumWindowMetrics.bounds
            return Pair(bounds.width(), bounds.height())
        }
        val metrics = DisplayMetrics()
        manager.defaultDisplay.getRealMetrics(metrics)
        return Pair(metrics.widthPixels, metrics.heightPixels)
    }
    private fun geometryMatches() = screenSize() == dimensions &&
        displays.getDisplay(Display.DEFAULT_DISPLAY)?.rotation == rotation

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val action = intent?.action
        if (action in listOf(PLAY, STOP, AUTO, EXIT) &&
            (PilotRuntime.captureEpoch == 0L || intent?.getLongExtra("capture_epoch", 0L) != PilotRuntime.captureEpoch)) return START_NOT_STICKY
        when (action) {
            EXIT -> PilotRuntime.exit(this)
            START -> {
                if (projection != null || closing.get()) return START_NOT_STICKY
                try { start(checkNotNull(intent)) } catch (error: Exception) { end("Capture could not start: ${error.message}") }
            }
            END -> end("Screen sharing stopped")
            STOP, PLAY, AUTO -> {
                if (projection == null) { stopSelf(); return START_NOT_STICKY }
                try {
                    when (action) {
                        STOP -> PilotRuntime.action("stop")
                        PLAY -> PilotRuntime.action("play")
                        AUTO -> {
                            val state = PilotRuntime.command("status").getJSONObject("state")
                            PilotRuntime.action("set_auto", JSONObject().put("enabled", !state.getBoolean("auto_mode")))
                        }
                    }
                } catch (error: Exception) { PilotRuntime.platformError = error.message }
            }
            else -> stopSelf()
        }
        return START_NOT_STICKY
    }
    private fun start(intent: Intent) {
        check(PilotTouchService.current != null) { "Enable PlyNova touch control first" }
        val token = if (Build.VERSION.SDK_INT >= 33) intent.getParcelableExtra("token", Intent::class.java)
            else @Suppress("DEPRECATION") (intent.getParcelableExtra("token") as? Intent)
        checkNotNull(token) { "Screen-sharing consent is missing" }
        dimensions = screenSize()
        rotation = checkNotNull(displays.getDisplay(Display.DEFAULT_DISPLAY)).rotation
        epoch = PlatformBridge.beginCapture(dimensions.first, dimensions.second)
        try {
            PilotRuntime.attachCapture(epoch)
        } catch (error: Exception) {
            PlatformBridge.invalidate(epoch, "Capture attachment failed")
            throw error
        }
        startCaptureNotification()
        projection = getSystemService(MediaProjectionManager::class.java).getMediaProjection(Activity.RESULT_OK, token)
        val sharing = checkNotNull(projection)
        sharing.registerCallback(callback, frames)
        val source = newReader()
        reader = source
        display = sharing.createVirtualDisplay("ChessPilot shared display", dimensions.first, dimensions.second,
            resources.displayMetrics.densityDpi, DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR,
            source.surface, null, frames)
        frames.post(refresh)
        current = this
        PilotTouchService.current?.captureStarted()
    }
    private fun startCaptureNotification() {
        val manager = getSystemService(NotificationManager::class.java)
        if (Build.VERSION.SDK_INT >= 26) manager.createNotificationChannel(
            NotificationChannel(CHANNEL, "Screen sharing", NotificationManager.IMPORTANCE_LOW)
        )
        val builder = if (Build.VERSION.SDK_INT >= 26) Notification.Builder(this, CHANNEL) else @Suppress("DEPRECATION") Notification.Builder(this)
        val dashboard = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        builder.setSmallIcon(android.R.drawable.ic_media_play).setContentTitle(getString(R.string.capture_notification))
            .setContentText("Play or Auto on your shared board. Stop cancels automation.")
            .setContentIntent(dashboard).setOngoing(true)
        for ((action, label) in listOf(PLAY to "Play", STOP to "Stop moves", EXIT to "Exit")) {
            val request = Intent(this, ProjectionService::class.java).setAction(action)
                .setData(android.net.Uri.parse("plynova://capture/$epoch/$action"))
                .putExtra("capture_epoch", epoch)
            val pending = PendingIntent.getService(this, action.hashCode(), request, PendingIntent.FLAG_IMMUTABLE)
            builder.addAction(Notification.Action.Builder(null, label, pending).build())
        }
        if (Build.VERSION.SDK_INT >= 29) startForeground(NOTIFICATION, builder.build(), ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION)
        else startForeground(NOTIFICATION, builder.build())
    }
    private fun newReader() = ImageReader.newInstance(
        dimensions.first, dimensions.second, PixelFormat.RGBA_8888, 3
    ).also { it.setOnImageAvailableListener(::captureLatestFrame, frames) }

    private fun captureLatestFrame(images: ImageReader) {
        if (closing.get()) return
        val image = images.acquireLatestImage()
        if (image == null) {
            if (awaitingRequestedImage) traceFrame("callback without buffer active=${images === reader}", System.nanoTime())
            return
        }
        image.use {
            if (awaitingRequestedImage) traceFrame("buffer callback active=${images === reader} source_ns=${image.timestamp}", System.nanoTime())
            if (closing.get() || images !== reader || epoch != PilotRuntime.captureEpoch) return@use
            try {
                forwardFrame(image)
            } catch (error: Exception) { end("Screen capture failed: ${error.message}") }
        }
    }
    private fun forwardFrame(image: Image) {
        val now = System.nanoTime()
        if (image.timestamp <= lastImageTimestamp) {
            duplicateFrames++
            if (duplicateFrames == 1L || duplicateFrames % 100 == 0L) {
                captureNote("duplicate_frame_timestamp count=$duplicateFrames source_ts_ns=${image.timestamp}")
            }
            return
        }
        // Only an active session pinned to the verified offline board may sample faster.
        val scoped = PlatformBridge.fastFrames(epoch)
        // ONNX and the external bot share CPU with this producer. While an
        // inference/search is running there is no consumer for extra RGB copies.
        // acquireLatestImage still drains and closes images on every callback.
        if (scoped && !awaitingRequestedImage) {
            awaitingRequestedImage = PlatformBridge.takeFrameRequest(epoch)
            if (!awaitingRequestedImage) return
            traceRequestAt = now
            traceFrame("request taken by buffer callback", now)
        }
        val frameInterval = if (scoped) 16_000_000 else 100_000_000
        if (now - lastFrame < frameInterval) return
        check(geometryMatches()) { "Display geometry changed" }
        check(image.cropRect.left == 0 && image.cropRect.top == 0 &&
            image.cropRect.width() == dimensions.first && image.cropRect.height() == dimensions.second) {
            "Cropped capture cannot map to display touches"
        }
        val plane = image.planes.single()
        val age = now - image.timestamp
        if (age !in 0..3_000_000_000L) {
            staleFrames++
            if (staleFrames == 1L || staleFrames % 100 == 0L) {
                captureNote("stale_or_incompatible_timestamp count=$staleFrames source_ts_ns=${image.timestamp} age_ns=$age")
            }
            return
        }
        if (!loggedFrameFormat) {
            loggedFrameFormat = true
            captureNote("format=${image.width}x${image.height} density=${resources.displayMetrics.densityDpi} rotation=$rotation crop=${image.cropRect} row_stride=${plane.rowStride} pixel_stride=${plane.pixelStride} source_ts_ns=${image.timestamp}")
        }
        lastFrame = now
        lastImageTimestamp = image.timestamp
        PlatformBridge.frame(epoch, plane.buffer.slice(), image.width, image.height, plane.rowStride,
            plane.pixelStride, age, image.timestamp)
        if (awaitingRequestedImage) traceFrame("buffer forwarded source_ns=${image.timestamp}", System.nanoTime())
        awaitingRequestedImage = false
    }

    private fun traceFrame(event: String, now: Long) {
        if (!BuildConfig.DEBUG || traceRequestAt == 0L || traceEvents >= 96) return
        traceEvents++
        android.util.Log.d("PlyNovaCapture", "epoch=$epoch request_age_ms=${(now - traceRequestAt) / 1_000_000} $event")
    }

    private fun captureNote(note: String) {
        PlatformBridge.request(JSONObject().put("command", "report_capture")
            .put("message", "epoch=$epoch $note").toString())
    }
    private fun end(reason: String) {
        if (!closing.compareAndSet(false, true)) return
        PilotRuntime.stopCapture(reason, epoch)
        main.post { stopSelf() }
    }
    override fun onDestroy() {
        closing.set(true)
        if (current === this) current = null
        frames.removeCallbacks(refresh)
        if (epoch != 0L && epoch == PilotRuntime.captureEpoch) PilotRuntime.stopCapture("Screen sharing ended", epoch)
        displays.unregisterDisplayListener(listener)
        unregisterReceiver(screenOff)
        display?.release()
        projection?.unregisterCallback(callback)
        projection?.stop()
        // Close on the frame handler after any synchronous JNI copy has finished.
        frames.post { reader?.close(); standbyReader?.close(); worker.quitSafely() }
        stopForeground(STOP_FOREGROUND_REMOVE)
        super.onDestroy()
    }
    override fun onBind(intent: Intent?) = null
}
