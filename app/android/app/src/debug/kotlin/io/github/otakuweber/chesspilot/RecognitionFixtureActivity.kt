package io.github.otakuweber.chesspilot

import android.app.Activity
import android.content.Intent
import android.graphics.Bitmap
import android.media.projection.MediaProjectionConfig
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.os.Bundle
import android.view.Gravity
import android.widget.FrameLayout
import android.widget.ImageView

/** Debug-only static offline board. Screen sharing uses the normal Android consent Activity. */
class RecognitionFixtureActivity : Activity() {
    private lateinit var diagram: ImageView
    @Volatile var projectionResultCode: Int? = null
        private set
    @Volatile var projectionHasResultIntent = false
        private set

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        diagram = ImageView(this).apply {
            scaleType = ImageView.ScaleType.FIT_CENTER
            contentDescription = "Offline practice board"
        }
        val root = FrameLayout(this).apply { setBackgroundColor(0xff262734.toInt()) }
        val boardSize = (resources.displayMetrics.widthPixels * 0.83).toInt()
        root.addView(diagram, FrameLayout.LayoutParams(boardSize, boardSize, Gravity.CENTER))
        setContentView(root)
    }

    fun showBoard(bitmap: Bitmap) = diagram.setImageBitmap(bitmap)

    @Suppress("DEPRECATION")
    fun requestProjection() {
        projectionHasResultIntent = false
        projectionResultCode = null
        val manager = getSystemService(MediaProjectionManager::class.java)
        val consent = if (Build.VERSION.SDK_INT >= 34) {
            manager.createScreenCaptureIntent(MediaProjectionConfig.createConfigForDefaultDisplay())
        } else {
            manager.createScreenCaptureIntent()
        }
        startActivityForResult(consent, 405)
    }

    @Deprecated("Test fixture is launched by platform instrumentation")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode != 405) return
        projectionHasResultIntent = data != null
        projectionResultCode = resultCode
        if (resultCode == RESULT_OK && data != null) {
            val start = Intent(this, ProjectionService::class.java)
                .setAction(ProjectionService.START).putExtra("token", data)
            if (Build.VERSION.SDK_INT >= 26) startForegroundService(start) else startService(start)
        }
    }

    fun endProjection() {
        stopService(Intent(this, ProjectionService::class.java))
    }
}
