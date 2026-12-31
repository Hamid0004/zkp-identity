package com.example.zkpapp

import android.animation.ObjectAnimator
import android.animation.PropertyValuesHolder
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Color
import android.os.Bundle
import android.util.Log
import android.view.View
import android.view.animation.AccelerateDecelerateInterpolator
import android.text.InputType
import android.view.Gravity
import android.view.ViewGroup
import android.widget.Button
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.TextView
import androidx.appcompat.app.AppCompatActivity
import androidx.lifecycle.lifecycleScope
import com.google.zxing.BarcodeFormat
import com.google.zxing.EncodeHintType
import com.google.zxing.MultiFormatWriter
import com.google.zxing.WriterException
import com.google.zxing.qrcode.decoder.ErrorCorrectionLevel
import com.journeyapps.barcodescanner.BarcodeEncoder
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.*
import org.json.JSONArray
import org.json.JSONException
import java.security.MessageDigest
import java.util.EnumMap
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger

/**
 * OfflineMenuActivity - Production-Grade QR Transmission System 📡
 */
class OfflineMenuActivity : AppCompatActivity() {

    companion object {
        private const val TAG = "OfflineMenuActivity"

        init {
            try {
                System.loadLibrary("zkp_mobile")
                Log.i(TAG, "Native library loaded successfully")
            } catch (e: UnsatisfiedLinkError) {
                Log.e(TAG, "Failed to load Rust Library", e)
            }
        }

        private const val QR_SIZE = 800
        private const val QR_MARGIN = 2
        private const val FRAME_DELAY_MS = 200L 
        private const val ERROR_DISPLAY_DURATION_MS = 4000L
        private const val MAX_CHUNKS = 500 // Aligned with VerifierActivity & Rust offline_identity.rs
        private const val MAX_CHUNK_SIZE = 2048
        private const val PROOF_GENERATION_TIMEOUT_MS = 30000L
        private const val ENABLE_BITMAP_CACHE = true
        private const val MAX_CACHE_SIZE = 50 

        private const val MODE_FORWARD = "FWD"
        private const val MODE_REVERSE = "RWD"
        private const val MODE_RANDOM = "RND"

        private const val DEFAULT_TEST_PAYLOAD_BYTES = 127_400
        private val TEST_CHUNK_SIZES = intArrayOf(400, 600, 800, 1200)
        private val TEST_FRAME_DELAYS_MS = longArrayOf(125L, 200L, 333L)
    }

    private external fun stringFromRust(): String
    private external fun generateTestChunks(payloadBytes: Int, chunkSize: Int): String

    private fun fetchTestChunks(payloadBytes: Int, chunkSize: Int): String? {
        if (!BuildConfig.DEBUG) return null
        return try {
            generateTestChunks(payloadBytes, chunkSize)
        } catch (e: UnsatisfiedLinkError) {
            Log.w(TAG, "generateTestChunks unavailable in this native build", e)
            null
        }
    }

    private lateinit var imgQr: ImageView
    private lateinit var tvStatus: TextView
    private lateinit var tvFrameCounter: TextView
    private lateinit var loader: ProgressBar
    private lateinit var btnTransmit: Button
    private lateinit var btnVerifyOffline: Button

    // ═══════════════════════════════════════════════════════════
    // 🧵 STATE MANAGEMENT
    // ═══════════════════════════════════════════════════════════
    private var animationJob: Job? = null
    private var proofGenerationJob: Job? = null
    
    // Class-level animator to handle lifecycle correctly
    private var breathingAnimator: ObjectAnimator? = null 

    private val isTransmitting = AtomicBoolean(false)
    private val isGeneratingProof = AtomicBoolean(false)
    private val currentFrameIndex = AtomicInteger(0)

