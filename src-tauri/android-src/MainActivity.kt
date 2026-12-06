package __YPM_PACKAGE__

import android.Manifest
import android.annotation.SuppressLint
import android.content.pm.PackageManager
import android.graphics.Color
import android.os.Build
import android.os.Bundle
import android.view.HapticFeedbackConstants
import android.webkit.JavascriptInterface
import android.webkit.WebSettings
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import org.json.JSONObject
import java.lang.ref.WeakReference
import kotlin.math.ceil

class MainActivity : TauriActivity() {

  companion object {
    private const val REQ_POST_NOTIFICATIONS = 1001
    private const val REQ_READ_AUDIO = 1002

    @Volatile
    private var activeWebView: WeakReference<WebView>? = null

    fun dispatchCommand(cmd: String, arg: String = "") {
      val wv = activeWebView?.get() ?: return
      val safeCmd = JSONObject.quote(cmd)
      val safeArg = JSONObject.quote(arg)
      val js = "try{window.__YPM_ANDROID_CMD__&&window.__YPM_ANDROID_CMD__($safeCmd,$safeArg)}catch(e){console.error('[android-cmd]',e)}"
      wv.post {
        try {
          wv.evaluateJavascript(js, null)
        } catch (_: Throwable) {
        }
      }
    }
  }

  override val handleBackNavigation: Boolean = false

  private var webViewRef: WeakReference<WebView>? = null

  // 始终置顶于 Tauri 2.13 内置 AppPlugin 回调之上：优先交由前端关闭弹窗/队列/全屏播放页，再处理路由回退与退后台保活
  private val ypmBackCallback = object : OnBackPressedCallback(true) {
    override fun handleOnBackPressed() {
      val wv = webViewRef?.get()
      if (wv == null) {
        moveTaskToBack(true)
        return
      }
      wv.evaluateJavascript(
        "(function(){try{return window.__YPM_ANDROID_BACK__?Boolean(window.__YPM_ANDROID_BACK__()):false}catch(e){return false}})()"
      ) { result ->
        if (result?.trim() != "true") {
          runOnUiThread { moveTaskToBack(true) }
        }
      }
    }
  }

  private fun ensureTopBackCallback() {
    runOnUiThread {
      ypmBackCallback.remove()
      onBackPressedDispatcher.addCallback(this, ypmBackCallback)
    }
  }

  @Volatile
  private var safeTopDp: Int = 0

  @Volatile
  private var safeBottomDp: Int = 0

  override fun onCreate(savedInstanceState: Bundle?) {
    super.onCreate(savedInstanceState)

    // 沉浸式边到边显示，并实时读取系统状态栏/挖孔屏/手势导航条真实像素，注入前端 CSS 变量
    WindowCompat.setDecorFitsSystemWindows(window, false)
    @Suppress("DEPRECATION")
    run {
      window.statusBarColor = Color.TRANSPARENT
      window.navigationBarColor = Color.TRANSPARENT
    }
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
      window.isNavigationBarContrastEnforced = false
    }

    ViewCompat.setOnApplyWindowInsetsListener(window.decorView) { view, insets ->
      val bars = insets.getInsets(
        WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()
      )
      val density = resources.displayMetrics.density.coerceAtLeast(1f)
      val topDp = ceil(bars.top / density).toInt().coerceAtLeast(0)
      val bottomDp = ceil(bars.bottom / density).toInt().coerceAtLeast(0)
      if (topDp != safeTopDp || bottomDp != safeBottomDp) {
        safeTopDp = topDp
        safeBottomDp = bottomDp
        pushSafeInsetsToWebView()
      }
      ViewCompat.onApplyWindowInsets(view, insets)
    }
    ViewCompat.requestApplyInsets(window.decorView)

