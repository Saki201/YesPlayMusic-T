package __YPM_PACKAGE__

import android.content.ContextWrapper
import android.content.pm.ApplicationInfo
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.nio.file.Files
import javax.crypto.Cipher
import javax.crypto.SecretKey
import javax.crypto.spec.SecretKeySpec

/**
 * A1 Android 原生播放协调器 JVM 单元测试（覆盖 AND-01 / AND-02 核心状态机契约）。
 */
class AndroidCoordinatorTest {
  @Test
  fun spectrumDoesNotReadOffloadOrModifyPcmAndPublishesOnlyCompleteWindows() {
    val meter = NativePlaybackService.SpectrumMeter()
    val buffer = java.nio.ByteBuffer.allocate(4096).order(java.nio.ByteOrder.LITTLE_ENDIAN)
    repeat(1024) { i ->
      val value = (32767 * kotlin.math.sin(2 * Math.PI * 64 * i / 1024)).toInt().toShort()
      buffer.putShort(value).putShort(value)
    }
    val original = buffer.array().clone()
    meter.configure("audio/mpeg", 2, androidx.media3.common.C.ENCODING_PCM_16BIT)
    assertNull(meter.read())
    meter.consume(buffer, 0)
    assertNull(meter.read())
    meter.configure("audio/raw", 2, androidx.media3.common.C.ENCODING_PCM_16BIT)
    meter.consume(buffer, 0)
    assertNull(meter.read())
    buffer.position(2048)
    meter.consume(buffer, 0)
    assertNull(meter.read())
    buffer.position(4096)
    meter.consume(buffer, 2048)
    val frame = JSONArray(requireNotNull(meter.read()))
    assertEquals(65, frame.length())
    assertEquals(180, frame.getInt(0))
    assertTrue(frame.getInt(11) > 220)
    assertEquals(255, frame.getInt(33))
    assertEquals(4096, buffer.position())
    assertArrayEquals(original, buffer.array())
    meter.consume(buffer, 0)
    meter.reset()
    assertNull(meter.read())
  }

  private fun AndroidPlaybackCoordinator.beginPrepare(entry: AndroidPlaybackCoordinator.TrackEntry, positionMs: Long): String {
    val slot = stage(AndroidPlaybackCoordinator.Media(entry, "file:///fixture.wav", "local", null, "audio/wav"), positionMs, 1f, false)
    requireNotNull(activate(slot))
    return slot
  }

  @Test
  fun coldStartBufferingKeepsPlaybackIntentUntilActivationOrRelease() {
    val coord = AndroidPlaybackCoordinator()
    val entry = AndroidPlaybackCoordinator.TrackEntry(7L, 42L, "冷启动")
    val slotId = coord.beginPrepare(entry, 8_000L)
    coord.onUserPlayRequest()
    coord.onPlaybackStateUpdated(false, 8_000L, 120_000L)
    val buffering = coord.snapshot().playbackJson()
    assertEquals(slotId, buffering.getString("activeSlotId"))
    assertTrue(buffering.getBoolean("playWhenReady"))
    assertFalse(buffering.getBoolean("playing"))
    assertTrue(coord.shouldContinueOnTaskRemoved())

    coord.onPlaybackStateUpdated(true, 8_040L, 120_000L)
    val started = coord.snapshot().playbackJson()
    assertTrue(started.getBoolean("playing"))
    assertTrue(started.getLong("revision") > buffering.getLong("revision"))
    assertEquals(buffering.getLong("loadGeneration"), started.getLong("loadGeneration"))
    coord.releaseActive(8_040L)
    assertFalse(coord.shouldContinueOnTaskRemoved())
    assertNull(coord.activate(slotId))
  }