    private var sessionId: String? = null
    private var transmissionStartTime = 0L
    private var totalFramesTransmitted = 0
    @Volatile private var activeFrameDelayMs = FRAME_DELAY_MS
    private var debugChunkSizeIndex = TEST_CHUNK_SIZES.lastIndex
    private var debugFrameDelayIndex = 1 // 200ms default
    private var debugInfoText: TextView? = null
    private var debugPayloadInput: EditText? = null
    private var currentCycleNumber = 0
    private var wakeLock: android.os.PowerManager.WakeLock? = null

    private val bitmapCache = mutableMapOf<Int, Bitmap>()

    private val qrHints = EnumMap<EncodeHintType, Any>(EncodeHintType::class.java).apply {
        put(EncodeHintType.ERROR_CORRECTION, ErrorCorrectionLevel.L)
        put(EncodeHintType.MARGIN, QR_MARGIN)
        put(EncodeHintType.CHARACTER_SET, "UTF-8")
    }

    data class TransmissionStats(
        val totalFrames: Int,
        val framesTransmitted: Int,
        val cyclesCompleted: Int,
        val durationMs: Long,
        val framesPerSecond: Double
    )

    sealed class ProofGenerationResult {
        data class Success(val chunks: JSONArray, val generationTimeMs: Long) : ProofGenerationResult()
        data class Failure(val reason: String, val exception: Exception?) : ProofGenerationResult()
        object Cancelled : ProofGenerationResult()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContentView(R.layout.activity_offline_menu)

        initializeComponents()
        setupClickListeners()
        if (BuildConfig.DEBUG) setupDebugBenchControls()
        initializeWakeLock()
        
        // Start breathing animation
        startBreathingAnimation()

        Log.i(TAG, "OfflineMenuActivity created")
    }

    private fun initializeComponents() {
        try {
            imgQr = findViewById(R.id.imgOfflineQr)
            tvStatus = findViewById(R.id.tvQrStatus)
            tvFrameCounter = findViewById(R.id.tvFrameCounter)
            loader = findViewById(R.id.loader)
            btnTransmit = findViewById(R.id.btnTransmit)
            btnVerifyOffline = findViewById(R.id.btnVerifyOffline)
            resetUI()
        } catch (e: Exception) {
            Log.e(TAG, "Failed to initialize components", e)
            showError("Initialization failed")
            finish()
        }
    }

    private fun setupClickListeners() {
        btnTransmit.setOnClickListener {
            if (!isTransmitting.get() && !isGeneratingProof.get()) {
                startTransmission()
            } else {
                stopTransmission()
            }
        }
        btnVerifyOffline.setOnClickListener {
            stopTransmission()
            navigateToVerifier()
        }
    }

    private fun initializeWakeLock() {
        val powerManager = getSystemService(Context.POWER_SERVICE) as? android.os.PowerManager
        wakeLock = powerManager?.newWakeLock(android.os.PowerManager.PARTIAL_WAKE_LOCK, "$TAG::WakeLock")
    }

    override fun onDestroy() {
        super.onDestroy()
        breathingAnimator?.cancel()
        cleanup()
    }

    override fun onPause() {
        super.onPause()
        releaseWakeLock()
    }

    override fun onResume() {
        super.onResume()
        if (isTransmitting.get()) acquireWakeLock()
    }

    private fun startTransmission() {
        if (!isGeneratingProof.compareAndSet(false, true)) return
        activeFrameDelayMs = FRAME_DELAY_MS
        if (BuildConfig.DEBUG) debugInfoText?.text = "Normal TRANSMIT (toy circuit)"
        sessionId = generateSessionId()
        updateUIForComputing()
        acquireWakeLock()

        proofGenerationJob = lifecycleScope.launch {
            val result = withContext(Dispatchers.IO) { generateProof() }
            handleProofGenerationResult(result)
        }
    }

