package __YPM_PACKAGE__

import org.json.JSONArray
import org.json.JSONObject

/**
 * Android 原生 Media3 播放协调器（纯 Kotlin 无 Android Framework 耦合，支持 JVM 单元测试）。
 *
 * 严格遵循 ARCHITECTURE.md 第 6.3 节与 AND-01 / AND-02 契约：
 * - 单一队列与计划所有权：只向 ExoPlayer 暴露唯一已批准的后继曲目；
 * - 实际媒体转换事件消费计划，杜绝自动推进后再重复触发一次 `next`；
 * - 世代隔离（loadGeneration / seekSeq）拦截过期的解析结果与滞后回调；
 * - 严格区分临时失焦（尊重期间用户暂停意图）、永久失焦/设备断连（立刻暂停防外放）与后台解析失败（保留恢复点）。
 */
class AndroidPlaybackCoordinator {
  data class TrackEntry(
    val entryId: Long,
    val trackId: Any, // D1 保留数字和字符串的原始类型，只有解析音源时才转文本
    val title: String,
    val artist: String = "",
    val album: String = "",
    val coverUrl: String = "",
    val durationMs: Long = 0L,
    val isLocal: Boolean = false,
    val localUri: String? = null
  )

  data class PlaybackError(
    val code: String,
    val entryId: Long?,
    val recoverable: Boolean = true
  )

  data class PlannedNext(
    val entry: TrackEntry,
    val cursor: Int,
    val fromUpNext: Boolean
  )

  // 候选和活动媒体使用相同的描述。只有激活会改动时钟、队列或正在输出的音量。
  data class Media(
    val entry: TrackEntry,
    val uri: String,
    val sourceKind: String,
    val quality: String?,
    val mime: String?
  )

  private class Candidate(
    val slotId: String,
    val media: Media,
    var positionMs: Long,
    var volume: Float,
    var muted: Boolean,
    var seekSeq: Long = 0L
  )

  data class Snapshot(
    val sessionId: String?,
    val revision: Long,
    val playId: String?,
    val activeSlotId: String?,
    val loadGeneration: Long,
    val queueRevision: Long,
    val cursor: Int,
    val upNextCount: Int,
    val seekSeq: Long,
    val currentEntry: TrackEntry?,
    val playWhenReady: Boolean,
    val playing: Boolean,
    val positionMs: Long,
    val durationMs: Long,
    val volume: Float,
    val muted: Boolean,
    val repeatMode: String,
    val shuffle: Boolean,
    val reversed: Boolean,
    val approvedNextEntryId: Long?,
    val lastError: PlaybackError?
  ) {
    // 事件与主动查询使用同一时钟和队列投影，挂起后无需重传主列表。
    fun playbackJson(): JSONObject = JSONObject()
      .put("sessionId", sessionId ?: JSONObject.NULL)
      .put("revision", revision)
      .put("playId", playId ?: JSONObject.NULL)
      .put("activeSlotId", activeSlotId ?: JSONObject.NULL)
      .put("loadGeneration", loadGeneration)
      .put("queueRevision", queueRevision)
      .put("cursor", cursor)
      .put("upNextCount", upNextCount)
      .put("seekSeq", seekSeq)
      .put("playing", playing)
      .put("playWhenReady", playWhenReady)
      .put("positionMs", positionMs)
      .put("durationMs", durationMs)
      .put("currentEntryId", currentEntry?.entryId ?: JSONObject.NULL)
      .put("currentTrackId", currentEntry?.trackId ?: JSONObject.NULL)
  }

  // 原始布局供 D1 持久化复用，播放顺序只引用原有二元组，倒序仅改变步长。
  private class QueueLayout(val raw: JSONObject) {
    val shuffled = !raw.isNull("shuffled")
    val order: List<JSONArray>

    init {
      val entries = raw.getJSONArray("entries")
      if (shuffled) {
        val ids = raw.getJSONArray("shuffled")
        require(ids.length() == entries.length())
        val byId = HashMap<Long, JSONArray>(entries.length())
        for (i in 0 until entries.length()) {
          val pair = entries.getJSONArray(i)
          byId[pair.getLong(0)] = pair
        }
        order = List(ids.length()) { i -> requireNotNull(byId.remove(ids.getLong(i))) }
      } else {
        order = List(entries.length()) { entries.getJSONArray(it) }
      }
    }
  }