  @Test
  fun candidateGainDoesNotChangeOutgoingPlayback() {
    val coord = AndroidPlaybackCoordinator()
    val entry = AndroidPlaybackCoordinator.TrackEntry(7L, 42L, "交接")
    val old = coord.beginPrepare(entry, 0L)
    val next = coord.stage(requireNotNull(coord.currentMedia()), 0L, 0f, true)
    assertTrue(coord.setGain(0.7f, false, next))
    assertEquals(1f, coord.snapshot().volume, 0f)
    assertNotNull(coord.activate(next))
    assertFalse(coord.setGain(0f, true, old))
    assertEquals(0.7f, coord.snapshot().volume, 0f)
    assertFalse(coord.snapshot().muted)
  }

  @Test
  fun cancelledColdStartCannotTakeOverTheRetriedSlot() {
    val coord = AndroidPlaybackCoordinator()
    val entry = AndroidPlaybackCoordinator.TrackEntry(7L, 42L, "重新播放")
    val media = AndroidPlaybackCoordinator.Media(entry, "file:///fixture.wav", "local", null, "audio/wav")
    val expired = coord.stage(media, 0L, 0f, false)
    assertTrue(coord.discardCandidate(expired))
    assertNull(coord.snapshot().activeSlotId)
    assertFalse(coord.shouldContinueOnTaskRemoved())

    val retry = coord.stage(media, 7_000L, 0f, false)
    assertNull(coord.activate(expired))
    assertFalse(coord.discardCandidate(expired))
    assertEquals(media, coord.activate(retry))
    assertEquals(7_000L, coord.snapshot().positionMs)
    assertTrue(coord.isActiveSlot(retry))
  }

  @Test
  fun checkpointPreservesFrontendMetadataAndAdvancesTheSharedListeningIdentity() {
    val coord = AndroidPlaybackCoordinator()
    val payload = sampleQueueJson()
    val source = JSONObject().put("type", "playlist").put("id", 90210)
    val state = payload.getJSONObject("state")
      .put("source", source)
      .put("volumeBeforeMuted", 0.63)
      .put("personalFm", true)
      .put("fmTrack", JSONObject().put("id", 11).put("name", "FM 当前").put("dt", 1000))
      .put("fmNext", JSONObject().put("id", 12).put("name", "FM 后继").put("dt", 1000))
      .put("playId", "play-27")
      .put("lastScrobbled", "play-26")
    coord.restoreFromCheckpoint(payload)
    val before = coord.snapshot().playbackJson()
    assertEquals("play-27", before.getString("playId"))
    var saved = requireNotNull(coord.buildCheckpointSaveJson(1L)).getJSONObject("state")
    for (key in listOf("source", "volumeBeforeMuted", "personalFm", "fmTrack", "fmNext", "playId", "lastScrobbled", "track")) {
      assertEquals(key, state.opt(key).toString(), saved.opt(key).toString())
    }
    assertEquals(5L, coord.planApprovedNext()?.entry?.entryId)
    requireNotNull(coord.consumeAutoTransition(5L))
    val after = coord.snapshot().playbackJson()
    assertTrue(after.getLong("revision") > before.getLong("revision"))
    assertEquals("play-28", after.getString("playId"))
    saved = requireNotNull(coord.buildCheckpointSaveJson(2L)).getJSONObject("state")
    assertEquals("play-28", saved.getString("playId"))
    assertEquals("play-26", saved.getString("lastScrobbled"))
    assertEquals(source.toString(), saved.getJSONObject("source").toString())
    assertEquals(5L, saved.getLong("current"))
  }

  private fun sampleQueueJson(): JSONObject {
    val stream = requireNotNull(javaClass.getResourceAsStream("/playback-queue.json"))
    return stream.bufferedReader().use { JSONObject(it.readText()) }
  }