    private suspend fun generateProof(): ProofGenerationResult = coroutineScope {
        try {
            val startTime = System.currentTimeMillis()
            val proofJob = async(Dispatchers.IO) { stringFromRust() }
            val jsonResponse = withTimeoutOrNull(PROOF_GENERATION_TIMEOUT_MS) { proofJob.await() }
                ?: run {
                    proofJob.cancel()
                    return@coroutineScope ProofGenerationResult.Failure("Timeout", null)
                }

            val chunks = try {
                JSONArray(jsonResponse)
            } catch (e: JSONException) {
                return@coroutineScope ProofGenerationResult.Failure("Invalid Format", e)
            }
            if (chunks.length() == 0) {
                return@coroutineScope ProofGenerationResult.Failure("Empty proof chunks", null)
            }
            if (chunks.length() > MAX_CHUNKS) {
                return@coroutineScope ProofGenerationResult.Failure(
                    "Too many QR chunks: ${chunks.length()} (max $MAX_CHUNKS)", null
                )
            }

            ProofGenerationResult.Success(chunks, System.currentTimeMillis() - startTime)
        } catch (e: Exception) {
            ProofGenerationResult.Failure(e.message ?: "Error", e)
        }
    }

    private suspend fun handleProofGenerationResult(result: ProofGenerationResult) {
        isGeneratingProof.set(false)
        when (result) {
            is ProofGenerationResult.Success -> startBroadcasting(result.chunks)
            is ProofGenerationResult.Failure -> showError(result.reason)
            is ProofGenerationResult.Cancelled -> resetUI()
        }
    }

    private fun startBroadcasting(dataChunks: JSONArray) {
        if (!isTransmitting.compareAndSet(false, true)) return
        transmissionStartTime = System.currentTimeMillis()
        updateUIForTransmitting()
        startQrAnimation(dataChunks)
    }

    private fun stopTransmission() {
        val wasTransmitting = isTransmitting.getAndSet(false)
        isGeneratingProof.set(false)
        if (wasTransmitting) logTransmissionStats()
        cleanup()
        resetUI()
        releaseWakeLock()
    }

    private fun logTransmissionStats() {
        val duration = System.currentTimeMillis() - transmissionStartTime
        Log.i(TAG, "Transmission Duration: $duration ms")
    }

    private fun startQrAnimation(dataChunks: JSONArray) {
        stopAnimation()
        animationJob = lifecycleScope.launch(Dispatchers.Default) {
            try {
                val encoder = BarcodeEncoder()
                val writer = MultiFormatWriter()
                val totalFrames = dataChunks.length()

                if (ENABLE_BITMAP_CACHE && totalFrames <= MAX_CACHE_SIZE) {
                    preGenerateQRCodes(dataChunks, writer, encoder)
                }

                while (currentCoroutineContext().isActive && isTransmitting.get()) {
                    currentCycleNumber++
                    if (!transmitPhase(dataChunks, writer, encoder, MODE_FORWARD, (0 until totalFrames).asSequence())) break
                    if (!transmitPhase(dataChunks, writer, encoder, MODE_REVERSE, (totalFrames - 1 downTo 0).asSequence())) break
                    val randomIndices = (0 until totalFrames).shuffled()
                    if (!transmitPhase(dataChunks, writer, encoder, MODE_RANDOM, randomIndices.asSequence())) break
                }
            } catch (e: Exception) {
                withContext(Dispatchers.Main) { showError("Animation Error") }
            } finally {
                clearBitmapCache()
            }
        }
    }

    private suspend fun preGenerateQRCodes(dataChunks: JSONArray, writer: MultiFormatWriter, encoder: BarcodeEncoder) {
        withContext(Dispatchers.IO) {
            for (i in 0 until dataChunks.length()) {
                if (!currentCoroutineContext().isActive || !isTransmitting.get()) break
                try {
                    bitmapCache[i] = generateQRBitmap(dataChunks.getString(i), writer, encoder)
                } catch (e: Exception) { }
            }
        }
    }