  private var sessionId: String? = null
  private var layout: QueueLayout? = null
  // 新槽位准备后，前端尚未确认游标，禁止用上一首的布局生成新恢复点。
  private var queueReady = false
  private var upNext = ArrayDeque<TrackEntry>()
  // 插播时当前条目不在主队列中，cursor 仍指向插播前的主队列锚点。
  private var current: TrackEntry? = null
  private var cursor = -1
  private var queueRevision = 0L
  private var repeatMode = "off"
  private var reversed: Boolean = false
  private var checkpointState: JSONObject? = null
  private var playSequence: Long = 0L
  // 事件和查询使用同一个原生快照序号，与 WebView 会话修订独立。
  private var snapshotRevision = 0L

  private var loadGeneration: Long = 0L
  private var seekSeq: Long = 0L
  private var playWhenReady: Boolean = false
  private var playing: Boolean = false
  private var positionMs: Long = 0L
  private var durationMs: Long = 0L
  private var volume: Float = 1.0f
  private var muted: Boolean = false

  private var approvedNext: PlannedNext? = null
  private var lastError: PlaybackError? = null

  // 焦点中断状态追踪：临时失焦期间若用户手动暂停，焦点恢复后绝不可意外续播
  private var pausedByTransientFocusLoss: Boolean = false
  private var userPausedDuringTransientLoss: Boolean = false
  private var activeSlotId: String? = null
  private var nextSlotId = 0L
  private var candidate: Candidate? = null
  private var activeMedia: Media? = null
  private var resumeRequest: Any? = null

  // 前台增量同步和无头冷启动共用 D1。先解析再提交，失败时保留整份旧队列。
  @Synchronized
  fun syncQueueFromJson(payload: JSONObject): Boolean {
    val state = payload.getJSONObject("state")
    val incoming = payload.optJSONObject("queue")
    val nextSession = (payload.opt("sessionId") as? String)?.takeIf { it.isNotBlank() }
    val revision = state.optLong("queueRevision", 0L)
    // 旧存档没有会话编号。具名会话即使重发完整布局也必须遵守版本顺序。
    if (incoming == null) {
      if (nextSession != sessionId || revision < queueRevision) return false
    } else if (nextSession != null && nextSession == sessionId && revision < queueRevision) {
      return false
    }
    val nextLayout = incoming?.let { QueueLayout(it) } ?: layout ?: return false
    val mode = state.getString("repeatMode")
    if (mode != "all" && mode != "off" && mode != "one") return false
    val anchor = state.getInt("cursor")
    val track = state.optJSONObject("track")
    val entry = if (track != null) {
      val id = state.getLong("current")
      val album = track.optJSONObject("album")
      val trackId = track.get("id")
      TrackEntry(
        entryId = id,
        trackId = trackId,
        title = track.optString("name", "未知曲目"),
        artist = formatArtists(track.optJSONArray("artists")),
        album = album?.optString("name", "").orEmpty(),
        coverUrl = album?.optString("picUrl", "").orEmpty(),
        durationMs = track.optLong("dt", 0L),
        isLocal = trackId is String && trackId.startsWith("local:")
      )
    } else null
    val pending = state.getJSONArray("upNext")
    val nextEntries = ArrayDeque<TrackEntry>(pending.length())
    for (i in 0 until pending.length()) nextEntries.add(unpack(pending.getJSONArray(i)))

    // 暂停选曲没有 nativeStart，前端提交该条目时才建立新的逻辑槽位。
    val pendingSlot = candidate
    if (activeSlotId == null && pendingSlot != null && entry != null && pendingSlot.media.entry.entryId == entry.entryId &&
      pendingSlot.media.entry.trackId == entry.trackId) {
      activate(pendingSlot.slotId)
    }
    if (activeSlotId != null && (entry?.entryId != current?.entryId || entry?.trackId != current?.trackId)) {
      return false
    }
    if (nextSession != null) resumeRequest = null
    sessionId = nextSession
    layout = nextLayout
    queueReady = true
    queueRevision = revision
    cursor = anchor
    current = if (activeSlotId != null) {
      val active = current
      if (entry != null && active?.matchesIdentity(entry) == true) {
        entry.copy(
          title = entry.title.takeIf {
            it.isNotBlank() && it != "未知曲目" && it != ("曲目 " + entry.trackId)
          } ?: active.title,
          artist = entry.artist.ifBlank { active.artist },
          album = entry.album.ifBlank { active.album },
          coverUrl = entry.coverUrl.ifBlank { active.coverUrl },
          durationMs = entry.durationMs.takeIf { it > 0L } ?: active.durationMs,
          localUri = active.localUri
        )
      } else {
        entry
      }
    } else {
      entry
    }
    upNext = nextEntries
    repeatMode = mode
    reversed = state.optBoolean("reversed", false)
    checkpointState = JSONObject(state.toString())
    playSequence = state.optString("playId").removePrefix("play-").toLongOrNull() ?: 0L
    approvedNext = null
    return true
  }