  @Test
  fun and01_singleApprovedSuccessorPreventsDoubleAdvance() {
    val coord = AndroidPlaybackCoordinator()
    coord.syncQueueFromJson(sampleQueueJson())

    val plan = coord.planApprovedNext(automatic = true)
    assertNotNull(plan)
    assertEquals(5L, plan!!.entry.entryId)

    // 实际媒体转换事件消费计划并前进世代
    val transitioned = coord.consumeAutoTransition(5L)
    assertEquals(5L, transitioned?.entryId)
    assertEquals(5L, coord.currentTrack()?.entryId)
    assertNull(coord.consumeAutoTransition(5L))
    assertEquals(6L, coord.snapshot().queueRevision)

    // 恢复当前插播项目后继续消费下一首插播，再按倒序从原锚点前进。
    val saved = requireNotNull(coord.buildCheckpointSaveJson(1L))
    assertEquals(1, saved.getJSONObject("state").getInt("cursor"))
    val restored = AndroidPlaybackCoordinator()
    restored.restoreFromCheckpoint(JSONObject(saved.toString()))
    assertEquals(5L, restored.currentTrack()?.entryId)
    assertEquals(6L, restored.snapshot().queueRevision)
    for (id in listOf(6L, 4L, 2L, 1L, 3L)) {
      assertEquals(id, restored.planApprovedNext()?.entry?.entryId)
      val entry = requireNotNull(restored.consumeAutoTransition(id))
      val state = restored.buildCheckpointSaveJson(id)!!.getJSONObject("state")
      val trackId = state.getJSONObject("track").get("id")
      if (id == 4L) assertEquals("007", trackId)
      if (id == 1L || id == 3L) assertTrue(trackId is Number)
      assertEquals(entry.trackId, trackId)
      assertEquals(if (id == 6L) 1 else listOf(4L, 3L, 1L, 2L).indexOf(id), state.getInt("cursor"))
    }
  }

  @Test
  fun enrichedSuccessorMetadataFeedsMediaItemAndCheckpoint() {
    val coord = AndroidPlaybackCoordinator()
    coord.syncQueueFromJson(sampleQueueJson())
    val plan = requireNotNull(coord.planApprovedNext(automatic = true))
    val metadata = JSONObject()
      .put("entryId", plan.entry.entryId)
      .put("trackId", plan.entry.trackId.toString())
      .put("title", "真实曲名")
      .put("artist", "歌手甲 / 歌手乙")
      .put("album", "真实专辑")
      .put("coverUrl", "https://p1.music.126.net/cover.jpg")
      .put("durationMs", 201_234L)
    val enriched = requireNotNull(enrichTrackEntry(plan.entry, metadata))
    val media = AndroidPlaybackCoordinator.Media(
      enriched,
      "https://audio.example/track.mp3",
      "remote",
      "exhigh",
      "audio/mpeg"
    )

    val mediaMetadata = mediaItemMetadata(media.entry)
    assertEquals("真实曲名", mediaMetadata.getString("title"))
    assertEquals("歌手甲 / 歌手乙", mediaMetadata.getString("artist"))
    assertEquals("真实专辑", mediaMetadata.getString("album"))
    assertEquals("https://p1.music.126.net/cover.jpg", mediaMetadata.getString("coverUrl"))
    assertEquals(201_234L, mediaMetadata.getLong("durationMs"))

    val current = coord.consumeAutoTransition(plan.entry.entryId, media)
    assertEquals(enriched, current)
    val savedTrack = requireNotNull(coord.buildCheckpointSaveJson(2L))
      .getJSONObject("state")
      .getJSONObject("track")
    assertEquals("真实曲名", savedTrack.getString("name"))
    assertEquals("歌手甲 / 歌手乙", savedTrack.getJSONArray("artists").getJSONObject(0).getString("name"))
    assertEquals("真实专辑", savedTrack.getJSONObject("album").getString("name"))
    assertEquals("https://p1.music.126.net/cover.jpg", savedTrack.getJSONObject("album").getString("picUrl"))
    assertEquals(201_234L, savedTrack.getLong("dt"))
  }