    private suspend fun transmitPhase(
        dataChunks: JSONArray, 
        writer: MultiFormatWriter, 
        encoder: BarcodeEncoder, 
        mode: String, 
        indices: Sequence<Int>
    ): Boolean {
        for (index in indices) {
            if (!currentCoroutineContext().isActive || !isTransmitting.get()) return false
            
            try {
                val bitmap = bitmapCache[index] ?: generateQRBitmap(dataChunks.getString(index), writer, encoder)
                withContext(Dispatchers.Main) {
                    if (isTransmitting.get()) displayQRCode(bitmap, index, dataChunks.length(), mode)
                }
            } catch (e: Exception) { }
            delay(activeFrameDelayMs)
        }
        return true
    }

    private fun generateQRBitmap(data: String, writer: MultiFormatWriter, encoder: BarcodeEncoder): Bitmap {
        val matrix = writer.encode(data, BarcodeFormat.QR_CODE, QR_SIZE, QR_SIZE, qrHints)
        return encoder.createBitmap(matrix)
    }

    private fun displayQRCode(bitmap: Bitmap, index: Int, total: Int, mode: String) {
        imgQr.setImageBitmap(bitmap)
        tvFrameCounter.text = "$mode: ${index + 1} / $total"
        tvFrameCounter.setTextColor(when (mode) {
            MODE_FORWARD -> Color.GREEN
            MODE_REVERSE -> Color.YELLOW
            else -> Color.CYAN
        })
    }

    private fun stopAnimation() {
        animationJob?.cancel()
        animationJob = null
    }

    private fun clearBitmapCache() {
        bitmapCache.values.forEach { if (!it.isRecycled) it.recycle() }
        bitmapCache.clear()
    }

    private fun cleanup() {
        stopAnimation()
        proofGenerationJob?.cancel()
        clearBitmapCache()
    }

    private fun acquireWakeLock() {
        try { wakeLock?.takeIf { !it.isHeld }?.acquire(10 * 60 * 1000L) } catch (e: Exception) { }
    }

    private fun releaseWakeLock() {
        try { wakeLock?.takeIf { it.isHeld }?.release() } catch (e: Exception) { }
    }

    private fun updateUIForComputing() {
        btnTransmit.text = "⏳ COMPUTING..."
        btnTransmit.isEnabled = false
        loader.visibility = View.VISIBLE
    }

    // 🦁 2. TRANSMIT STATE (Show Sharp QR)
    private fun updateUIForTransmitting() {
        btnTransmit.text = "⏹ STOP BROADCAST"
        btnTransmit.setBackgroundColor(Color.parseColor("#D32F2F")) // Red for Stop
        btnTransmit.isEnabled = true
        
        tvStatus.text = "📡 Broadcasting Identity..."
        tvStatus.setTextColor(Color.parseColor("#00E676"))
        
        tvFrameCounter.visibility = View.VISIBLE
        loader.visibility = View.GONE
        
        // --- LOGIC FOR QR CODE ---
        imgQr.setPadding(0, 0, 0, 0) // Remove padding so QR fills space
        imgQr.clearColorFilter() // Remove Neon Glow
        imgQr.imageTintList = null 
        imgQr.setBackgroundColor(Color.WHITE) // White background for scanning

        // 🦁 Stop Animation: Moving target is hard to scan
        breathingAnimator?.pause()
    }

