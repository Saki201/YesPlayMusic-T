package com.qier222.ypm.bridge

import org.json.JSONObject
import java.util.concurrent.atomic.AtomicBoolean

/**
 * 固定包名的 Android 无头 Rust JNI 桥接。
 *
 * 独立于 MainActivity 与 Tauri WebView，可在 `NativePlaybackService` 后台冷启动时直接加载
 * `libyesplaymusic_lib.so`、恢复 D1 播放存档并刷新未缓存曲目真实播放地址。
 */
object NativeRustBridge {
  private val loaded = AtomicBoolean(false)

  @Volatile
  private var loadErrorMessage: String? = null

  fun ensureLoaded(): Boolean {
    if (loaded.get()) return true
    synchronized(this) {
      if (loaded.get()) return true
      return try {
        System.loadLibrary("yesplaymusic_lib")
        loadErrorMessage = null
        loaded.set(true)
        true
      } catch (t: Throwable) {
        loadErrorMessage = t.message ?: t.javaClass.simpleName
        false
      }
    }
  }

  fun isLoaded(): Boolean = loaded.get()

  fun lastLoadError(): String? = loadErrorMessage

  fun init(dataDir: String, scope: String, cookie: String): JSONObject {
    if (!ensureLoaded()) {
      return errorJson("NATIVE_LIB_UNAVAILABLE: ${loadErrorMessage ?: "unknown"}")
    }
    return parseJson(nativeInit(dataDir, scope, cookie))
  }

  fun cancelInit() {
    if (loaded.get()) {
      try {
        nativeCancelInit()
      } catch (_: Throwable) {
      }
    }
  }

  fun updateSession(scope: String, cookie: String): JSONObject {
    if (!ensureLoaded()) {
      return errorJson("NATIVE_LIB_UNAVAILABLE")
    }
    return parseJson(nativeUpdateSession(scope, cookie))
  }

  fun loadCheckpoint(): JSONObject {
    if (!ensureLoaded()) {
      return errorJson("NATIVE_LIB_UNAVAILABLE")
    }
    return parseJson(nativeLoadCheckpoint())
  }

  fun saveCheckpoint(payloadJson: String): JSONObject {
    if (!ensureLoaded()) {
      return errorJson("NATIVE_LIB_UNAVAILABLE")
    }
    return parseJson(nativeSaveCheckpoint(payloadJson))
  }

  fun checkpointWriter(token: String, releaseEpoch: Long = 0L): JSONObject {
    if (!ensureLoaded()) return errorJson("NATIVE_LIB_UNAVAILABLE")
    return parseJson(nativeCheckpointWriter(token, releaseEpoch))
  }

  fun resolveTrack(
    trackId: String,
    level: String = "exhigh",
    fallbackBr: String = "320000",
    realIp: String? = null,
    entryId: Long? = null,
    includeMetadata: Boolean = false,
    metadataOnly: Boolean = false
  ): JSONObject {
    if (!ensureLoaded()) {
      return errorJson("NATIVE_LIB_UNAVAILABLE")
    }
    val req = JSONObject()
      .put("trackId", trackId)
      .put("level", level)
      .put("fallbackBr", fallbackBr)
      .put("includeMetadata", includeMetadata)
      .put("metadataOnly", metadataOnly)
    if (entryId != null && entryId > 0L) {
      req.put("entryId", entryId)
    }
    if (!realIp.isNullOrBlank()) {
      req.put("realIp", realIp)
    }
    return parseJson(nativeResolveTrack(req.toString()))
  }

  fun shutdown() {
    if (loaded.get()) {
      try {
        nativeShutdown()
      } catch (_: Throwable) {
      }
    }
  }

  private fun parseJson(raw: String?): JSONObject {
    if (raw.isNullOrBlank()) return errorJson("EMPTY_BRIDGE_RESPONSE")
    return try {
      JSONObject(raw)
    } catch (_: Throwable) {
      errorJson("INVALID_BRIDGE_RESPONSE")
    }
  }

  private fun errorJson(code: String): JSONObject =
    JSONObject().put("ok", false).put("error", code)

  @JvmStatic
  private external fun nativeInit(dataDir: String, scope: String, cookie: String): String

  @JvmStatic
  private external fun nativeCancelInit()

  @JvmStatic
  private external fun nativeUpdateSession(scope: String, cookie: String): String

  @JvmStatic
  private external fun nativeLoadCheckpoint(): String

  @JvmStatic
  private external fun nativeSaveCheckpoint(payloadJson: String): String

  @JvmStatic
  private external fun nativeCheckpointWriter(token: String, releaseEpoch: Long): String

  @JvmStatic
  private external fun nativeResolveTrack(reqJson: String): String

  @JvmStatic
  private external fun nativeShutdown()
}