  @Test
  fun lateResolvedMediaCannotReplaceAnotherQueueEntry() {
    val coord = AndroidPlaybackCoordinator()
    coord.syncQueueFromJson(sampleQueueJson())
    val plan = requireNotNull(coord.planApprovedNext(automatic = true))
    val wrongEntry = plan.entry.copy(entryId = plan.entry.entryId + 100L)
    val staleMedia = AndroidPlaybackCoordinator.Media(
      wrongEntry,
      "https://audio.example/stale.mp3",
      "remote",
      "exhigh",
      "audio/mpeg"
    )

    assertNull(coord.advanceToPlanned(plan, staleMedia))
    assertEquals(3L, coord.currentTrack()?.entryId)
    assertTrue(coord.isApproved(plan))
  }

  @Test
  fun frontendMetadataSkipsLookupAndResumptionKeepsEnrichedMetadata() {
    val complete = AndroidPlaybackCoordinator.TrackEntry(
      entryId = 8L,
      trackId = 42,
      title = "前端曲名",
      artist = "前端歌手",
      album = "前端专辑",
      coverUrl = "https://p1.music.126.net/frontend.jpg",
      durationMs = 180_000L
    )
    assertFalse(needsTrackMetadata(complete))
    assertTrue(needsTrackMetadata(complete.copy(title = "曲目 42", artist = "", album = "", coverUrl = "", durationMs = 0L)))

    val coord = AndroidPlaybackCoordinator()
    coord.restoreFromCheckpoint(sampleQueueJson())
    val request = coord.beginResumption()
    val current = requireNotNull(coord.currentTrack())
    val enriched = current.copy(
      title = "恢复后的真实曲名",
      artist = "恢复歌手",
      album = "恢复专辑",
      coverUrl = "https://p1.music.126.net/resume.jpg",
      durationMs = 222_000L
    )
    val media = AndroidPlaybackCoordinator.Media(
      enriched,
      "https://audio.example/resume.mp3",
      "remote",
      "exhigh",
      "audio/mpeg"
    )
    assertNotNull(coord.resume(request, media))
    assertEquals(enriched, coord.currentTrack())
    val saved = requireNotNull(coord.buildCheckpointSaveJson(3L))
      .getJSONObject("state")
      .getJSONObject("track")
    assertEquals("恢复后的真实曲名", saved.getString("name"))
    assertEquals("恢复歌手", saved.getJSONArray("artists").getJSONObject(0).getString("name"))
    assertEquals("恢复专辑", saved.getJSONObject("album").getString("name"))
    assertEquals("https://p1.music.126.net/resume.jpg", saved.getJSONObject("album").getString("picUrl"))
    assertEquals(222_000L, saved.getLong("dt"))
  }

  @Test
  fun stateOnlySyncReusesLayoutAndRevokesOldPlan() {
    val coord = AndroidPlaybackCoordinator()
    val payload = sampleQueueJson()
    val state = payload.getJSONObject("state")
    val delta = JSONObject().put("state", state)
    assertFalse(coord.syncQueueFromJson(delta))
    assertTrue(coord.syncQueueFromJson(payload))
    val old = requireNotNull(coord.planApprovedNext())
    state.put("repeatMode", "one").put("queueRevision", 6)
    assertTrue(coord.syncQueueFromJson(delta))
    assertNull(coord.advanceToPlanned(old))
    assertEquals(3L, coord.planApprovedNext()?.entry?.entryId)
    assertEquals(5L, coord.planApprovedNext(automatic = false)?.entry?.entryId)
    assertFalse(coord.syncQueueFromJson(delta.put("state", sampleQueueJson().getJSONObject("state"))))
    assertEquals(6L, coord.snapshot().queueRevision)
    // 完整的新会话可以从更低的版本开始。
    assertTrue(coord.syncQueueFromJson(sampleQueueJson()))
    assertEquals(5L, coord.snapshot().queueRevision)
  }