  @Synchronized
  fun clearSession() {
    candidate = null
    releaseActive(0L)
    sessionId = null
    layout = null
    queueReady = false
    upNext.clear()
    cursor = -1
    queueRevision = 0L
    current = null
    durationMs = 0L
    seekSeq = 0L
    lastError = null
    repeatMode = "off"
    reversed = false
    checkpointState = null
    playSequence = 0L
  }

  @Synchronized
  fun restoreCheckpointIfEmpty(checkpoint: JSONObject) {
    if (layout == null && current == null && candidate == null) restoreFromCheckpoint(checkpoint)
  }

  @Synchronized
  fun restoreFromCheckpoint(checkpoint: JSONObject) {
    if (!syncQueueFromJson(checkpoint)) return
    val sObj = checkpoint.getJSONObject("state")
    volume = sObj.optDouble("volume", 1.0).toFloat().coerceIn(0f, 1f)
    muted = volume == 0f
    positionMs = sObj.optLong("positionMs", 0L).coerceAtLeast(0L)
    durationMs = currentTrack()?.durationMs ?: 0L
    // 重启恢复始终进入安全暂停，等待用户或系统明确恢复意图（AND-02）
    playWhenReady = false
    playing = false
    pausedByTransientFocusLoss = false
    userPausedDuringTransientLoss = false
    approvedNext = null
    lastError = null
  }

  @Synchronized
  fun stage(media: Media, positionMs: Long, volume: Float, muted: Boolean): String {
    resumeRequest = null
    val slotId = "android-m3-${++nextSlotId}"
    candidate = Candidate(slotId, media, positionMs, volume, muted)
    return slotId
  }

  @Synchronized
  fun discardCandidate(slotId: String?): Boolean {
    val pending = candidate ?: return false
    if (slotId != null && slotId != pending.slotId) return false
    candidate = null
    return true
  }

  @Synchronized
  fun candidatePosition(slotId: String): Long? = candidate?.takeIf { it.slotId == slotId }?.positionMs

  @Synchronized
  fun currentMedia(): Media? = activeMedia

  @Synchronized
  fun activate(slotId: String): Media? {
    if (slotId == activeSlotId) return activeMedia
    val pending = candidate?.takeIf { it.slotId == slotId } ?: return null
    candidate = null
    onUserStopRequest(pending.positionMs)
    activeMedia = pending.media
    activeSlotId = slotId
    current = pending.media.entry
    durationMs = pending.media.entry.durationMs
    loadGeneration++
    queueReady = false
    seekSeq = pending.seekSeq
    setGain(pending.volume, pending.muted, slotId)
    lastError = null
    return pending.media
  }

  @Synchronized
  fun releaseActive(finalPositionMs: Long) {
    onUserStopRequest(finalPositionMs)
    activeSlotId = null
    activeMedia = null
    loadGeneration++
  }

  @Synchronized
  fun beginResumption(): Any = Any().also { resumeRequest = it }

  @Synchronized
  fun isResuming(request: Any): Boolean = resumeRequest === request

  @Synchronized
  fun resume(request: Any, media: Media): String? {
    if (!isResuming(request) || current?.matchesIdentity(media.entry) != true) return null
    resumeRequest = null
    activeMedia = media
    current = media.entry
    durationMs = media.entry.durationMs
    if (activeSlotId == null) activeSlotId = "android-m3-${++nextSlotId}"
    loadGeneration++
    onUserPlayRequest()
    return activeSlotId
  }

  @Synchronized
  fun isApproved(plan: PlannedNext): Boolean = approvedNext === plan

  @Synchronized
  fun isActiveSlot(slotId: String?): Boolean = !slotId.isNullOrBlank() && slotId == activeSlotId