    // 🦁 1. IDLE STATE (Show Glowing Shield)
    private fun resetUI() {
        btnTransmit.text = "📡 TRANSMIT"
        
        // 🦁 Safe Resource Handling
        // If R.drawable.btn_cyber_green doesn't exist, this falls back to color
        try {
            btnTransmit.setBackgroundResource(R.drawable.btn_cyber_green)
        } catch (e: Exception) {
            btnTransmit.setBackgroundColor(Color.parseColor("#00E676")) // Cyber Green Fallback
        }
        btnTransmit.isEnabled = true
        
        tvStatus.text = "Ready to Transmit"
        tvStatus.setTextColor(Color.LTGRAY)
        
        tvFrameCounter.visibility = View.INVISIBLE
        loader.visibility = View.GONE
        
        // --- LOGIC FOR SHIELD ---
        // 🦁 Using R.drawable.ic_zkp_logo as requested.
        // If this crashes, rename your logo file to 'ic_zkp_logo.png' in res/drawable
        try {
            imgQr.setImageResource(R.drawable.ic_zkp_logo) 
        } catch (e: Exception) {
            // Fallback to a standard Android lock icon if your logo is missing
            imgQr.setImageResource(android.R.drawable.ic_lock_idle_lock) 
        }

        imgQr.setPadding(40, 40, 40, 40) // Add padding for icon
        imgQr.setBackgroundColor(Color.TRANSPARENT)
        
        // Apply Neon Cyan Glow to the Shield
        imgQr.setColorFilter(Color.parseColor("#00F0FF")) 
        imgQr.imageTintList = null

        // 🦁 Resume Animation: Start breathing again when idle
        if (breathingAnimator != null && breathingAnimator!!.isPaused) {
            breathingAnimator?.resume()
        } else if (breathingAnimator != null && !breathingAnimator!!.isRunning) {
            breathingAnimator?.start()
        }
    }

    private fun showError(message: String) {
        tvStatus.text = "❌ $message"
        lifecycleScope.launch {
            delay(ERROR_DISPLAY_DURATION_MS)
            if (!isTransmitting.get()) resetUI()
        }
    }

    private fun navigateToVerifier() {
        startActivity(Intent(this, VerifierActivity::class.java))
    }

    private fun generateSessionId() = "tx_${System.currentTimeMillis()}"

    private fun startBreathingAnimation() {
        if (breathingAnimator != null && breathingAnimator!!.isRunning) return

        val cardView = findViewById<View>(R.id.cardQrContainer)
        
        if (cardView == null) {
            Log.w(TAG, "cardQrContainer not found, skipping animation")
            return
        }

        val scaleX = PropertyValuesHolder.ofFloat(View.SCALE_X, 1.0f, 1.02f)
        val scaleY = PropertyValuesHolder.ofFloat(View.SCALE_Y, 1.0f, 1.02f)
        
        breathingAnimator = ObjectAnimator.ofPropertyValuesHolder(cardView, scaleX, scaleY).apply {
            duration = 1500
            repeatCount = ObjectAnimator.INFINITE
            repeatMode = ObjectAnimator.REVERSE
            interpolator = AccelerateDecelerateInterpolator()
            start()
        }
        
        Log.d(TAG, "Breathing animation started")
    }

    private fun setupDebugBenchControls() {
        val contentRoot = findViewById<ViewGroup>(android.R.id.content) ?: return
        val panel = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(Color.argb(220, 12, 18, 28))
            setPadding(16, 12, 16, 12)
        }

