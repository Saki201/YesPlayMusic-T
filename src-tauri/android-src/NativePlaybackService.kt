package __YPM_PACKAGE__

import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.media.AudioDeviceInfo
import android.media.AudioManager
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import androidx.annotation.OptIn
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.Format
import androidx.media3.common.ForwardingPlayer
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.DefaultRenderersFactory
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.audio.AudioSink
import androidx.media3.exoplayer.audio.ForwardingAudioSink
import androidx.media3.session.MediaSession
import androidx.media3.session.MediaSessionService
import com.google.common.util.concurrent.ListenableFuture
import com.google.common.util.concurrent.SettableFuture
import com.qier222.ypm.bridge.NativeRustBridge
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject
import java.nio.ByteBuffer
import java.util.Locale
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.FutureTask
import java.util.concurrent.TimeoutException
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong

/**
 * A1 Android 原生 Media3 + ExoPlayer 独立后台播放服务。
 *
 * 严格遵循 ARCHITECTURE.md 第 6.3 / 6.4 节与 AND-01 / AND-02 要求：
 * - 独立于 MainActivity 与 WebView 运行：锁屏或 Activity 销毁后，由自身 `ExoPlayer`、`MediaSession`
 *   及 `NativeRustBridge` 无头内核独立完成未缓存曲目 URL 刷新、续播与通知栏更新；
 * - 单一焦点与单会话路径：仅在切换至原生模式启动后激活 Media3 会话并接管 AudioFocus + BecomingNoisy，
 *   交接前停用 HTML 兼容服务 `MediaPlaybackService`；切回 HTML 时彻底释放播放器、焦点与会话；
 * - 协调器单一后继计划：仅向 ExoPlayer 暴露唯一已批准的后继曲目，由 `onMediaItemTransition` 消费计划，
 *   所有系统/通知栏/线控/应用指令经 `ForwardingPlayer` 汇聚到同一命令规则，杜绝重复切歌。
 */
@OptIn(UnstableApi::class)
class NativePlaybackService : MediaSessionService() {