  @Test
  fun revisionIsMonotonicWithinSessionAndNewSessionRequiresLayout() {
    val coord = AndroidPlaybackCoordinator()
    val full = sampleQueueJson().put("sessionId", "session-a")
    val update = JSONObject().put("sessionId", "session-a")
      .put("state", sampleQueueJson().getJSONObject("state").put("queueRevision", 6L))
    assertTrue(coord.syncQueueFromJson(full))
    assertTrue(coord.syncQueueFromJson(update))
    val plan = requireNotNull(coord.planApprovedNext())
    assertFalse(coord.syncQueueFromJson(full))
    update.getJSONObject("state").put("queueRevision", 5L)
    assertFalse(coord.syncQueueFromJson(update))
    update.getJSONObject("state").put("queueRevision", 7L)
    assertFalse(coord.syncQueueFromJson(update.put("sessionId", "session-b")))
    assertTrue(coord.isApproved(plan))
    assertEquals(6L, coord.snapshot().queueRevision)
    assertTrue(coord.syncQueueFromJson(full.put("sessionId", "session-b")))
    assertEquals("session-b", coord.snapshot().sessionId)
    assertEquals(5L, coord.snapshot().queueRevision)
    assertNull(coord.advanceToPlanned(plan))
  }

  @Test
  fun accountChangeDiscardsSlotQueueAndPendingPlayback() {
    val coord = AndroidPlaybackCoordinator()
    val entry = AndroidPlaybackCoordinator.TrackEntry(3L, 42, "重复曲目")
    val oldSlot = coord.beginPrepare(entry, 100L)
    val payload = sampleQueueJson().put("sessionId", "session-a")
    assertTrue(coord.syncQueueFromJson(payload))
    coord.onUserPlayRequest()
    val plan = requireNotNull(coord.planApprovedNext())
    assertEquals(oldSlot, coord.snapshot().activeSlotId)
    coord.clearSession()
    val snapshot = coord.snapshot()
    assertNull(snapshot.sessionId)
    assertNull(snapshot.activeSlotId)
    assertNull(snapshot.currentEntry)
    assertNull(coord.advanceToPlanned(plan))
    assertNull(coord.buildCheckpointSaveJson(1L))
    assertFalse(snapshot.playWhenReady)
    assertFalse(coord.isActiveSlot(oldSlot))
    payload.remove("queue")
    assertFalse(coord.syncQueueFromJson(payload))
    coord.restoreFromCheckpoint(sampleQueueJson())
    assertEquals(3L, coord.currentTrack()?.entryId)
    coord.beginPrepare(entry, 0L)
    assertFalse(coord.isActiveSlot(oldSlot))
  }

  @Test
  fun tenThousandEntriesAndLongUpNextKeepTheirIdentityAtTheBoundary() {
    val coord = AndroidPlaybackCoordinator()
    val payload = sampleQueueJson()
    val entries = JSONArray()
    for (id in 1..10_000) entries.put(JSONArray().put(id).put(42))
    val pending = JSONArray()
    for (id in 10_001..10_201) pending.put(JSONArray().put(id).put(42))
    payload.getJSONObject("queue").put("entries", entries).put("shuffled", JSONObject.NULL)
    payload.getJSONObject("state")
      .put("cursor", 9998)
      .put("current", 9999)
      .put("upNext", pending)
      .put("repeatMode", "off")
      .put("reversed", false)
    assertTrue(coord.syncQueueFromJson(payload))
    for (id in 10_001L..10_201L) {
      assertEquals(id, coord.planApprovedNext()?.entry?.entryId)
      assertEquals(id, coord.consumeAutoTransition(id)?.entryId)
    }
    assertEquals(10_000L, coord.planApprovedNext()?.entry?.entryId)
    assertNotNull(coord.consumeAutoTransition(10_000L))
    assertNull(coord.planApprovedNext())
    assertNull(coord.planApprovedNext(automatic = false))
    val saved = requireNotNull(coord.buildCheckpointSaveJson(1L))
    assertEquals(9999, saved.getJSONObject("state").getInt("cursor"))
    assertEquals(10_000, saved.getJSONObject("queue").getJSONArray("entries").length())
  }