  @Synchronized
  fun currentTrack(): TrackEntry? = current

  private fun adjacent(direction: Int): PlannedNext? {
    if (!queueReady) return null
    val order = layout?.order ?: return null
    if (order.isEmpty()) return null
    val step = if (reversed) -direction else direction
    val index = when {
      cursor >= 0 -> cursor + step
      step > 0 -> 0
      else -> order.lastIndex
    }
    val target = when {
      index in order.indices -> index
      repeatMode == "all" -> (index + order.size) % order.size
      else -> return null
    }
    return PlannedNext(unpack(order[target]), target, fromUpNext = false)
  }

  @Synchronized
  fun planApprovedNext(automatic: Boolean = true): PlannedNext? {
    if (!queueReady) return null
    val entry = current ?: return null
    val plan = when {
      automatic && repeatMode == "one" -> PlannedNext(entry, cursor, fromUpNext = false)
      upNext.isNotEmpty() -> PlannedNext(upNext.first(), cursor, fromUpNext = true)
      else -> adjacent(1) ?: return null
    }
    approvedNext = plan
    return plan
  }

  @Synchronized
  fun planPrevious(): PlannedNext? {
    val plan = adjacent(-1) ?: return null
    approvedNext = plan
    return plan
  }

  @Synchronized
  fun consumeAutoTransition(transitionedEntryId: Long, media: Media? = null): TrackEntry? {
    val plan = approvedNext ?: return null
    if (plan.entry.entryId != transitionedEntryId) return null
    return advanceToPlanned(plan, media)
  }

  // 解析成功或 Media3 确认转换后才消费计划。队列重排、停止或新计划都会撤销旧引用。
  @Synchronized
  fun advanceToPlanned(plan: PlannedNext, media: Media? = null): TrackEntry? {
    if (!isApproved(plan)) return null
    if (media != null && !media.entry.matchesIdentity(plan.entry)) return null
    resumeRequest = null
    activeMedia = media
    approvedNext = null
    if (plan.fromUpNext) upNext.removeFirst()
    if (current?.entryId != plan.entry.entryId) queueRevision++
    playSequence++
    current = media?.entry ?: plan.entry
    cursor = plan.cursor
    positionMs = 0L
    durationMs = current?.durationMs ?: plan.entry.durationMs
    lastError = null
    loadGeneration++
    return current
  }

  @Synchronized
  fun onUserPlayRequest() {
    resumeRequest = null
    playWhenReady = true
    pausedByTransientFocusLoss = false
    userPausedDuringTransientLoss = false
    lastError = null
  }

  @Synchronized
  fun onUserPauseRequest(currentPositionMs: Long) {
    resumeRequest = null
    playWhenReady = false
    playing = false
    positionMs = currentPositionMs.coerceAtLeast(0L)
    if (pausedByTransientFocusLoss) {
      userPausedDuringTransientLoss = true
    }
  }

  @Synchronized
  fun onUserStopRequest(currentPositionMs: Long) {
    resumeRequest = null
    playWhenReady = false
    playing = false
    positionMs = currentPositionMs.coerceAtLeast(0L)
    pausedByTransientFocusLoss = false
    userPausedDuringTransientLoss = true
    approvedNext = null
  }

  /**
   * 临时失焦（如导航播报/短暂来电）：仅在当时处于播放意图时记下可恢复标记。
   */
  @Synchronized
  fun onTransientFocusLoss(currentPositionMs: Long) {
    positionMs = currentPositionMs.coerceAtLeast(0L)
    if (playWhenReady) {
      pausedByTransientFocusLoss = true
      userPausedDuringTransientLoss = false
    }
    playing = false
  }

  /**
   * 临时失焦结束：仅当期间用户未主动暂停/停止时才允许自动恢复播放（AND-02）。
   */
  @Synchronized
  fun onFocusRegained(): Boolean {
    val shouldResume = pausedByTransientFocusLoss && !userPausedDuringTransientLoss && playWhenReady
    pausedByTransientFocusLoss = false
    userPausedDuringTransientLoss = false
    return shouldResume
  }

  /**
   * 永久失焦、耳机拔出或蓝牙断连：立刻暂停并清除自动恢复标记，绝不误外放（AND-02）。
   */
  @Synchronized
  fun onDeviceLostOrPermanentFocusLoss(currentPositionMs: Long) {
    resumeRequest = null
    positionMs = currentPositionMs.coerceAtLeast(0L)
    playWhenReady = false
    playing = false
    pausedByTransientFocusLoss = false
    userPausedDuringTransientLoss = true
  }