  companion object {
    private const val ACTION_BOOT_NATIVE = "__YPM_PACKAGE__.ACTION_MEDIA3_BOOT"

    @Volatile
    private var activeInstance: NativePlaybackService? = null

    private val coordinator = AndroidPlaybackCoordinator()
    private val sharedIo = Executors.newSingleThreadExecutor { r ->
      Thread(r, "ypm-android-media3-io").apply { isDaemon = true }
    }
    private val mainHandler = Handler(Looper.getMainLooper())
    private val rustReady = AtomicBoolean(false)
    private val profileReady = AtomicBoolean(false)
    private val profileMutationMonitor = Any()
    private val profileGateMonitor = Any()
    private var profileMutationInProgress = false
    private val checkpointRevision = AtomicLong(10_000L)
    private val profileGeneration = AtomicLong()
    // 仅由 sharedIo 读写。D1 确认写入后，后续进度更新只传 state。
    private var savedLayout: JSONObject? = null
    @Volatile
    private var checkpointToken: String? = null
    @Volatile
    private var checkpointWriterEpoch: Long? = null

    private val bootLock = Any()
    @Volatile private var serviceReadyLatch: CountDownLatch? = null

    fun initializeProfileMutationGate(context: Context) {
      synchronized(profileGateMonitor) {
        if (!profileMutationInProgress) {
          profileReady.set(!AndroidProfileVault.hasPendingProfileMutation(context.applicationContext))
        }
      }
    }

    private fun profilePlaybackReady(context: Context): Boolean {
      if (AndroidProfileVault.hasPendingProfileMutation(context.applicationContext)) {
        profileReady.set(false)
        return false
      }
      return profileReady.get()
    }

    fun capabilitiesJson(context: Context): JSONObject {
      val libLoaded = NativeRustBridge.ensureLoaded()
      val unavailableReason = nativePlaybackUnavailableReason(profilePlaybackReady(context), libLoaded)
      return JSONObject()
        .put("backend", "android-media3-exoplayer")
        .put("available", unavailableReason == null)
        .put("unavailableReason", unavailableReason ?: JSONObject.NULL)
        .put("mode", "media3-audiotrack")
        .put("seek", true)
        .put("eq", false)
        .put("normalization", false)
        .put("deviceSelect", false)
        .put("deviceHotplugPause", true)
        .put("exclusive", false)
        .put("bitPerfect", false)
        .put("headlessRustLoaded", libLoaded)
        .put("headlessRustError", NativeRustBridge.lastLoadError() ?: JSONObject.NULL)
        .put(
          "supportedFormats",
          JSONArray(listOf("mp3", "flac", "aac", "m4a", "wav", "ogg", "opus"))
        )
    }

    @Synchronized
    private fun ensureHeadlessRust(context: Context, allowProfileSync: Boolean = false): Boolean {
      val appCtx = context.applicationContext
      val mutationPending = AndroidProfileVault.hasPendingProfileMutation(appCtx)
      if (!headlessRustInitializationAllowed(profileReady.get(), mutationPending, allowProfileSync)) {
        profileReady.set(false)
        return false
      }
      if (rustReady.get()) return true
      val generation = profileGeneration.get()
      val dataDir = AndroidProfileVault.appDataRoot(appCtx).absolutePath
      val profile = AndroidProfileVault.load(appCtx)
      val scope = profile?.scope ?: "guest"
      val cookie = profile?.cookie ?: ""
      val res = NativeRustBridge.init(dataDir, scope, cookie)
      if (res.optBoolean("ok", false) && generation == profileGeneration.get()) {
        rustReady.set(true)
        val data = res.getJSONObject("data")
        checkpointToken = data.getString("token")
        checkpointWriterEpoch = null
        val cp = data.optJSONObject("checkpoint")
        if (cp != null) coordinator.restoreCheckpointIfEmpty(cp)
        return true
      }
      return false
    }

    fun syncAuthProfile(context: Context, scope: String, cookie: String): Boolean =
      withProfileMutationGate {
        val appCtx = context.applicationContext
        if (!AndroidProfileVault.beginProfileMutation(appCtx)) {
          suspendNativePlayback()
          // 持久门闩不可写时，先停掉内存会话，再尽力清除存档中的旧授权。
          AndroidProfileVault.revoke(appCtx)
          return@withProfileMutationGate false
        }

        val generation = profileGeneration.incrementAndGet()
        NativeRustBridge.cancelInit()
        val previousScope = AndroidProfileVault.load(appCtx)?.scope ?: "guest"
        if (previousScope != scope) {
          coordinator.clearSession()
          stopActivePlaybackService()
        }
        if (!AndroidProfileVault.save(appCtx, scope, cookie)) {
          suspendNativePlayback()
          return@withProfileMutationGate false
        }

        val updated = runProfileIoBlocking {
          if (generation != profileGeneration.get()) return@runProfileIoBlocking false
          if (rustReady.get() || NativeRustBridge.isLoaded()) {
            savedLayout = null
            val result = NativeRustBridge.updateSession(scope, cookie)
            if (result.optBoolean("ok")) {
              val token = result.getJSONObject("data").getString("token")
              if (checkpointToken != token) checkpointWriterEpoch = null
              checkpointToken = token
              rustReady.set(true)
              if (coordinator.snapshot().activeSlotId != null && checkpointWriterEpoch == null) {
                claimCheckpointWriter(appCtx)
              }
              true
            } else if (result.optString("error") == "NOT_INITIALIZED") {
              rustReady.set(false)
              ensureHeadlessRust(appCtx, allowProfileSync = true)
            } else {
              false
            }
          } else {
            ensureHeadlessRust(appCtx, allowProfileSync = true)
          }
        }
        if (generation != profileGeneration.get() ||
          !AndroidProfileVault.finishProfileMutation(
            appCtx,
            vaultUpdated = true,
            rustSessionUpdated = updated == true
          )
        ) {
          suspendNativePlayback()
          return@withProfileMutationGate false
        }
        profileReady.set(true)
        true
      }

    fun revokeAuthProfile(context: Context): Boolean =
      withProfileMutationGate {
        val appCtx = context.applicationContext
        if (!AndroidProfileVault.beginProfileMutation(appCtx)) {
          suspendNativePlayback()
          AndroidProfileVault.revoke(appCtx)
          return@withProfileMutationGate false
        }

        val generation = profileGeneration.incrementAndGet()
        NativeRustBridge.cancelInit()
        coordinator.clearSession()
        stopActivePlaybackService()
        if (!AndroidProfileVault.revoke(appCtx)) {
          suspendNativePlayback()
          return@withProfileMutationGate false
        }

        val updated = runProfileIoBlocking {
          if (generation != profileGeneration.get()) return@runProfileIoBlocking false
          savedLayout = null
          if (NativeRustBridge.isLoaded()) {
            val result = NativeRustBridge.updateSession("guest", "")
            if (result.optBoolean("ok")) {
              checkpointToken = result.optJSONObject("data")?.optString("token")
              checkpointWriterEpoch = null
              rustReady.set(true)
              true
            } else if (result.optString("error") == "NOT_INITIALIZED") {
              rustReady.set(false)
              ensureHeadlessRust(appCtx, allowProfileSync = true)
            } else {
              false
            }
          } else {
            rustReady.set(false)
            ensureHeadlessRust(appCtx, allowProfileSync = true)
          }
        }
        if (generation != profileGeneration.get() ||
          !AndroidProfileVault.finishProfileMutation(
            appCtx,
            vaultUpdated = true,
            rustSessionUpdated = updated == true
          )
        ) {
          suspendNativePlayback()
          return@withProfileMutationGate false
        }
        profileReady.set(true)
        true
      }

    private fun withProfileMutationGate(block: () -> Boolean): Boolean =
      synchronized(profileMutationMonitor) {
        synchronized(profileGateMonitor) {
          profileMutationInProgress = true
          profileReady.set(false)
        }
        try {
          block()
        } finally {
          synchronized(profileGateMonitor) {
            profileMutationInProgress = false
          }
        }
      }

    private fun suspendNativePlayback() {
      profileReady.set(false)
      profileGeneration.incrementAndGet()
      rustReady.set(false)
      checkpointToken = null
      checkpointWriterEpoch = null
      savedLayout = null
      NativeRustBridge.cancelInit()
      NativeRustBridge.shutdown()
      coordinator.clearSession()
      stopActivePlaybackService()
    }

    private fun stopActivePlaybackService() {
      val service = activeInstance ?: return
      runOnMainBlocking {
        if (activeInstance === service) {
          service.releaseOutput()
          service.stopSelf()
        }
      }
    }

    private fun <T> runProfileIoBlocking(block: () -> T): T? {
      val task = FutureTask<T> { block() }
      try {
        sharedIo.execute(task)
      } catch (_: Throwable) {
        return null
      }
      var interrupted = false
      var completed = false
      var result: T? = null
      try {
        while (!completed) {
          try {
            result = task.get()
            completed = true
          } catch (_: InterruptedException) {
            interrupted = true
          } catch (_: java.util.concurrent.ExecutionException) {
            completed = true
          }
        }
      } finally {
        if (interrupted) Thread.currentThread().interrupt()
      }
      return result
    }

    fun syncQueue(context: Context, queueJson: String): Boolean {
      if (!profilePlaybackReady(context)) return false
      try {
        if (!coordinator.syncQueueFromJson(JSONObject(queueJson))) return false
      } catch (_: JSONException) {
        return false
      } catch (_: IllegalArgumentException) {
        return false
      }
      mainHandler.post { activeInstance?.scheduleApprovedNextAsync() }
      persistCheckpointAsync(context.applicationContext)
      return true
    }

    /**
     * PB-06 静默预备阶段：校验/解析媒体并登记候选槽位，绝不抢占 AudioFocus 或提前出声。
     */
    fun prepare(context: Context, reqJson: String): JSONObject {
      if (!profilePlaybackReady(context)) return failure("PROFILE_PERSIST_FAILED")
      val appCtx = context.applicationContext
      val generation = profileGeneration.get()
      val req = try {
        JSONObject(reqJson)
      } catch (_: Throwable) {
        return JSONObject().put("ok", false).put("error", "INVALID_ARGUMENT")
      }

      val entryId = req.optLong("entryId", 0)
      val trackId = req.opt("trackId")
      if (entryId <= 0L || (trackId !is Number && trackId !is String)) {
        return JSONObject().put("ok", false).put("error", "INVALID_ARGUMENT")
      }
      val title = req.optString("title", "").ifBlank { "未知曲目" }
      val artist = req.optString("artist", "")
      val album = req.optString("album", "")
      val coverUrl = req.optString("coverUrl", "")
      val durationMs = req.optLong("durationMs", 0L).coerceAtLeast(0L)
      val initialPositionMs = req.optLong("initialPositionMs", 0L).coerceAtLeast(0L)
      val volume = req.optDouble("volume", 1.0).toFloat().coerceIn(0f, 1f)
      val muted = req.optBoolean("muted", false)
      val quality = req.optString("quality", "").takeIf { it.isNotBlank() }
      val sourceUrl = req.optString("sourceUrl", "").trim()
      val isLocal = req.optBoolean("isLocal", trackId is String && trackId.startsWith("local:"))
      val originalEntry = AndroidPlaybackCoordinator.TrackEntry(
        entryId = entryId,
        trackId = trackId,
        title = title,
        artist = artist,
        album = album,
        coverUrl = coverUrl,
        durationMs = durationMs,
        isLocal = isLocal
      )
      var resolvedEntry = originalEntry

      var resolvedUri = sourceUrl
      var sourceKind = if (isLocal) "local" else "remote"
      var mimeType: String? = null

      if (isLocal && (resolvedUri.startsWith("content://") || resolvedUri.startsWith("file://"))) {
        val audit = AndroidProfileVault.auditLocalAccess(appCtx, resolvedUri)
        if (!audit.readable) {
          return JSONObject().put("ok", false).put("error", audit.code)
        }
        AndroidProfileVault.rememberLocalUri(appCtx, resolvedUri)
        if (needsTrackMetadata(originalEntry) && ensureHeadlessRust(appCtx)) {
          val metadata = NativeRustBridge.resolveTrack(
            trackId = trackId.toString(),
            level = quality ?: "exhigh",
            entryId = entryId,
            includeMetadata = true,
            metadataOnly = true
          ).optJSONObject("data")?.optJSONObject("metadata")
          resolvedEntry = enrichTrackEntry(originalEntry, metadata) ?: originalEntry
        }
      } else if (resolvedUri.isEmpty() || resolvedUri.startsWith("/")) {
        // 需要经无头 Rust 独立解析本地索引、缓存或官方地址
        if (ensureHeadlessRust(appCtx)) {
          val resolved = NativeRustBridge.resolveTrack(
            trackId = trackId.toString(),
            level = quality ?: "exhigh",
            entryId = entryId,
            includeMetadata = needsTrackMetadata(originalEntry)
          )
          if (resolved.optBoolean("ok", false)) {
            val data = resolved.optJSONObject("data")
            resolvedUri = data?.optString("uri", "").orEmpty()
            sourceKind = data?.optString("kind", sourceKind).orEmpty()
            mimeType = data?.optString("mime", "").takeIf { !it.isNullOrBlank() }
            resolvedEntry = enrichTrackEntry(originalEntry, data?.optJSONObject("metadata"))
              ?: originalEntry
          } else if (resolvedUri.startsWith("/")) {
            resolvedUri = "http://127.0.0.1:27232$resolvedUri"
          } else {
            return JSONObject()
              .put("ok", false)
              .put("error", resolved.optString("error", "SOURCE_UNAVAILABLE"))
          }
        } else if (resolvedUri.startsWith("/")) {
          resolvedUri = "http://127.0.0.1:27232$resolvedUri"
        }
      }

      if (resolvedUri.isEmpty()) {
        return JSONObject().put("ok", false).put("error", "SOURCE_UNAVAILABLE")
      }

      val entry = resolvedEntry.copy(
        localUri = if (isLocal) resolvedUri else null
      )
      val media = AndroidPlaybackCoordinator.Media(entry, resolvedUri, sourceKind, quality, mimeType)
      val slotId = synchronized(coordinator) {
        if (generation != profileGeneration.get()) return failure("STALE_SESSION")
        coordinator.stage(media, initialPositionMs, volume, muted)
      }
      return JSONObject()
        .put("ok", true)
        .put("slotId", slotId)
        .put("durationMs", entry.durationMs)
        .put("metadata", mediaItemMetadata(entry))
        .put("positionMs", initialPositionMs)
        .put("signalChain", buildSignalChainJson(appCtx, null, media))
    }

    /**
     * PB-06 授予输出权阶段：确保旧 HTML 兼容服务已关闭后，启动 Media3 服务并激活 ExoPlayer + AudioFocus。
     */
    fun start(context: Context, slotId: String): JSONObject {
      if (!profilePlaybackReady(context)) return failure("PROFILE_PERSIST_FAILED")
      val appCtx = context.applicationContext
      if (!coordinator.isActiveSlot(slotId) && coordinator.candidatePosition(slotId) == null) {
        return failure("STALE_SLOT")
      }

      // 严格保证同一时刻只有一套 MediaSession 与 AudioFocus 路径
      MediaPlaybackService.stop(appCtx)

      val service = ensureServiceRunning(appCtx)
        ?: return JSONObject().put("ok", false).put("error", "SERVICE_START_FAILED")

      // 申请与回收在同一串行队列执行。即使申请超时后才返回，也只回收本次写权。
      var writer: Pair<String, Long>? = null
      val claimed = runIoBlocking {
        writer = claimCheckpointWriter(appCtx)
        writer != null
      }
      val cancelled = AtomicBoolean(false)
      val result = if (claimed == true) {
        runOnMainBlocking { service.activateSlot(slotId, cancelled) } ?: failure("START_TIMEOUT")
      } else failure("CHECKPOINT_WRITER_UNAVAILABLE")
      if (!result.optBoolean("ok")) {
        cancelled.set(true)
        mainHandler.post {
          if (activeInstance === service) {
            if (service.activatedSlotId != null && service.activatedSlotId != slotId) return@post
            if (service.activatedSlotId == slotId) {
              coordinator.onUserStopRequest(service.currentPosition())
              service.releaseOutput()
            }
            service.stopSelf()
          }
          sharedIo.execute { writer?.let { (token, epoch) -> releaseCheckpointWriter(token, epoch) } }
        }
      }
      return result
    }

    private fun failure(code: String): JSONObject = JSONObject().put("ok", false).put("error", code)

    fun pause(slotId: String): JSONObject = runOnMainBlocking {
      val pos = if (coordinator.isActiveSlot(slotId)) {
        val service = activeInstance
        val player = service?.ownedPlayer()
        val position = player?.currentPosition?.coerceAtLeast(0L) ?: coordinator.snapshot().positionMs
        coordinator.onUserPauseRequest(position)
        player?.pause()
        if (player?.playWhenReady == true) return@runOnMainBlocking failure("PAUSE_FAILED")
        if (service != null) persistCheckpointAsync(service.applicationContext)
        position
      } else coordinator.candidatePosition(slotId) ?: return@runOnMainBlocking failure("STALE_SLOT")
      // 暂停确认和播放事件使用同一序号，供 WebView 丢弃暂停前已排队的起播事件。
      JSONObject().put("ok", true).put("slotId", slotId).put("positionMs", pos)
        .put("playing", false).put("revision", coordinator.snapshot().revision)
    } ?: failure("PAUSE_TIMEOUT")

    fun seek(slotId: String, positionMs: Long, seekSeq: Long): JSONObject = runOnMainBlocking {
      val target = positionMs.coerceAtLeast(0L)
      if (!coordinator.acceptSeek(target, seekSeq, slotId)) return@runOnMainBlocking failure("STALE_SEEK")
      if (coordinator.isActiveSlot(slotId)) {
        activeInstance?.let { service ->
          service.ownedPlayer()?.seekTo(target)
          persistCheckpointAsync(service.applicationContext)
        }
      }
      JSONObject().put("ok", true).put("positionMs", target).put("seekSeq", seekSeq)
    } ?: failure("SEEK_TIMEOUT")

    fun setGain(slotId: String, volume: Float, muted: Boolean) {
      val level = volume.coerceIn(0f, 1f)
      if (!coordinator.setGain(level, muted, slotId)) return
      mainHandler.post {
        if (coordinator.isActiveSlot(slotId)) {
          activeInstance?.ownedPlayer()?.volume = if (muted) 0f else level
        }
      }
    }

    fun snapshotJson(context: Context): JSONObject {
      val appCtx = context.applicationContext
      val service = activeInstance
      val live = if (service != null) {
        runOnMainBlocking {
          val p = service.ownedPlayer() ?: return@runOnMainBlocking null
          service.updateClock(p)
          coordinator.snapshot() to buildSignalChainJson(appCtx, p)
        }
      } else {
        null
      }
      val snap = live?.first ?: coordinator.snapshot()
      val chain = live?.second ?: buildSignalChainJson(appCtx, null)
      return snap.playbackJson()
        .put("ok", true)
        .put("active", live != null && snap.activeSlotId != null)
        .put("volume", snap.volume.toDouble())
        .put("muted", snap.muted)
        .put("approvedNextEntryId", snap.approvedNextEntryId ?: JSONObject.NULL)
        .put(
          "lastError",
          snap.lastError?.let { err ->
            JSONObject()
              .put("code", err.code)
              .put("entryId", err.entryId ?: JSONObject.NULL)
              .put("recoverable", err.recoverable)
          } ?: JSONObject.NULL
        )
        .put("signalChain", chain)
    }

    fun readSpectrum(slotId: String): String? {
      val service = activeInstance ?: return null
      if (!profileReady.get() || !coordinator.isActiveSlot(slotId)) return null
      val frame = service.spectrum.read() ?: return null
      return frame.takeIf {
        activeInstance === service && profileReady.get() && coordinator.isActiveSlot(slotId)
      }
    }

    /**
     * 释放 Media3 服务（用于切回 HTML 后端或停止播放），确保 ExoPlayer、AudioFocus 与 MediaSession 彻底释放。
     */
    fun dispose(context: Context, slotId: String?): Boolean {
      var finalCheckpoint: JSONObject? = null
      var writerToken: String? = null
      var writerEpoch: Long? = null
      var releasedService: NativePlaybackService? = null
      val released = runOnMainBlocking {
        coordinator.discardCandidate(slotId)
        if (slotId != null && !coordinator.isActiveSlot(slotId)) return@runOnMainBlocking true
        val service = activeInstance
        releasedService = service
        val player = service?.ownedPlayer()
        val position = player?.currentPosition?.coerceAtLeast(0L) ?: coordinator.snapshot().positionMs
        coordinator.releaseActive(position)
        finalCheckpoint = checkpointPayload()
        writerToken = checkpointToken
        writerEpoch = checkpointWriterEpoch
        service?.releaseOutput() ?: true
      } ?: false
      if (!released) return false
      val token = writerToken ?: return true
      val epoch = writerEpoch ?: return true
      return runIoBlocking {
        val payload = finalCheckpoint
        if (payload != null && !writeCheckpoint(payload)) return@runIoBlocking false
        val releasedWriter = releaseCheckpointWriter(token, epoch)
        if (releasedWriter) releasedService?.let { service ->
          mainHandler.post {
            if (activeInstance === service && coordinator.snapshot().activeSlotId == null) service.stopSelf()
          }
        }
        releasedWriter
      } ?: false
    }

    // WebView 直接调用播放器，没有 MediaController 绑定。普通启动只负责创建服务，
    // 缓冲和播放时由已注册会话的 Media3 统一发布通知、提升前台，避免等待写权期间触发前台超时。
    private fun ensureServiceRunning(context: Context): NativePlaybackService? = synchronized(bootLock) {
      activeInstance?.let { return it }
      val ready = CountDownLatch(1)
      serviceReadyLatch = ready
      val intent = Intent(context, NativePlaybackService::class.java).setAction(ACTION_BOOT_NATIVE)
      try {
        if (context.startService(intent) == null) return null
        if (ready.await(3, TimeUnit.SECONDS)) return activeInstance
      } catch (_: IllegalStateException) {
        // 应用已退到后台，系统不允许此次冷启。交接方可恢复兼容后端。
        return null
      } catch (_: SecurityException) {
        return null
      } catch (_: InterruptedException) {
        Thread.currentThread().interrupt()
      } finally {
        serviceReadyLatch = null
      }
      context.stopService(intent)
      null
    }

    private fun <T> runOnMainBlocking(timeoutMs: Long = 2500L, block: () -> T): T? {
      if (Looper.myLooper() == Looper.getMainLooper()) {
        return block()
      }
      val task = FutureTask { block() }
      mainHandler.post(task)
      return try {
        task.get(timeoutMs, TimeUnit.MILLISECONDS)
      } catch (_: TimeoutException) {
        // 移除仍在主线程队列中等待的起播请求，避免返回超时后突然出声。
        task.cancel(false)
        null
      } catch (_: java.util.concurrent.ExecutionException) {
        null
      } catch (_: InterruptedException) {
        task.cancel(false)
        Thread.currentThread().interrupt()
        null
      }
    }

    private fun persistCheckpointAsync(context: Context) {
      val generation = profileGeneration.get()
      val payload = checkpointPayload() ?: return
      sharedIo.execute {
        if (generation != profileGeneration.get()) return@execute
        writeCheckpoint(payload)
      }
    }

    private fun checkpointPayload(): JSONObject? {
      val token = checkpointToken ?: return null
      val epoch = checkpointWriterEpoch ?: return null
      return coordinator.buildCheckpointSaveJson(checkpointRevision.incrementAndGet())
        ?.put("token", token)?.put("writerEpoch", epoch)
    }

    private fun writeCheckpoint(payload: JSONObject): Boolean {
      val layout = payload.getJSONObject("queue")
      if (savedLayout === layout) payload.remove("queue")
      val result = NativeRustBridge.saveCheckpoint(payload.toString())
      savedLayout = if (result.optBoolean("ok")) layout else null
      return result.optBoolean("ok") || result.optString("error") == "STALE_WRITER" ||
        result.optString("error") == "STALE_SESSION"
    }

    private fun claimCheckpointWriter(context: Context): Pair<String, Long>? {
      if (!ensureHeadlessRust(context)) return null
      val token = checkpointToken ?: return null
      val result = NativeRustBridge.checkpointWriter(token)
      if (!result.optBoolean("ok")) return null
      val epoch = result.getJSONObject("data").getLong("writerEpoch")
      checkpointWriterEpoch = epoch
      savedLayout = null
      return token to epoch
    }

    private fun releaseCheckpointWriter(token: String, epoch: Long): Boolean {
      if (checkpointToken != token || checkpointWriterEpoch != epoch) return true
      val result = NativeRustBridge.checkpointWriter(token, epoch)
      if (!result.optBoolean("ok") && result.optString("error") != "STALE_WRITER") return false
      checkpointWriterEpoch = null
      return true
    }

    private fun <T> runIoBlocking(block: () -> T): T? {
      val task = FutureTask<T> { block() }
      sharedIo.execute(task)
      return try {
        task.get(5L, TimeUnit.SECONDS)
      } catch (_: java.util.concurrent.ExecutionException) {
        null
      } catch (_: TimeoutException) {
        task.cancel(false)
        null
      } catch (_: InterruptedException) {
        task.cancel(false)
        Thread.currentThread().interrupt()
        null
      }
    }

    private fun emitEvent(type: String, extra: JSONObject.() -> Unit = {}) {
      val snapshot = coordinator.snapshot()
      val payload = snapshot.playbackJson().put("type", type)
        .put("slotId", snapshot.activeSlotId ?: return)
        .apply(extra)
      MainActivity.dispatchNativeEvent(payload.toString())
    }

    private fun pcmEncodingBits(encoding: Int): Int? = when (encoding) {
      C.ENCODING_PCM_16BIT -> 16
      C.ENCODING_PCM_24BIT -> 24
      C.ENCODING_PCM_32BIT -> 32
      C.ENCODING_PCM_FLOAT -> 32
      else -> null
    }

    private fun resolveOutputDeviceName(context: Context): String {
      val am = context.getSystemService(Context.AUDIO_SERVICE) as? AudioManager ?: return "Android 系统音频"
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
        val outputs = am.getDevices(AudioManager.GET_DEVICES_OUTPUTS)
        val preferred = outputs.firstOrNull {
          it.type == AudioDeviceInfo.TYPE_BLUETOOTH_A2DP ||
            it.type == AudioDeviceInfo.TYPE_BLE_HEADSET ||
            it.type == AudioDeviceInfo.TYPE_USB_HEADSET ||
            it.type == AudioDeviceInfo.TYPE_USB_DEVICE ||
            it.type == AudioDeviceInfo.TYPE_WIRED_HEADPHONES ||
            it.type == AudioDeviceInfo.TYPE_WIRED_HEADSET
        } ?: outputs.firstOrNull { it.type == AudioDeviceInfo.TYPE_BUILTIN_SPEAKER }
        val name = preferred?.productName?.toString()?.trim()
        if (!name.isNullOrBlank()) return name
      }
      return "Android AudioTrack 输出"
    }