  @Test
  fun pendingPlanCannotOverridePauseDeviceLossOrStop() {
    val coord = AndroidPlaybackCoordinator()
    coord.syncQueueFromJson(sampleQueueJson())
    coord.onUserPlayRequest()
    val pending = requireNotNull(coord.planApprovedNext(automatic = false))
    coord.onUserPauseRequest(30_000L)
    assertEquals(5L, coord.advanceToPlanned(pending)?.entryId)
    assertFalse(coord.snapshot().playWhenReady)
    coord.onUserPlayRequest()
    val afterDisconnect = requireNotNull(coord.planApprovedNext(automatic = false))
    coord.onDeviceLostOrPermanentFocusLoss(10_000L)
    assertEquals(6L, coord.advanceToPlanned(afterDisconnect)?.entryId)
    assertFalse(coord.snapshot().playWhenReady)
    val afterStop = requireNotNull(coord.planApprovedNext(automatic = false))
    coord.onUserStopRequest(0)
    assertNull(coord.advanceToPlanned(afterStop))
    assertEquals(6L, coord.currentTrack()?.entryId)
  }

  @Test
  fun stagedTrackCannotPersistThePreviousCursor() {
    val coord = AndroidPlaybackCoordinator()
    val payload = sampleQueueJson()
    coord.syncQueueFromJson(payload)
    val oldPlan = requireNotNull(coord.planApprovedNext())
    coord.beginPrepare(AndroidPlaybackCoordinator.TrackEntry(2L, "local:a", "本地曲目"), 100L)
    assertNull(coord.advanceToPlanned(oldPlan))
    assertNull(coord.planApprovedNext())
    assertNull(coord.buildCheckpointSaveJson(1L))
    payload.remove("queue")
    val state = payload.getJSONObject("state")
    state.put("current", 2L).put("cursor", 3).put("queueRevision", 6L)
    state.getJSONObject("track").put("id", "local:a")
    assertTrue(coord.syncQueueFromJson(payload))
    val saved = requireNotNull(coord.buildCheckpointSaveJson(2L))
    assertEquals(3, saved.getJSONObject("state").getInt("cursor"))
    assertEquals(2L, saved.getJSONObject("state").getLong("current"))
  }

  @Test
  fun and02_transientFocusLossRespectsUserPauseAndDeviceLostNeverAutoResumes() {
    val coord = AndroidPlaybackCoordinator()
    coord.syncQueueFromJson(sampleQueueJson())
    coord.onUserPlayRequest()

    // 临时失焦期间用户未手动暂停 -> 焦点恢复允许续播
    coord.onTransientFocusLoss(12_000L)
    assertTrue(coord.onFocusRegained())

    // 临时失焦期间用户主动暂停 -> 焦点恢复绝不意外起播
    coord.onTransientFocusLoss(24_000L)
    coord.onUserPauseRequest(24_000L)
    assertFalse(coord.onFocusRegained())
    assertFalse(coord.snapshot().playWhenReady)

    // 耳机拔出 / 蓝牙断连 -> 立刻暂停并禁止续播
    coord.onUserPlayRequest()
    coord.onDeviceLostOrPermanentFocusLoss(30_000L)
    assertFalse(coord.snapshot().playWhenReady)
    assertFalse(coord.onFocusRegained())
  }