  @Synchronized
  fun onPlaybackStateUpdated(isPlaying: Boolean, posMs: Long, durMs: Long) {
    playing = isPlaying
    positionMs = posMs.coerceAtLeast(0L)
    if (durMs > 0L) durationMs = durMs
  }

  @Synchronized
  fun acceptSeek(targetMs: Long, seq: Long, slotId: String? = null): Boolean {
    if (slotId != null && slotId != activeSlotId) {
      val pending = candidate?.takeIf { it.slotId == slotId } ?: return false
      if (seq <= pending.seekSeq) return false
      pending.seekSeq = seq
      pending.positionMs = targetMs
      return true
    }
    if (seq > 0L && seq < seekSeq) return false
    seekSeq = if (seq > 0L) seq else seekSeq + 1
    positionMs = targetMs.coerceAtLeast(0L)
    return true
  }

  @Synchronized
  fun gainTarget(): String? = activeSlotId ?: candidate?.slotId

  @Synchronized
  fun setGain(vol: Float, isMuted: Boolean, slotId: String): Boolean {
    if (slotId != activeSlotId) {
      val pending = candidate?.takeIf { it.slotId == slotId } ?: return false
      pending.volume = vol
      pending.muted = isMuted
      return true
    }
    volume = vol.coerceIn(0f, 1f)
    muted = isMuted || volume == 0f
    return true
  }

  /**
   * 后台无 WebView 时解析或播放失败：记录结构化可恢复错误并置为安全暂停，保留恢复点（AND-02）。
   */
  @Synchronized
  fun recordRecoverableError(code: String, entryId: Long? = current?.entryId) {
    resumeRequest = null
    playWhenReady = false
    playing = false
    pausedByTransientFocusLoss = false
    approvedNext = null
    lastError = PlaybackError(code = code, entryId = entryId, recoverable = true)
  }

  @Synchronized
  fun shouldContinueOnTaskRemoved(): Boolean = playWhenReady && currentTrack() != null

  @Synchronized
  fun snapshot(): Snapshot = Snapshot(
    sessionId = sessionId,
    revision = ++snapshotRevision,
    playId = if (queueReady && current != null) "play-$playSequence" else null,
    activeSlotId = activeSlotId,
    loadGeneration = loadGeneration,
    queueRevision = queueRevision,
    cursor = cursor,
    upNextCount = upNext.size,
    seekSeq = seekSeq,
    currentEntry = currentTrack(),
    playWhenReady = playWhenReady,
    playing = playing,
    positionMs = positionMs,
    durationMs = durationMs,
    volume = volume,
    muted = muted,
    repeatMode = repeatMode,
    shuffle = layout?.shuffled == true,
    reversed = reversed,
    approvedNextEntryId = approvedNext?.entry?.entryId,
    lastError = lastError
  )