    private fun buildSignalChainJson(
      context: Context,
      player: ExoPlayer?,
      media: AndroidPlaybackCoordinator.Media? = coordinator.currentMedia()
    ): JSONObject {
      val fmt = player?.audioFormat
      val sampleRate = fmt?.sampleRate?.takeIf { it > 0 } ?: 0
      val channels = fmt?.channelCount?.takeIf { it > 0 } ?: 2
      val bitDepth = fmt?.pcmEncoding?.let { pcmEncodingBits(it) }
      val isFloat = fmt?.pcmEncoding == C.ENCODING_PCM_FLOAT
      val container = fmt?.containerMimeType ?: media?.mime ?: "audio/*"
      val codec = fmt?.codecs?.takeIf { it.isNotBlank() } ?: fmt?.sampleMimeType ?: "ExoPlayer"
      val snap = coordinator.snapshot()
      val dspList = mutableListOf<String>()
      if (snap.volume < 0.999f || snap.muted) {
        dspList.add("AudioTrack Gain (${String.format(Locale.US, "%.2f", if (snap.muted) 0f else snap.volume)})")
      }
      return JSONObject()
        .put(
          "input",
          JSONObject()
            .put("sourceKind", media?.sourceKind ?: "remote")
            .put("container", container)
            .put("codec", codec)
            .put("quality", media?.quality ?: JSONObject.NULL)
        )
        .put(
          "decode",
          JSONObject()
            .put("sampleRateHz", sampleRate)
            .put("bitDepth", bitDepth ?: JSONObject.NULL)
            .put("channels", channels)
            .put("trimStartFrames", 0)
            .put("trimEndFrames", 0)
        )
        .put(
          "processing",
          JSONObject()
            .put("mixSampleRateHz", sampleRate)
            .put("resampled", false)
            .put("eqEnabled", false)
            .put("normalizationDb", 0.0)
            .put("volume", snap.volume.toDouble())
            .put("muted", snap.muted)
            .put("limiterActive", false)
            .put("dspOrder", JSONArray(dspList))
            .put("estimatedLatencyMs", 80)
        )
        .put(
          "output",
          JSONObject()
            .put("backend", "android-media3")
            .put("mode", "audiotrack")
            .put("requestedDeviceId", JSONObject.NULL)
            .put("actualDeviceId", "default")
            .put("actualDeviceName", resolveOutputDeviceName(context))
            .put("sampleRateHz", sampleRate)
            .put("bitDepth", bitDepth ?: 16)
            .put("channels", channels)
            .put("isFloat", isFloat)
            .put("underruns", 0)
        )
        .put(
          "verification",
          JSONObject()
            .put("verifiedBitPerfect", false)
            .put("status", "android-audiotrack-shared")
            .put("notes", "Media3 / ExoPlayer 经由 Android AudioTrack 系统混音输出，未做逐比特直通宣称")
        )
    }
  }

  private var exoPlayer: ExoPlayer? = null
  private var activatedSlotId: String? = null
  private var mediaSession: MediaSession? = null
  private val destroyed = AtomicBoolean(false)
  private var preparedNext: AndroidPlaybackCoordinator.Media? = null
  // 后继和锁屏续播解析可能等待网络，不占用存档、写权和账号变更的串行线程。
  private val sourceIo = Executors.newSingleThreadExecutor { r -> Thread(r, "ypm-android-media3-source") }

  private fun ownedPlayer(): ExoPlayer? {
    if (activeInstance !== this || !coordinator.isActiveSlot(activatedSlotId)) return null
    return exoPlayer
  }

  private fun updateClock(player: ExoPlayer) {
    val duration = player.duration.takeIf { it != C.TIME_UNSET && it > 0L } ?: 0L
    coordinator.onPlaybackStateUpdated(player.isPlaying, player.currentPosition.coerceAtLeast(0L), duration)
  }

  private val playerListener = object : Player.Listener {
    override fun onEvents(player: Player, events: Player.Events) {
      val p = ownedPlayer() ?: return
      if (events.containsAny(
          Player.EVENT_IS_PLAYING_CHANGED,
          Player.EVENT_PLAY_WHEN_READY_CHANGED,
          Player.EVENT_POSITION_DISCONTINUITY,
          Player.EVENT_PLAYBACK_STATE_CHANGED
        )) {
        updateClock(p)
        emitEvent("state")
      }
    }

    override fun onPlayWhenReadyChanged(playWhenReady: Boolean, reason: Int) {
      val p = ownedPlayer() ?: return
      val pos = p.currentPosition.coerceAtLeast(0L)
      when (reason) {
        Player.PLAY_WHEN_READY_CHANGE_REASON_USER_REQUEST -> {
          if (playWhenReady) coordinator.onUserPlayRequest()
          else coordinator.onUserPauseRequest(pos)
        }
        Player.PLAY_WHEN_READY_CHANGE_REASON_AUDIO_BECOMING_NOISY -> {
          coordinator.onDeviceLostOrPermanentFocusLoss(pos)
          persistCheckpointAsync(applicationContext)
          emitEvent("deviceLost") {
            put("reason", "becoming_noisy")
            put("positionMs", pos)
          }
        }
        Player.PLAY_WHEN_READY_CHANGE_REASON_AUDIO_FOCUS_LOSS -> {
          if (!playWhenReady &&
            p.playbackSuppressionReason != Player.PLAYBACK_SUPPRESSION_REASON_TRANSIENT_AUDIO_FOCUS_LOSS
          ) {
            coordinator.onDeviceLostOrPermanentFocusLoss(pos)
            persistCheckpointAsync(applicationContext)
            emitEvent("deviceLost") {
              put("reason", "focus_loss")
              put("positionMs", pos)
            }
          }
        }
      }
    }

    override fun onPlaybackSuppressionReasonChanged(playbackSuppressionReason: Int) {
      val p = ownedPlayer() ?: return
      val pos = p.currentPosition.coerceAtLeast(0L)
      if (playbackSuppressionReason == Player.PLAYBACK_SUPPRESSION_REASON_TRANSIENT_AUDIO_FOCUS_LOSS) {
        coordinator.onTransientFocusLoss(pos)
      } else if (playbackSuppressionReason == Player.PLAYBACK_SUPPRESSION_REASON_NONE) {
        if (!coordinator.onFocusRegained() && p.playWhenReady) {
          // 临时失焦期间用户已主动暂停：阻止 ExoPlayer 意外恢复出声（AND-02）
          p.pause()
        }
      }
    }

    override fun onMediaItemTransition(mediaItem: MediaItem?, reason: Int) {
      val p = ownedPlayer() ?: return
      if (reason == Player.MEDIA_ITEM_TRANSITION_REASON_PLAYLIST_CHANGED) {
        if (mediaItem != null) scheduleApprovedNextAsync()
        return
      }
      if (reason != Player.MEDIA_ITEM_TRANSITION_REASON_AUTO) return
      val entryId = mediaItem?.mediaId?.toLongOrNull() ?: return
      val media = preparedNext
      preparedNext = null
      if (media?.entry?.entryId != entryId || coordinator.consumeAutoTransition(entryId, media) == null) {
        // 队列变更已撤销该计划，不能继续播放过期的预取曲目。
        p.pause()
        coordinator.recordRecoverableError("QUEUE_CONFLICT", entryId)
        emitEvent("error") { put("code", "QUEUE_CONFLICT") }
        return
      }
      // 每次自动衔接后仅保留当前曲与唯一后继，避免播放历史长期堆积在 ExoPlayer。
      while (p.currentMediaItemIndex > 0) p.removeMediaItem(0)
      publishTransition(p, media.entry)
      scheduleApprovedNextAsync()
    }

    override fun onPlaybackStateChanged(playbackState: Int) {
      val p = ownedPlayer() ?: return
      if (playbackState == Player.STATE_ENDED) {
        val plan = coordinator.planApprovedNext(automatic = true)
        if (plan != null) {
          advanceManuallyToPlanAsync(plan)
        } else {
          coordinator.onUserPauseRequest(p.currentPosition.coerceAtLeast(0L))
          p.pause()
          persistCheckpointAsync(applicationContext)
          emitEvent("ended") {
            put("entryId", coordinator.currentTrack()?.entryId ?: JSONObject.NULL)
          }
        }
      }
    }

    override fun onPlayerError(error: PlaybackException) {
      val p = ownedPlayer() ?: return
      val entryId = coordinator.currentTrack()?.entryId
      p.pause()
      coordinator.recordRecoverableError("MEDIA3_ERROR_${error.errorCode}", entryId)
      persistCheckpointAsync(applicationContext)
      emitEvent("error") {
        put("code", "MEDIA3_ERROR_${error.errorCode}")
        put("entryId", entryId ?: JSONObject.NULL)
      }
    }
  }

  private val sessionCallback = object : MediaSession.Callback {
    override fun onPlaybackResumption(
      mediaSession: MediaSession,
      controller: MediaSession.ControllerInfo
    ): ListenableFuture<MediaSession.MediaItemsWithStartPosition> {
      val future = SettableFuture.create<MediaSession.MediaItemsWithStartPosition>()
      if (!profilePlaybackReady(applicationContext)) {
        future.setException(IllegalStateException("PROFILE_MUTATION_PENDING"))
        return future
      }
      val request = coordinator.beginResumption()
      sourceIo.execute {
        try {
          check(!destroyed.get() && coordinator.isResuming(request)) { "CANCELLED" }
          check(ensureHeadlessRust(applicationContext)) { "RUST_UNAVAILABLE" }
          val entry = checkNotNull(coordinator.currentTrack()) { "NO_CHECKPOINT" }
          val media = resolveMedia(entry)
          val writer = if (media != null) {
            checkNotNull(runProfileIoBlocking {
              if (destroyed.get() || future.isCancelled || !coordinator.isResuming(request)) null
              else claimCheckpointWriter(applicationContext)
            }) { "CHECKPOINT_WRITER_UNAVAILABLE" }
          } else null
          mainHandler.post {
            val p = exoPlayer
            val current = !future.isCancelled && !destroyed.get() && coordinator.isResuming(request)
            if (current && media == null) {
              coordinator.recordRecoverableError("SOURCE_UNAVAILABLE", entry.entryId)
              future.setException(IllegalStateException("SOURCE_UNAVAILABLE"))
              return@post
            }
            fun cancelResumption() {
              if (writer != null) sharedIo.execute { releaseCheckpointWriter(writer.first, writer.second) }
              future.cancel(false)
            }
            if (!current || p == null || media == null) return@post cancelResumption()
            val slotId = coordinator.resume(request, media) ?: return@post cancelResumption()
            activatedSlotId = slotId
            val snap = coordinator.snapshot()
            p.volume = if (snap.muted) 0f else snap.volume
            val item = buildMediaItem(media.entry, media.uri)
            future.set(MediaSession.MediaItemsWithStartPosition(listOf(item), 0, snap.positionMs))
          }
        } catch (t: Throwable) {
          future.setException(t)
        }
      }
      return future
    }
  }

  // 只读已消费的 PCM，不影响直通、卸载播放或音量。一个请求最多采集一个窗口。
  internal class SpectrumMeter {
    private val samples = FloatArray(1024)
    @Volatile private var written = samples.size + 1
    private var channels = 0
    private var width = 0
    private val analysis by lazy { SpectrumAnalysis() }

    fun reset() {
      written = samples.size + 1
    }

    fun configure(mime: String?, channelCount: Int, encoding: Int) {
      reset()
      channels = channelCount
      width = if (mime != "audio/raw" || channels !in 1..32) 0 else when (encoding) {
        C.ENCODING_PCM_16BIT -> 2
        C.ENCODING_PCM_FLOAT -> 4
        else -> 0
      }
    }

    fun consume(buffer: ByteBuffer, start: Int) {
      var index = written
      if (index >= samples.size || width == 0) return
      var offset = start
      val end = buffer.position() - channels * width
      while (offset <= end && index < samples.size) {
        var sum = 0f
        for (i in 0 until channels) {
          sum += if (width == 2) buffer.getShort(offset) / 32768f else buffer.getFloat(offset)
          offset += width
        }
        samples[index++] = if (sum.isFinite()) (sum / channels).coerceIn(-1f, 1f) else 0f
      }
      written = index
    }

    // WebView 桥线程执行分析，音频线程在缓冲填满后不会再次写入，直到读完。
    @Synchronized fun read(): String? {
      val count = written
      if (count < samples.size) return null
      val frame = if (count == samples.size) analysis.summarize(samples) else null
      written = 0
      return frame
    }
  }

  // 与桌面端相同的 Hann 窗、二次频带划分及 32 段时域峰值。
  private class SpectrumAnalysis {
    private val size = 1024
    private val real = DoubleArray(size)
    private val imag = DoubleArray(size)
    private val cos = DoubleArray(size) { kotlin.math.cos(2 * Math.PI * it / size) }
    private val sin = DoubleArray(size / 2) { -kotlin.math.sin(2 * Math.PI * it / size) }
    private val values = IntArray(65)

    fun summarize(samples: FloatArray): String {
      values.fill(0)
      imag.fill(0.0)
      var power = 0.0
      for (i in samples.indices) {
        val sample = samples[i].toDouble()
        power += sample * sample
        val band = 33 + i / 32
        values[band] = maxOf(values[band], Math.round(kotlin.math.abs(sample) * 255).toInt())
        real[Integer.reverse(i) ushr 22] = sample * (0.5 - 0.5 * cos[i])
      }
      values[0] = Math.round(kotlin.math.sqrt(power / size) * 255).toInt()
      var half = 1
      while (half < size) {
        val stride = size / (2 * half)
        for (start in 0 until size step 2 * half) {
          for (k in 0 until half) {
            val a = start + k
            val b = a + half
            val t = k * stride
            val re = cos[t] * real[b] - sin[t] * imag[b]
            val im = cos[t] * imag[b] + sin[t] * real[b]
            real[b] = real[a] - re
            imag[b] = imag[a] - im
            real[a] += re
            imag[a] += im
          }
        }
        half *= 2
      }
      var lo = 1
      for (b in 1..32) {
        val hi = 1 + b + (size / 2 - 33) * b * b / 1024
        var peak = 0.0
        while (lo < hi) {
          peak = maxOf(peak, real[lo] * real[lo] + imag[lo] * imag[lo])
          lo++
        }
        val db = 20 * kotlin.math.log10(kotlin.math.sqrt(peak) / (size * 0.5))
        values[b] = ((db + 80) * 255 / 80).toInt().coerceIn(0, 255)
      }
      return values.joinToString(",", "[", "]")
    }
  }

  private val spectrum = SpectrumMeter()

  override fun onCreate() {
    super.onCreate()
    destroyed.set(false)
    initializeProfileMutationGate(applicationContext)

    val audioAttrs = AudioAttributes.Builder()
      .setUsage(C.USAGE_MEDIA)
      .setContentType(C.AUDIO_CONTENT_TYPE_MUSIC)
      .build()

    val renderers = object : DefaultRenderersFactory(this) {
      override fun buildAudioSink(
        context: Context,
        enableFloatOutput: Boolean,
        enableAudioTrackPlaybackParams: Boolean
      ): AudioSink? {
        val delegate = super.buildAudioSink(context, enableFloatOutput, enableAudioTrackPlaybackParams) ?: return null
        return object : ForwardingAudioSink(delegate) {
          override fun configure(inputFormat: Format, specifiedBufferSize: Int, outputChannels: IntArray?) {
            super.configure(inputFormat, specifiedBufferSize, outputChannels)
            spectrum.configure(inputFormat.sampleMimeType, inputFormat.channelCount, inputFormat.pcmEncoding)
          }

          override fun flush() {
            super.flush()
            spectrum.reset()
          }

          override fun handleBuffer(buffer: ByteBuffer, presentationTimeUs: Long, encodedAccessUnitCount: Int): Boolean {
            val start = buffer.position()
            val done = super.handleBuffer(buffer, presentationTimeUs, encodedAccessUnitCount)
            spectrum.consume(buffer, start)
            return done
          }
        }
      }
    }
    val player = ExoPlayer.Builder(this, renderers)
      .setAudioAttributes(audioAttrs, /* handleAudioFocus = */ true)
      .setHandleAudioBecomingNoisy(true)
      .setWakeMode(C.WAKE_MODE_NETWORK)
      .build()
    player.addListener(playerListener)
    exoPlayer = player

    // 所有通知栏、锁屏与蓝牙控制均经 ForwardingPlayer 汇入同一协调器命令路径
    val controlledPlayer = object : ForwardingPlayer(player) {
      override fun getAvailableCommands(): Player.Commands {
        return super.getAvailableCommands()
          .buildUpon()
          .add(Player.COMMAND_PLAY_PAUSE)
          .add(Player.COMMAND_SEEK_TO_NEXT)
          .add(Player.COMMAND_SEEK_TO_NEXT_MEDIA_ITEM)
          .add(Player.COMMAND_SEEK_TO_PREVIOUS)
          .add(Player.COMMAND_SEEK_TO_PREVIOUS_MEDIA_ITEM)
          .build()
      }

      override fun isCommandAvailable(command: Int): Boolean {
        return when (command) {
          Player.COMMAND_PLAY_PAUSE,
          Player.COMMAND_SEEK_TO_NEXT,
          Player.COMMAND_SEEK_TO_NEXT_MEDIA_ITEM,
          Player.COMMAND_SEEK_TO_PREVIOUS,
          Player.COMMAND_SEEK_TO_PREVIOUS_MEDIA_ITEM -> true
          else -> super.isCommandAvailable(command)
        }
      }

      override fun play() {
        coordinator.onUserPlayRequest()
        super.play()
      }

      override fun pause() {
        coordinator.onUserPauseRequest(currentPosition())
        super.pause()
        persistCheckpointAsync(applicationContext)
      }

      override fun stop() {
        coordinator.onUserStopRequest(currentPosition())
        super.stop()
        persistCheckpointAsync(applicationContext)
      }

      override fun seekTo(positionMs: Long) {
        val target = positionMs.coerceAtLeast(0L)
        coordinator.acceptSeek(target, 0L)
        super.seekTo(target)
        persistCheckpointAsync(applicationContext)
      }

      override fun seekToNext() = triggerNextFromController()
      override fun seekToNextMediaItem() = triggerNextFromController()
      override fun seekToPrevious() = triggerPreviousFromController()
      override fun seekToPreviousMediaItem() = triggerPreviousFromController()
    }

    val openIntent = Intent(this, MainActivity::class.java).apply {
      flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
    }
    val contentPi = PendingIntent.getActivity(
      this,
      101,
      openIntent,
      PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
    )

    mediaSession = MediaSession.Builder(this, controlledPlayer)
      .setId("YesPlayMusicT_Media3")
      .setSessionActivity(contentPi)
      .setCallback(sessionCallback)
      .build()
      .also { addSession(it) }

    activeInstance = this
    serviceReadyLatch?.countDown()

    // 无 Activity 冷启动时异步初始化 Rust 桥并恢复存档（可由 onDestroy 随时取消）
    sharedIo.execute {
      if (!destroyed.get()) {
        ensureHeadlessRust(applicationContext)
      }
    }
  }

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    val mode = super.onStartCommand(intent, flags, startId)
    return if (intent?.action == ACTION_BOOT_NATIVE) START_NOT_STICKY else mode
  }

  override fun onGetSession(controllerInfo: MediaSession.ControllerInfo): MediaSession? =
    mediaSession.takeIf { profilePlaybackReady(applicationContext) }

  override fun onTaskRemoved(rootIntent: Intent?) {
    if (coordinator.shouldContinueOnTaskRemoved()) return
    stopSelf()
  }

  override fun onDestroy() {
    destroyed.set(true)
    sourceIo.shutdown()
    if (activeInstance === this) {
      val player = ownedPlayer()
      if (player != null) {
        coordinator.onUserPauseRequest(currentPosition())
        persistCheckpointAsync(applicationContext)
      }
      activeInstance = null
    }
    mediaSession?.run {
      release()
    }
    mediaSession = null
    exoPlayer?.run {
      removeListener(playerListener)
      release()
    }
    exoPlayer = null
    super.onDestroy()
  }

  private fun currentPosition(): Long {
    val p = ownedPlayer()
    return if (p?.currentMediaItem != null) p.currentPosition.coerceAtLeast(0L)
    else coordinator.snapshot().positionMs
  }

  private fun releaseOutput(): Boolean {
    activatedSlotId = null
    preparedNext = null
    val p = exoPlayer ?: return true
    p.pause()
    p.stop()
    p.clearMediaItems()
    return !p.playWhenReady && !p.isPlaying
  }

  private fun activateSlot(slotId: String, cancelled: AtomicBoolean): JSONObject {
    val p = exoPlayer ?: return failure("PLAYER_RELEASED")
    val media = coordinator.activate(slotId) ?: return failure("STALE_SLOT")
    // 同一槽位恢复播放沿用 Media3 当前曲目。服务重建时使用实际后继和最后进度。
    if (activatedSlotId != slotId) {
      preparedNext = null
      activatedSlotId = slotId
      val snap = coordinator.snapshot()
      p.volume = if (snap.muted) 0f else snap.volume
      p.setMediaItem(buildMediaItem(media.entry, media.uri), snap.positionMs)
      p.prepare()
    } else if (p.playbackState == Player.STATE_IDLE) {
      p.prepare()
    }
    // FutureTask.cancel(false) 无法打断已进入主线程的 prepare。
    if (cancelled.get()) return failure("START_TIMEOUT")
    coordinator.onUserPlayRequest()
    p.play()
    updateClock(p)
    persistCheckpointAsync(applicationContext)
    return coordinator.snapshot().playbackJson()
      .put("ok", p.playWhenReady)
      .put("slotId", slotId)
      .put("signalChain", buildSignalChainJson(applicationContext, p))
  }

  private fun publishTransition(p: ExoPlayer, entry: AndroidPlaybackCoordinator.TrackEntry) {
    updateClock(p)
    persistCheckpointAsync(applicationContext)
    emitEvent("mediaTransition") {
      put("entryId", entry.entryId)
      put("trackId", entry.trackId)
      put("title", entry.title)
      put("signalChain", buildSignalChainJson(applicationContext, p))
    }
  }

  private fun triggerNextFromController() {
    val plan = coordinator.planApprovedNext(automatic = false) ?: return
    advanceManuallyToPlanAsync(plan)
  }

  private fun triggerPreviousFromController() {
    val p = ownedPlayer() ?: return
    if (p.currentPosition > 5_000L) {
      coordinator.acceptSeek(0L, 0L)
      p.seekTo(0L)
      return
    }
    val plan = coordinator.planPrevious() ?: return
    advanceManuallyToPlanAsync(plan)
  }

  /**
   * 后台无头线程解析唯一已批准后继，并通过 `ExoPlayer.addMediaItem` 仅追加这一项，
   * 既支持锁屏无缝过渡，又保持协调器对队列的唯一所有权（AND-01 / 6.3.3）。
   */
  private fun clearSuccessor(p: ExoPlayer) {
    preparedNext = null
    while (p.mediaItemCount > p.currentMediaItemIndex + 1) {
      p.removeMediaItem(p.mediaItemCount - 1)
    }
  }

  private fun scheduleApprovedNextAsync() {
    val p = ownedPlayer() ?: return
    if (p.currentMediaItem?.mediaId != coordinator.currentTrack()?.entryId?.toString()) return
    // 即使更新后没有后继，也必须撤下已预载的旧曲目。
    clearSuccessor(p)
    val plan = coordinator.planApprovedNext() ?: return
    resolvePlanAsync(plan, preload = true)
  }

  private fun advanceManuallyToPlanAsync(plan: AndroidPlaybackCoordinator.PlannedNext) {
    clearSuccessor(ownedPlayer() ?: return)
    resolvePlanAsync(plan, preload = false)
  }

  private fun resolvePlanAsync(plan: AndroidPlaybackCoordinator.PlannedNext, preload: Boolean) {
    sourceIo.execute {
      if (destroyed.get() || !coordinator.isApproved(plan)) return@execute
      val resolved = resolveMedia(plan.entry)
      mainHandler.post {
        val p = ownedPlayer() ?: return@post
        if (destroyed.get() || !coordinator.isApproved(plan)) return@post
        if (resolved == null) {
          // 预取失败保留当前曲，实际切歌时重试。
          if (preload) return@post
          coordinator.recordRecoverableError("SOURCE_UNAVAILABLE", plan.entry.entryId)
          p.pause()
          persistCheckpointAsync(applicationContext)
          emitEvent("error") {
            put("code", "SOURCE_UNAVAILABLE")
            put("entryId", plan.entry.entryId)
          }
          return@post
        }
        val item = buildMediaItem(resolved.entry, resolved.uri)
        if (preload) {
          preparedNext = resolved
          p.addMediaItem(item)
          return@post
        }
        val next = coordinator.advanceToPlanned(plan, resolved) ?: return@post
        // 切歌沿用最新播放意图，解析期间的暂停与设备断连优先。
        val snap = coordinator.snapshot()
        if (!snap.playWhenReady) p.pause()
        p.setMediaItem(item, 0L)
        p.prepare()
        if (snap.playWhenReady) p.play()
        publishTransition(p, next)
      }
    }
  }

  private fun resolveMedia(
    entry: AndroidPlaybackCoordinator.TrackEntry
  ): AndroidPlaybackCoordinator.Media? {
    val quality = coordinator.currentMedia()?.quality ?: "exhigh"
    if (entry.isLocal && !entry.localUri.isNullOrBlank()) {
      val audit = AndroidProfileVault.auditLocalAccess(applicationContext, entry.localUri)
      if (!audit.readable) return null
      val resolvedEntry = if (needsTrackMetadata(entry) && ensureHeadlessRust(applicationContext)) {
        val data = NativeRustBridge.resolveTrack(
          trackId = entry.trackId.toString(),
          level = quality,
          entryId = entry.entryId,
          includeMetadata = true,
          metadataOnly = true
        ).optJSONObject("data")
        enrichTrackEntry(entry, data?.optJSONObject("metadata")) ?: entry
      } else {
        entry
      }
      return AndroidPlaybackCoordinator.Media(resolvedEntry, entry.localUri, "local", quality, null)
    }
    if (!ensureHeadlessRust(applicationContext)) return null
    val res = NativeRustBridge.resolveTrack(
      trackId = entry.trackId.toString(),
      level = quality,
      entryId = entry.entryId,
      includeMetadata = needsTrackMetadata(entry)
    )
    if (!res.optBoolean("ok", false)) return null
    val data = res.optJSONObject("data") ?: return null
    val uri = data.optString("uri", "").trim()
    if (uri.isEmpty()) return null
    val kind = data.optString("kind", "remote")
    val mime = data.optString("mime", "").takeIf { it.isNotBlank() }
    val resolvedEntry = enrichTrackEntry(entry, data.optJSONObject("metadata")) ?: entry
    return AndroidPlaybackCoordinator.Media(resolvedEntry, uri, kind, quality, mime)
  }

  private fun buildMediaItem(
    entry: AndroidPlaybackCoordinator.TrackEntry,
    uri: String
  ): MediaItem {
    val entryMetadata = mediaItemMetadata(entry)
    val metaBuilder = MediaMetadata.Builder()
      .setTitle(entryMetadata.optString("title"))
      .setArtist(entryMetadata.optString("artist"))
      .setAlbumTitle(entryMetadata.optString("album"))
    val durationMs = entryMetadata.optLong("durationMs", 0L)
    if (durationMs > 0L) metaBuilder.setDurationMs(durationMs)
    val coverUrl = entryMetadata.optString("coverUrl")
    if (coverUrl.isNotBlank()) {
      try {
        metaBuilder.setArtworkUri(Uri.parse(coverUrl))
      } catch (_: Throwable) {
      }
    }
    return MediaItem.Builder()
      .setMediaId(entry.entryId.toString())
      .setUri(uri)
      .setMediaMetadata(metaBuilder.build())
      .build()
  }
}

internal fun nativePlaybackUnavailableReason(profileReady: Boolean, rustLoaded: Boolean): String? =
  when {
    !profileReady -> "PROFILE_PERSIST_FAILED"
    !rustLoaded -> "NATIVE_LIB_UNAVAILABLE"
    else -> null
  }

internal fun headlessRustInitializationAllowed(
  profileReady: Boolean,
  mutationPending: Boolean,
  allowProfileSync: Boolean
): Boolean = allowProfileSync || (profileReady && !mutationPending)