        val row = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }

        val payloadInput = EditText(this).apply {
            setText(DEFAULT_TEST_PAYLOAD_BYTES.toString())
            hint = "bytes"
            inputType = InputType.TYPE_CLASS_NUMBER
            setTextColor(Color.WHITE)
            setHintTextColor(Color.LTGRAY)
            textSize = 12f
            layoutParams = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f)
        }
        debugPayloadInput = payloadInput

        val btnChunk = Button(this).apply {
            text = "C:${TEST_CHUNK_SIZES[debugChunkSizeIndex]}"
            textSize = 11f
            setOnClickListener {
                debugChunkSizeIndex = (debugChunkSizeIndex + 1) % TEST_CHUNK_SIZES.size
                text = "C:${TEST_CHUNK_SIZES[debugChunkSizeIndex]}"
            }
        }

        val btnDelay = Button(this).apply {
            text = "D:${TEST_FRAME_DELAYS_MS[debugFrameDelayIndex]}ms"
            textSize = 11f
            setOnClickListener {
                debugFrameDelayIndex = (debugFrameDelayIndex + 1) % TEST_FRAME_DELAYS_MS.size
                text = "D:${TEST_FRAME_DELAYS_MS[debugFrameDelayIndex]}ms"
            }
        }

        val btnSendTest = Button(this).apply {
            text = "Send test payload"
            textSize = 11f
            setOnClickListener {
                if (!isTransmitting.get() && !isGeneratingProof.get()) {
                    startTestPayloadTransmission()
                } else {
                    stopTransmission()
                }
            }
        }

        val infoTv = TextView(this).apply {
            setTextColor(Color.CYAN)
            textSize = 11f
            text = "DEBUG QRBENCH ready"
        }
        debugInfoText = infoTv

        row.addView(payloadInput)
        row.addView(btnChunk)
        row.addView(btnDelay)
        panel.addView(row)
        panel.addView(btnSendTest)
        panel.addView(infoTv)

        val params = FrameLayout.LayoutParams(
            FrameLayout.LayoutParams.MATCH_PARENT,
            FrameLayout.LayoutParams.WRAP_CONTENT,
            Gravity.TOP or Gravity.CENTER_HORIZONTAL
        )
        contentRoot.addView(panel, params)
    }

    private fun startTestPayloadTransmission() {
        if (!BuildConfig.DEBUG) return
        if (!isGeneratingProof.compareAndSet(false, true)) return

        val payloadBytes = debugPayloadInput?.text?.toString()?.toIntOrNull() ?: DEFAULT_TEST_PAYLOAD_BYTES
        val chunkSize = TEST_CHUNK_SIZES[debugChunkSizeIndex]
        val frameDelayMs = TEST_FRAME_DELAYS_MS[debugFrameDelayIndex]
        activeFrameDelayMs = frameDelayMs
        sessionId = generateSessionId()
        updateUIForComputing()
        acquireWakeLock()

        proofGenerationJob = lifecycleScope.launch {
            val startTime = System.currentTimeMillis()
            val result = withContext(Dispatchers.IO) {
                val jsonResponse = fetchTestChunks(payloadBytes, chunkSize)
                    ?: return@withContext ProofGenerationResult.Failure("Test JNI unavailable", null)
                val chunks = try {
                    JSONArray(jsonResponse)
                } catch (e: JSONException) {
                    return@withContext ProofGenerationResult.Failure("Invalid test chunk JSON", e)
                }
                if (chunks.length() == 0) {
                    return@withContext ProofGenerationResult.Failure("Empty test chunks", null)
                }
                if (chunks.length() == 1 && chunks.optString(0).startsWith("Error: ")) {
                    return@withContext ProofGenerationResult.Failure(chunks.getString(0), null)
                }
                if (chunks.length() > MAX_CHUNKS) {
                    return@withContext ProofGenerationResult.Failure(
                        "Too many QR chunks: ${chunks.length()} (max $MAX_CHUNKS)", null
                    )
                }
                val sha8 = computeReassembledSha8(chunks)
                withContext(Dispatchers.Main) {
                    debugInfoText?.text = "bytes=$payloadBytes chunk=$chunkSize K=${chunks.length()} delay=${frameDelayMs}ms sha8=$sha8"
                }
                ProofGenerationResult.Success(chunks, System.currentTimeMillis() - startTime)
            }
            handleProofGenerationResult(result)
        }
    }

    private fun computeReassembledSha8(chunks: JSONArray): String {
        val ordered = arrayOfNulls<String>(chunks.length())
        for (i in 0 until chunks.length()) {
            val parts = chunks.getString(i).split("|")
            if (parts.size < 2) continue
            val header = parts[0].split("/")
            if (header.size != 2) continue
            val idx = header[0].toIntOrNull() ?: continue
            if (idx in 1..ordered.size) {
                ordered[idx - 1] = parts[1]
            }
        }
        val sb = StringBuilder()
        for (part in ordered) {
            if (part != null) sb.append(part)
        }
        val digest = MessageDigest.getInstance("SHA-256").digest(sb.toString().toByteArray(Charsets.UTF_8))
        return digest.take(4).joinToString("") { "%02x".format(it) }
    }
}