  @Test
  fun and02_checkpointRestoreStartsSafelyPausedAndBackgroundErrorPreservesRecoveryPoint() {
    val coord = AndroidPlaybackCoordinator()
    val checkpoint = JSONObject()
      .put(
        "queue",
        JSONObject()
          .put(
            "entries",
            JSONArray()
              .put(JSONArray().put(1L).put(1901371647L))
              .put(JSONArray().put(2L).put("local:a"))
          )
          .put("shuffled", JSONObject.NULL)
      )
      .put(
        "state",
        JSONObject()
          .put("cursor", 0)
          .put("current", 1L)
          .put("upNext", JSONArray())
          .put("track", JSONObject().put("id", 1901371647L).put("name", "Restored").put("dt", 180_000L))
          .put("repeatMode", "all")
          .put("reversed", false)
          .put("volume", 0.75)
          .put("volumeBeforeMuted", 0.75)
          .put("personalFm", false)
          .put("positionMs", 45_600L)
          .put("playWhenReady", true)
      )

    coord.restoreFromCheckpoint(checkpoint)
    val snap = coord.snapshot()
    assertEquals(1L, snap.currentEntry?.entryId)
    assertEquals(45_600L, snap.positionMs)
    assertFalse(snap.playWhenReady)

    // 后台无 WebView 解析失败时保留恢复点并记录可恢复错误
    coord.recordRecoverableError("AUTH_REQUIRED", 2L)
    val errSnap = coord.snapshot()
    assertEquals("AUTH_REQUIRED", errSnap.lastError?.code)
    assertTrue(errSnap.lastError?.recoverable == true)
    assertFalse(errSnap.playWhenReady)
    assertNotNull(coord.buildCheckpointSaveJson(5L))
  }

  @Test
  fun failedAccountSwitchKeepsEncryptedProfileInItsOriginalScope() {
    val root = Files.createTempDirectory("ypm-profile-save-failure").toFile()
    try {
      val context = profileContext(root)
      val playback = File(root, "playback").apply { mkdirs() }
      val oldScope = "account-12"
      val newScope = "account-99"
      val oldCookie = "MUSIC_U=old-cookie"
      val fixtureKey = SecretKeySpec(ByteArray(32) { (it + 1).toByte() }, "AES")
      val oldCiphertext = encryptProfileFixture(oldScope, oldCookie, fixtureKey)
      val profileFile = File(playback, "active.android-ks").apply { writeBytes(oldCiphertext) }
      val mutationStore = InMemoryProfileMutationStore()
      assertTrue(ProfileMutationGate(mutationStore).beginMutation())

      val saved = AndroidProfileVault.save(
        context,
        newScope,
        "MUSIC_U=new-cookie",
        { false },
        { false },
        { false }
      )

      assertFalse(saved)
      assertArrayEquals(oldCiphertext, profileFile.readBytes())
      assertFalse(File(playback, "active.android-ks.revoked").exists())

      // 三种 Vault 撤权路径全失败后，独立 mutation lock 阻止冷启动消费仍可解密的旧档。
      val coldStartGate = ProfileMutationGate(mutationStore)
      assertTrue(coldStartGate.hasPendingMutation())
      val canRestoreOldAccount = headlessRustInitializationAllowed(
        profileReady = false,
        mutationPending = coldStartGate.hasPendingMutation(),
        allowProfileSync = false
      )
      val coldStartProfile = if (canRestoreOldAccount) {
        AndroidProfileVault.load(context) { fixtureKey }
      } else {
        null
      }
      assertNull(coldStartProfile)
      // 旧档本身仍能解密，证明阻断来自持久锁门控而非密文已被破坏。
      assertEquals(oldScope, AndroidProfileVault.load(context) { fixtureKey }?.scope)
      assertEquals(oldCookie, AndroidProfileVault.load(context) { fixtureKey }?.cookie)
      assertFalse(newScope == coldStartProfile?.scope)
    } finally {
      root.deleteRecursively()
    }
  }