    // Android 13+ 请求通知权限（用于媒体播放前台服务通知栏与锁屏控制）
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
      if (ContextCompat.checkSelfPermission(
          this,
          Manifest.permission.POST_NOTIFICATIONS
        ) != PackageManager.PERMISSION_GRANTED
      ) {
        ActivityCompat.requestPermissions(
          this,
          arrayOf(Manifest.permission.POST_NOTIFICATIONS),
          REQ_POST_NOTIFICATIONS
        )
      }
    }

    ensureTopBackCallback()
  }

  override fun onWebViewHistoryChanged(webView: WebView) {
    super.onWebViewHistoryChanged(webView)
    // Tauri AppPlugin 会在历史变化时重新启用自带的返回回调，确保自研回调始终位于 LIFO 栈顶
    ensureTopBackCallback()
  }

  @SuppressLint("SetJavaScriptEnabled")
  override fun onWebViewCreate(webView: WebView) {
    super.onWebViewCreate(webView)
    webViewRef = WeakReference(webView)
    activeWebView = WeakReference(webView)

    // 允许自动切歌/无缝播放，不因缺少用户手势而被 Android WebView 拦截 audio.play()
    webView.settings.mediaPlaybackRequiresUserGesture = false
    webView.settings.domStorageEnabled = true
    webView.settings.mixedContentMode = WebSettings.MIXED_CONTENT_COMPATIBILITY_MODE
    webView.settings.textZoom = 100
    webView.overScrollMode = WebView.OVER_SCROLL_NEVER
    webView.addJavascriptInterface(AndroidMediaBridge(this), "__YPM_ANDROID__")

    // 确保在 AppPlugin.load(webView) 之后仍位于返回调度栈顶
    ensureTopBackCallback()
    webView.post {
      ensureTopBackCallback()
      pushSafeInsetsToWebView()
    }
    webView.postDelayed({
      ensureTopBackCallback()
      pushSafeInsetsToWebView()
    }, 450L)
    webView.postDelayed({ pushSafeInsetsToWebView() }, 1500L)
  }

  override fun onDestroy() {
    if (activeWebView?.get() === webViewRef?.get()) {
      activeWebView = null
    }
    super.onDestroy()
  }

  private fun pushSafeInsetsToWebView() {
    val wv = webViewRef?.get() ?: return
    val top = safeTopDp
    val bottom = safeBottomDp
    val js = "try{window.__YPM_APPLY_INSETS__&&window.__YPM_APPLY_INSETS__($top,$bottom)}catch(e){}"
    wv.post {
      try {
        wv.evaluateJavascript(js, null)
      } catch (_: Throwable) {
      }
    }
  }

  internal fun applyStatusBarStyle(dark: Boolean) {
    runOnUiThread {
      val controller = WindowInsetsControllerCompat(window, window.decorView)
      controller.isAppearanceLightStatusBars = !dark
      controller.isAppearanceLightNavigationBars = !dark
    }
  }

  internal fun performHaptic(kind: String) {
    runOnUiThread {
      val view = webViewRef?.get() ?: window.decorView
      val code = when (kind) {
        "heavy" -> HapticFeedbackConstants.LONG_PRESS
        "medium" -> HapticFeedbackConstants.VIRTUAL_KEY
        else -> HapticFeedbackConstants.CLOCK_TICK
      }
      try {
        view.performHapticFeedback(code)
      } catch (_: Throwable) {
      }
    }
  }

  internal fun requestLocalAudioPermission() {
    runOnUiThread {
      val perm = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
        Manifest.permission.READ_MEDIA_AUDIO
      } else {
        Manifest.permission.READ_EXTERNAL_STORAGE
      }
      if (ContextCompat.checkSelfPermission(this, perm) != PackageManager.PERMISSION_GRANTED) {
        ActivityCompat.requestPermissions(this, arrayOf(perm), REQ_READ_AUDIO)
      }
    }
  }

  private class AndroidMediaBridge(private val activity: MainActivity) {
    @JavascriptInterface
    fun updatePlayback(
      title: String,
      artist: String,
      album: String,
      coverUrl: String,
      playing: Boolean,
      positionMs: Long,
      durationMs: Long
    ) {
      MediaPlaybackService.update(
        activity.applicationContext,
        title = title,
        artist = artist,
        album = album,
        coverUrl = coverUrl,
        playing = playing,
        positionMs = positionMs,
        durationMs = durationMs
      )
    }

    @JavascriptInterface
    fun stopService() {
      MediaPlaybackService.stop(activity.applicationContext)
    }

    @JavascriptInterface
    fun setStatusBarStyle(dark: Boolean) {
      activity.applyStatusBarStyle(dark)
    }

    @JavascriptInterface
    fun haptic(kind: String) {
      activity.performHaptic(kind)
    }

    @JavascriptInterface
    fun getSafeInsets(): String {
      return JSONObject()
        .put("top", activity.safeTopDp)
        .put("bottom", activity.safeBottomDp)
        .toString()
    }

    @JavascriptInterface
    fun requestAudioPermission() {
      activity.requestLocalAudioPermission()
    }

    @JavascriptInterface
    fun moveToBackground() {
      activity.runOnUiThread { activity.moveTaskToBack(true) }
    }

    @JavascriptInterface
    fun getPlatformInfo(): String {
      return JSONObject()
        .put("os", "android")
        .put("sdkInt", Build.VERSION.SDK_INT)
        .put("model", Build.MODEL ?: "")
        .toString()
    }
  }
}