  /**
   * 序列化为 D1 `HeadlessSaveRequest` 兼容 JSON，便于无 Activity 期间随时回写 Rust 存档。
   */
  @Synchronized
  fun buildCheckpointSaveJson(revision: Long): JSONObject? {
    if (!queueReady) return null
    val cur = current ?: return null
    val queue = layout ?: return null
    val upNextArr = JSONArray()
    upNext.forEach { entry ->
      upNextArr.put(JSONArray().put(entry.entryId).put(entry.trackId))
    }
    val projectedTrack = JSONObject()
      .put("id", cur.trackId)
      .put("name", cur.title.ifBlank { "未知曲目" })
      .put("dt", cur.durationMs.coerceAtLeast(durationMs))
      .put(
        "artists",
        JSONArray().apply {
          if (cur.artist.isNotBlank()) {
            put(JSONObject().put("name", cur.artist))
          }
        }
      )
      .put(
        "album",
        JSONObject()
          .put("name", cur.album)
          .apply {
            if (cur.coverUrl.isNotBlank()) put("picUrl", cur.coverUrl)
          }
      )

    val previousTrack = checkpointState?.optJSONObject("track")
    val previousEntryId = checkpointState?.optLong("current", Long.MIN_VALUE)
    val sameEntry = previousEntryId == cur.entryId && previousTrack?.opt("id") == cur.trackId
    val trackObj = if (sameEntry) {
      previousTrack?.let { JSONObject(it.toString()) } ?: projectedTrack
    } else {
      projectedTrack
    }
    if (cur.title.isNotBlank() && cur.title != "未知曲目" && cur.title != "曲目 ${cur.trackId}") {
      trackObj.put("name", cur.title)
    }
    if (cur.artist.isNotBlank()) {
      trackObj.put(
        "artists",
        JSONArray().put(JSONObject().put("name", cur.artist))
      )
    }
    if (cur.album.isNotBlank() || cur.coverUrl.isNotBlank()) {
      val album = trackObj.optJSONObject("album")?.let { JSONObject(it.toString()) } ?: JSONObject()
      if (cur.album.isNotBlank()) album.put("name", cur.album)
      if (cur.coverUrl.isNotBlank()) album.put("picUrl", cur.coverUrl)
      trackObj.put("album", album)
    }
    trackObj.put("dt", cur.durationMs.coerceAtLeast(durationMs))
    val stateObj = checkpointState?.let { JSONObject(it.toString()) } ?: JSONObject()
      .put("source", JSONObject.NULL)
      .put("volumeBeforeMuted", if (volume > 0f) volume.toDouble() else 0.8)
      .put("personalFm", false)
      .put("fmTrack", JSONObject.NULL)
      .put("fmNext", JSONObject.NULL)
      .put("lastScrobbled", JSONObject.NULL)
    stateObj
      .put("queueRevision", queueRevision)
      .put("cursor", cursor)
      .put("current", cur.entryId)
      .put("track", trackObj)
      .put("upNext", upNextArr)
      .put("repeatMode", repeatMode)
      .put("reversed", reversed)
      .put("volume", volume.toDouble())
      .put("positionMs", positionMs)
      .put("playWhenReady", playWhenReady)
      .put("playId", "play-$playSequence")

    return JSONObject()
      .put("revision", revision)
      .put("queue", queue.raw)
      .put("state", stateObj)
  }

  private fun unpack(pair: JSONArray): TrackEntry {
    val id = pair.get(1)
    return TrackEntry(
      entryId = pair.getLong(0),
      trackId = id,
      title = "曲目 $id",
      isLocal = id is String && id.startsWith("local:")
    )
  }

  private fun TrackEntry.matchesIdentity(other: TrackEntry): Boolean =
    entryId == other.entryId && trackId == other.trackId

  private fun formatArtists(arr: JSONArray?): String {
    if (arr == null) return ""
    return buildList {
      for (i in 0 until arr.length()) {
        val name = arr.optJSONObject(i)?.optString("name", "")?.trim().orEmpty()
        if (name.isNotEmpty()) add(name)
      }
    }.joinToString(" / ")
  }
}

internal fun needsTrackMetadata(entry: AndroidPlaybackCoordinator.TrackEntry): Boolean {
  val title = entry.title.trim()
  return title.isEmpty() ||
    title == "未知曲目" ||
    title == "曲目 " + entry.trackId
}

internal fun enrichTrackEntry(
  entry: AndroidPlaybackCoordinator.TrackEntry,
  metadata: JSONObject?
): AndroidPlaybackCoordinator.TrackEntry? {
  if (metadata == null || metadata.optLong("entryId", -1L) != entry.entryId) return null
  if (metadata.optString("trackId", "") != entry.trackId.toString()) return null
  val title = metadata.optString("title", "").trim()
  val artist = metadata.optString("artist", "").trim()
  val album = metadata.optString("album", "").trim()
  val coverUrl = metadata.optString("coverUrl", "").trim()
  val durationMs = metadata.optLong("durationMs", 0L).coerceAtLeast(0L)
  return entry.copy(
    title = title.ifBlank { entry.title },
    artist = artist.ifBlank { entry.artist },
    album = album.ifBlank { entry.album },
    coverUrl = coverUrl.ifBlank { entry.coverUrl },
    durationMs = durationMs.takeIf { it > 0L } ?: entry.durationMs
  )
}

internal fun mediaItemMetadata(entry: AndroidPlaybackCoordinator.TrackEntry): JSONObject =
  JSONObject()
    .put("title", entry.title)
    .put("artist", entry.artist)
    .put("album", entry.album)
    .put("coverUrl", entry.coverUrl)
    .put("durationMs", entry.durationMs.coerceAtLeast(0L))