  @Test
  fun nativeBackendAvailabilityRequiresProfileAndJni() {
    assertEquals("PROFILE_PERSIST_FAILED", nativePlaybackUnavailableReason(false, true))
    assertEquals("NATIVE_LIB_UNAVAILABLE", nativePlaybackUnavailableReason(true, false))
    assertNull(nativePlaybackUnavailableReason(true, true))
  }

  @Test
  fun profileMutationLockBlocksColdRestoreUntilVaultAndRustSessionBothSucceed() {
    val store = InMemoryProfileMutationStore()
    val mutation = ProfileMutationGate(store)

    assertTrue(mutation.beginMutation())
    val coldStart = ProfileMutationGate(store)
    assertTrue(coldStart.hasPendingMutation())
    assertFalse(
      headlessRustInitializationAllowed(
        profileReady = false,
        mutationPending = coldStart.hasPendingMutation(),
        allowProfileSync = false
      )
    )
    assertEquals(
      "PROFILE_PERSIST_FAILED",
      nativePlaybackUnavailableReason(
        profileReady = headlessRustInitializationAllowed(
          profileReady = false,
          mutationPending = coldStart.hasPendingMutation(),
          allowProfileSync = false
        ),
        rustLoaded = true
      )
    )
    assertFalse(coldStart.finishMutation(vaultUpdated = true, rustSessionUpdated = false))
    assertTrue(ProfileMutationGate(store).hasPendingMutation())

    assertTrue(coldStart.finishMutation(vaultUpdated = true, rustSessionUpdated = true))
    val afterSuccessfulSync = ProfileMutationGate(store)
    assertFalse(afterSuccessfulSync.hasPendingMutation())

    val failedCommitStore = InMemoryProfileMutationStore(canCommit = false)
    assertFalse(ProfileMutationGate(failedCommitStore).beginMutation())
    assertFalse(ProfileMutationGate(failedCommitStore).hasPendingMutation())
  }

  @Test
  fun failedRevocationIsReportedAndColdStartRemainsGuest() {
    val root = Files.createTempDirectory("ypm-profile-revoke-failure").toFile()
    try {
      val context = profileContext(root)
      val playback = File(root, "playback").apply { mkdirs() }
      File(playback, "active.android-ks").writeText("old ciphertext")
      val blockedMarker = File(playback, "active.android-ks.revoked").apply { mkdirs() }
      File(blockedMarker, "held").writeText("cannot replace marker directory")

      assertFalse(AndroidProfileVault.revoke(context, { false }, { false }, { false }))
      assertTrue(File(playback, "active.android-ks").exists())
      assertNull(AndroidProfileVault.load(context))
    } finally {
      root.deleteRecursively()
    }
  }

  private fun profileContext(root: File) = object : ContextWrapper(null) {
    override fun getDataDir(): File = root
    override fun getApplicationInfo(): ApplicationInfo =
      ApplicationInfo().apply { dataDir = root.absolutePath }
  }

  private class InMemoryProfileMutationStore(private val canCommit: Boolean = true) : ProfileMutationStore {
    private var pending = false

    override fun hasPendingMutation(): Boolean = pending

    override fun beginMutation(): Boolean {
      if (!canCommit) return false
      pending = true
      return true
    }

    override fun clearMutation(): Boolean {
      pending = false
      return true
    }
  }

  private fun encryptProfileFixture(scope: String, cookie: String, key: SecretKey): ByteArray {
    val plain = JSONObject().put("scope", scope).put("cookie", cookie)
      .toString().toByteArray(Charsets.UTF_8)
    val cipher = Cipher.getInstance("AES/GCM/NoPadding")
    cipher.init(Cipher.ENCRYPT_MODE, key)
    val iv = cipher.iv
    val encrypted = cipher.doFinal(plain)
    return ByteArray(1 + iv.size + encrypted.size).apply {
      this[0] = 1
      System.arraycopy(iv, 0, this, 1, iv.size)
      System.arraycopy(encrypted, 0, this, 1 + iv.size, encrypted.size)
    }
  }
}
