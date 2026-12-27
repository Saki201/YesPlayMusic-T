package __YPM_PACKAGE__

import android.Manifest
import android.annotation.SuppressLint
import android.content.ContentValues
import android.content.pm.PackageManager
import android.graphics.Color
import android.media.MediaScannerConnection
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.MediaStore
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
import java.io.File
import java.lang.ref.WeakReference
import kotlin.math.ceil

class MainActivity : TauriActivity() {

  companion object {
    private const val REQ_POST_NOTIFICATIONS = 1001
    private const val REQ_READ_AUDIO = 1002
    private const val REQ_WRITE_STORAGE = 1003
    private const val PREFS_PUBLISH_RECEIPTS = "ypm_android_publish_receipts"
    private val EXT_TO_MIME = mapOf(
      "mp3" to "audio/mpeg",
      "flac" to "audio/flac",
      "m4a" to "audio/mp4",
      "mp4" to "audio/mp4",
      "ogg" to "audio/ogg",
      "opus" to "audio/opus",
      "wav" to "audio/wav",
      "aac" to "audio/aac"
    )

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

    fun dispatchNativeEvent(payloadJson: String) {
      val wv = activeWebView?.get() ?: return
      val safeJson = JSONObject.quote(payloadJson)
      val js = "try{window.__YPM_ANDROID_NATIVE_EVENT__&&window.__YPM_ANDROID_NATIVE_EVENT__($safeJson)}catch(e){console.error('[android-native-event]',e)}"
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
    NativePlaybackService.initializeProfileMutationGate(applicationContext)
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
    ) = updatePlayback(title, artist, album, coverUrl, playing, positionMs, durationMs, false)

    @JavascriptInterface
    fun updatePlayback(
      title: String,
      artist: String,
      album: String,
      coverUrl: String,
      playing: Boolean,
      positionMs: Long,
      durationMs: Long,
      forceSync: Boolean
    ) {
      MediaPlaybackService.update(
        activity.applicationContext,
        title = title,
        artist = artist,
        album = album,
        coverUrl = coverUrl,
        playing = playing,
        positionMs = positionMs,
        durationMs = durationMs,
        forceSync = forceSync
      )
    }

    @JavascriptInterface
    fun stopService() {
      MediaPlaybackService.stop(activity.applicationContext)
    }

    @JavascriptInterface
    fun getNativeAudioCapabilities(): String {
      return NativePlaybackService.capabilitiesJson(activity.applicationContext).toString()
    }

    @JavascriptInterface
    fun syncAuthProfile(scope: String, cookie: String): Boolean =
      NativePlaybackService.syncAuthProfile(activity.applicationContext, scope, cookie)

    @JavascriptInterface
    fun revokeAuthProfile(): Boolean =
      NativePlaybackService.revokeAuthProfile(activity.applicationContext)

    @JavascriptInterface
    fun nativeSyncQueue(queueJson: String): Boolean =
      NativePlaybackService.syncQueue(activity.applicationContext, queueJson)

    @JavascriptInterface
    fun nativePrepare(reqJson: String): String {
      return NativePlaybackService.prepare(activity.applicationContext, reqJson).toString()
    }

    @JavascriptInterface
    fun nativeStart(slotId: String): String {
      return NativePlaybackService.start(activity.applicationContext, slotId).toString()
    }

    @JavascriptInterface
    fun nativePause(slotId: String): String {
      return NativePlaybackService.pause(slotId).toString()
    }

    @JavascriptInterface
    fun nativeSeek(slotId: String, positionMs: Long, seekSeq: Long): String {
      return NativePlaybackService.seek(slotId, positionMs, seekSeq).toString()
    }

    @JavascriptInterface
    fun nativeSetGain(slotId: String, volume: Float, muted: Boolean) {
      NativePlaybackService.setGain(slotId, volume, muted)
    }

    @JavascriptInterface
    fun nativeReadSpectrum(slotId: String): String? = NativePlaybackService.readSpectrum(slotId)

    @JavascriptInterface
    fun nativeGetSnapshot(): String {
      return NativePlaybackService.snapshotJson(activity.applicationContext).toString()
    }

    @JavascriptInterface
    fun nativeDispose(slotId: String): Boolean =
      NativePlaybackService.dispose(activity.applicationContext, slotId.takeIf { it.isNotBlank() })

    @JavascriptInterface
    fun auditLocalUriPermission(uri: String): String {
      val audit = AndroidProfileVault.auditLocalAccess(activity.applicationContext, uri)
      return JSONObject()
        .put("readable", audit.readable)
        .put("code", audit.code)
        .toString()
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

    /**
     * 将应用私有目录（与 Tauri PathPlugin.getConfigDir 对齐的 `<dataDir>/downloads` 内的白名单音频）
     * 原子且幂等地发布至系统公共音乐目录：
     * - 严格校验 canonicalPath 位于 `<dataDir>/downloads/` 内，且根据真实文件扩展名强制绑定合法 MIME；
     * - 借助 `publishToken` 本地持久化回执，崩溃重启续发时自动复核已有条目并返回既有 URI，杜绝重复入库；
     * - Android 10+ (API 29+)：MediaStore + IS_PENDING 事务，严格校验 update 返回行数，失败自动 delete；
     * - Android 9 及以下：校验 WRITE_EXTERNAL_STORAGE 权限后以 `createNewFile()`（原子 O_CREAT|O_EXCL）
     *   禁止覆盖创建目标文件，候选耗尽直接报错。
     */
    @JavascriptInterface
    fun publishAudioToMediaStore(
      sourcePath: String,
      relativeSubDir: String,
      displayName: String,
      mimeType: String,
      publishToken: String = ""
    ): String {
      val appDataRoot = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N) {
        activity.applicationContext.dataDir
      } else {
        File(activity.applicationContext.applicationInfo.dataDir)
      }
      val allowedRoot = try {
        File(appDataRoot, "downloads").canonicalFile
      } catch (_: Throwable) {
        return JSONObject().put("ok", false).put("error", "无法定位私有下载目录").toString()
      }
      val canonSrc = try {
        File(sourcePath).canonicalFile
      } catch (_: Throwable) {
        return JSONObject().put("ok", false).put("error", "非法源文件路径").toString()
      }
      val allowedPrefix = allowedRoot.path.trimEnd(File.separatorChar) + File.separator
      if (!canonSrc.path.startsWith(allowedPrefix)) {
        return JSONObject().put("ok", false).put("error", "安全拦截：仅允许发布下载目录内的音频文件").toString()
      }
      if (!canonSrc.isFile || !canonSrc.canRead()) {
        return JSONObject().put("ok", false).put("error", "源文件不存在或不可读").toString()
      }
      val srcExt = canonSrc.extension.lowercase()
      val canonicalMime = EXT_TO_MIME[srcExt]
        ?: return JSONObject().put("ok", false).put("error", "安全拦截：不支持的文件扩展名 .$srcExt").toString()
      // 忽略调用方不匹配的伪造 MIME，强制与源文件扩展名严格对应
      val _ignoredCallerMime = mimeType

      // 预写幂等回执（WAL）：发布前落盘待提交 URI/路径，提交后再标记 committed=true；
      // 若在 MediaStore IS_PENDING=0 或旧版写盘完成但回执未更新前崩溃，重启复查即可识别原条目，杜绝重复入库
      val cleanToken = publishToken.trim()
      val receiptPrefs = activity.applicationContext.getSharedPreferences(
        PREFS_PUBLISH_RECEIPTS,
        android.content.Context.MODE_PRIVATE
      )
      val srcLen = canonSrc.length()

      fun saveReceiptChecked(uriStr: String, displayPathStr: String, committed: Boolean): Boolean {
        if (cleanToken.isEmpty()) return true
        return try {
          val all = receiptPrefs.all
          val editor = receiptPrefs.edit()
          if (all.size > 200) {
            all.keys.take(all.size - 150).forEach { editor.remove(it) }
          }
          editor.putString(
            cleanToken,
            JSONObject()
              .put("uri", uriStr)
              .put("displayPath", displayPathStr)
              .put("expectedSize", srcLen)
              .put("committed", committed)
              .toString()
          )
          editor.commit()
        } catch (_: Throwable) {
          false
        }
      }

      if (cleanToken.isNotEmpty()) {
        val existingRaw = receiptPrefs.getString(cleanToken, null)
        if (!existingRaw.isNullOrBlank()) {
          try {
            val rec = JSONObject(existingRaw)
            val prevUri = rec.optString("uri", "")
            val prevPath = rec.optString("displayPath", "")
            val prevCommitted = rec.optBoolean("committed", false)
            if (prevUri.isNotEmpty()) {
              if (prevUri.startsWith("content://") && Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                val parsedUri = android.net.Uri.parse(prevUri)
                var rowFound = false
                var isPending = 1
                try {
                  activity.applicationContext.contentResolver.query(
                    parsedUri,
                    arrayOf(MediaStore.MediaColumns.IS_PENDING),
                    null,
                    null,
                    null
                  )?.use { cursor ->
                    if (cursor.moveToFirst()) {
                      rowFound = true
                      val idx = cursor.getColumnIndex(MediaStore.MediaColumns.IS_PENDING)
                      if (idx >= 0) isPending = cursor.getInt(idx)
                    }
                  }
                } catch (_: Throwable) {
                }
                if (rowFound && (prevCommitted || isPending == 0)) {
                  if (!prevCommitted) {
                    saveReceiptChecked(prevUri, prevPath, true)
                  }
                  return JSONObject()
                    .put("ok", true)
                    .put("uri", prevUri)
                    .put("displayPath", prevPath)
                    .toString()
                } else if (rowFound && isPending != 0) {
                  // 上次崩溃在写入半途（IS_PENDING 仍为 1）：先清理半成品再重发
                  try {
                    activity.applicationContext.contentResolver.delete(parsedUri, null, null)
                  } catch (_: Throwable) {
                  }
                }
              } else {
                val prevFile = File(prevUri)
                if (prevFile.isFile) {
                  val expectedSize = rec.optLong("expectedSize", srcLen)
                  if (prevCommitted || (expectedSize > 0 && prevFile.length() == expectedSize)) {
                    if (!prevCommitted) {
                      MediaScannerConnection.scanFile(
                        activity.applicationContext,
                        arrayOf(prevFile.absolutePath),
                        arrayOf(canonicalMime),
                        null
                      )
                      saveReceiptChecked(prevUri, prevPath, true)
                    }
                    return JSONObject()
                      .put("ok", true)
                      .put("uri", prevUri)
                      .put("displayPath", prevPath)
                      .toString()
                  } else {
                    // 半成品文件：删除后再重发
                    prevFile.delete()
                  }
                }
              }
            }
          } catch (_: Throwable) {
          }
        }
      }

      val safeSub = relativeSubDir
        .split('/', '\\')
        .map { it.trim().replace(Regex("[<>:\"|?*\\x00-\\x1f]"), "_") }
        .filter { it.isNotEmpty() && it != "." && it != ".." }
        .joinToString("/")
      var safeName = displayName.trim().replace(Regex("[<>:\"/\\\\|?*\\x00-\\x1f]"), "_")
      if (safeName.isEmpty() || safeName == "." || safeName == "..") {
        return JSONObject().put("ok", false).put("error", "目标文件名为空").toString()
      }
      if (!safeName.lowercase().endsWith(".$srcExt")) {
        safeName = "$safeName.$srcExt"
      }

      return try {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
          val resolver = activity.applicationContext.contentResolver
          val relPath = if (safeSub.isEmpty()) {
            "${Environment.DIRECTORY_MUSIC}/YesPlayMusic-T/"
          } else {
            "${Environment.DIRECTORY_MUSIC}/YesPlayMusic-T/$safeSub/"
          }
          val values = ContentValues().apply {
            put(MediaStore.MediaColumns.DISPLAY_NAME, safeName)
            put(MediaStore.MediaColumns.MIME_TYPE, canonicalMime)
            put(MediaStore.MediaColumns.RELATIVE_PATH, relPath)
            put(MediaStore.MediaColumns.IS_PENDING, 1)
          }
          val uri = resolver.insert(MediaStore.Audio.Media.EXTERNAL_CONTENT_URI, values)
            ?: return JSONObject().put("ok", false).put("error", "MediaStore 创建条目失败").toString()
          val displayPath = "$relPath$safeName"
          try {
            // WAL 预写：在 IS_PENDING=1 且提交公开前必须落盘回执，commit 失败立刻删除待提交条目
            if (!saveReceiptChecked(uri.toString(), displayPath, false)) {
              throw IllegalStateException("持久化媒体库发布回执失败")
            }
            resolver.openOutputStream(uri)?.use { out ->
              canonSrc.inputStream().use { inp -> inp.copyTo(out) }
              out.flush()
            } ?: throw IllegalStateException("无法打开 MediaStore 输出流")
            val done = ContentValues().apply {
              put(MediaStore.MediaColumns.IS_PENDING, 0)
            }
            val updated = resolver.update(uri, done, null, null)
            if (updated <= 0) {
              throw IllegalStateException("MediaStore 提交 IS_PENDING 失败")
            }
            saveReceiptChecked(uri.toString(), displayPath, true)
            JSONObject()
              .put("ok", true)
              .put("uri", uri.toString())
              .put("displayPath", displayPath)
              .toString()
          } catch (e: Throwable) {
            try {
              resolver.delete(uri, null, null)
            } catch (_: Throwable) {
            }
            JSONObject().put("ok", false).put("error", e.message ?: "MediaStore 写入失败").toString()
          }
        } else {
          if (ContextCompat.checkSelfPermission(
              activity,
              Manifest.permission.WRITE_EXTERNAL_STORAGE
            ) != PackageManager.PERMISSION_GRANTED
          ) {
            activity.runOnUiThread {
              ActivityCompat.requestPermissions(
                activity,
                arrayOf(Manifest.permission.WRITE_EXTERNAL_STORAGE),
                REQ_WRITE_STORAGE
              )
            }
            return JSONObject()
              .put("ok", false)
              .put("error", "缺少外部存储写入权限，请在授权后点击重试")
              .toString()
          }
          @Suppress("DEPRECATION")
          val musicRoot = Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_MUSIC)
          val baseDir = File(musicRoot, "YesPlayMusic-T")
          val targetDir = if (safeSub.isEmpty()) baseDir else File(baseDir, safeSub)
          targetDir.mkdirs()
          val canonBase = baseDir.canonicalFile
          val canonTarget = targetDir.canonicalFile
          if (canonTarget != canonBase &&
            !canonTarget.path.startsWith(canonBase.path.trimEnd(File.separatorChar) + File.separator)
          ) {
            return JSONObject().put("ok", false).put("error", "目标目录超出公共音乐目录范围").toString()
          }
          val dot = safeName.lastIndexOf('.')
          val stem = if (dot > 0) safeName.substring(0, dot) else safeName
          val extPart = if (dot > 0) safeName.substring(dot) else ""
          var claimedDest: File? = null
          for (idx in 0..999) {
            val candName = if (idx == 0) safeName else "$stem (${idx + 1})$extPart"
            val cand = File(canonTarget, candName)
            if (cand.createNewFile()) {
              claimedDest = cand
              break
            }
          }
          val dest = claimedDest
            ?: return JSONObject().put("ok", false).put("error", "同名音频文件数量超过上限").toString()
          try {
            // WAL 预写：在写入数据前同步持久化目标路径与预期字节数，失败立即清理空占位文件
            if (!saveReceiptChecked(dest.absolutePath, dest.absolutePath, false)) {
              throw IllegalStateException("持久化发布回执失败")
            }
            dest.outputStream().use { out ->
              canonSrc.inputStream().use { inp -> inp.copyTo(out) }
              out.fd.sync()
            }
          } catch (e: Throwable) {
            dest.delete()
            throw e
          }
          MediaScannerConnection.scanFile(
            activity.applicationContext,
            arrayOf(dest.absolutePath),
            arrayOf(canonicalMime),
            null
          )
          saveReceiptChecked(dest.absolutePath, dest.absolutePath, true)
          JSONObject()
            .put("ok", true)
            .put("uri", dest.absolutePath)
            .put("displayPath", dest.absolutePath)
            .toString()
        }
      } catch (e: Throwable) {
        JSONObject().put("ok", false).put("error", e.message ?: "发布到系统媒体库失败").toString()
      }
    }
  }
}
