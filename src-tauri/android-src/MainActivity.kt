package __YPM_PACKAGE__

import android.Manifest
import android.annotation.SuppressLint
import android.content.pm.PackageManager
import android.graphics.Color
import android.os.Build
import android.os.Bundle
import android.webkit.JavascriptInterface
import android.webkit.WebSettings
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsControllerCompat
import org.json.JSONObject
import java.lang.ref.WeakReference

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

  override fun onCreate(savedInstanceState: Bundle?) {
    super.onCreate(savedInstanceState)

    // 沉浸式边到边显示，前端通过 env(safe-area-inset-top/bottom) 留出状态栏与手势条安全区
    WindowCompat.setDecorFitsSystemWindows(window, false)
    @Suppress("DEPRECATION")
    run {
      window.statusBarColor = Color.TRANSPARENT
      window.navigationBarColor = Color.TRANSPARENT
    }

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

    // 返回手势/按键交由前端优先处理（关闭歌词/弹窗/返回上一页）；在顶层页面时退到后台保活播放
    onBackPressedDispatcher.addCallback(
      this,
      object : OnBackPressedCallback(true) {
        override fun handleOnBackPressed() {
          val wv = webViewRef?.get()
          if (wv == null) {
            moveTaskToBack(true)
            return
          }
          wv.evaluateJavascript(
            "(function(){try{return window.__YPM_ANDROID_BACK__?Boolean(window.__YPM_ANDROID_BACK__()):false}catch(e){return false}})()"
          ) { result ->
            if (result != "true") {
              moveTaskToBack(true)
            }
          }
        }
      }
    )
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
    webView.addJavascriptInterface(AndroidMediaBridge(this), "__YPM_ANDROID__")
  }

  override fun onDestroy() {
    if (activeWebView?.get() === webViewRef?.get()) {
      activeWebView = null
    }
    super.onDestroy()
  }

  internal fun applyStatusBarStyle(dark: Boolean) {
    runOnUiThread {
      val controller = WindowInsetsControllerCompat(window, window.decorView)
      controller.isAppearanceLightStatusBars = !dark
      controller.isAppearanceLightNavigationBars = !dark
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
