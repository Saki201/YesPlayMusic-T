import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { reactive, watch } from "vue";
import * as playlist from "@/api/playlist";
import * as backends from "@/playback/client/backends";
import { BackendHandoffCoordinator } from "@/playback/client/handoff";
import { slotAdapters } from "@/playback/client/slotHandoff";
import * as windowsAudio from "@/playback/native/nativeAudioSlot";
import Player from "@/utils/Player";
import { TrackSources } from "@/playback/html/sources";
import contract from "../../contracts/playback/v1.json";

const { ids, getTrackDetail, settings, personalFM, cacheTrackSource } =
  vi.hoisted(() => ({
    ids: ["local:a", "local:b", "local:c"],
    getTrackDetail: vi.fn(),
    personalFM: vi.fn(async () => ({ data: [] })),
    cacheTrackSource: vi.fn(),
    settings: {
      preloadNextTrack: false,
      crossfadeSeconds: 0,
      musicQuality: "hires",
    },
  }));

const { getMP3, isAccountLoggedIn, getTrackSource, deleteTrackSource } =
  vi.hoisted(() => ({
    getMP3: vi.fn(),
    isAccountLoggedIn: vi.fn(() => false),
    getTrackSource: vi.fn(async (): Promise<unknown> => null),
    deleteTrackSource: vi.fn(async () => {}),
  }));

vi.mock("@/store", () => ({
  default: {
    state: {
      settings,
      liked: { songs: [] },
      lastfm: {},
      localMusic: {
        tracks: ids.map((id) => ({ id, name: id, dt: 120000, _local: true })),
      },
    },
    commit: vi.fn(),
    dispatch: vi.fn(),
  },
}));
vi.mock("@/api/track", () => ({
  getTrackDetail,
  getMP3,
  getLyric: async () => ({}),
  scrobble: async () => {},
}));
vi.mock("@/api/lastfm", () => ({}));
vi.mock("@/utils/auth", () => ({ isAccountLoggedIn }));
vi.mock("@/utils/db", () => ({
  cacheTrackSource,
  getTrackSource,
  deleteTrackSource,
  getSourceCacheVersion: () => ({}),
}));
vi.mock("@/api/others", () => ({ personalFM }));
vi.mock("@/utils/request", () => ({}));
vi.mock("@/utils/common", () => ({}));

const audioNodes: TestAudio[] = [];

class TestAudio extends EventTarget {
  src = "";
  paused = true;
  ended = false;
  readyState = 0;
  private _currentTime = 0;
  seeking = false;
  seekDelay = 0;
  rejectSeek = false;
  seekResultOffset = 0;
  duration = 120;
  volume = 1;
  startDelay = 0;
  error: { code: number } | null = null;

  constructor() {
    super();
    audioNodes.push(this);
  }

  get currentTime() {
    return this._currentTime;
  }

  set currentTime(value: number) {
    if (this.rejectSeek) throw new Error("SEEK_FAILED");
    this._currentTime = value;
    this.seeking = Boolean(this.seekDelay || this.seekResultOffset);
    const complete = () => {
      this._currentTime = value + this.seekResultOffset;
      this.seeking = false;
      this.emit("seeked");
    };
    if (this.seekDelay) setTimeout(complete, this.seekDelay);
    else if (this.seeking) queueMicrotask(complete);
    else queueMicrotask(() => this.emit("seeked"));
  }

  load() {}
  removeAttribute() {
    this.src = "";
  }

  emit(type: string) {
    const event = new Event(type);
    this.dispatchEvent(event);
    Reflect.get(this, "on" + type)?.call(this, event);
  }

  ready() {
    this.readyState = 4;
    this.emit("canplay");
  }

  finish() {
    this.ended = this.paused = true;
    this._currentTime = this.duration;
    this.emit("ended");
  }

  play = vi.fn(async () => {
    this.ended = false;
    this.paused = false;
    if (this.startDelay) {
      await new Promise((resolve) => setTimeout(resolve, this.startDelay));
    }
    if (!this.paused) this.emit("playing");
  });

  pause = vi.fn(() => {
    this.paused = true;
    this.emit("pause");
  });
}

const advance = (ms = 0) => vi.advanceTimersByTimeAsync(ms);

function deferTrackDetail() {
  let release!: () => void;
  const pending = new Promise<void>((resolve) => {
    release = resolve;
  });
  getTrackDetail.mockImplementationOnce(async () => {
    await pending;
    return { songs: [{ id: 2, name: "B", dt: 120000, _local: true }] };
  });
  return release;
}

async function start(player: Player, tracks: (string | number)[] = ids) {
  player.replacePlaylist(tracks, "local", "local");
  await advance();
  const audio = audioNodes[0];
  audio.ready();
  await advance(300);
  expect(player.playing).toBe(true);
  return audio;
}

function installWindowsBridge(invoke: (command: string) => Promise<unknown>) {
  vi.spyOn(backends, "nativeSupported").mockReturnValue(true);
  vi.spyOn(backends, "supportsNativeSource").mockReturnValue(true);
  const { createNativeAudioSlot } = windowsAudio;
  const slots: ReturnType<typeof createNativeAudioSlot>[] = [];
  vi.spyOn(windowsAudio, "createNativeAudioSlot").mockImplementation(
    (options) => {
      const slot = createNativeAudioSlot({ ...options, invoke });
      slots.push(slot);
      return slot;
    },
  );
  return slots;
}

function installAndroidBridge() {
  const bridge = {
    nativePrepare: vi.fn((json: string) => ({
      ok: true,
      slotId: "android-1",
      durationMs: JSON.parse(json).durationMs,
    })),
    nativeStart: vi.fn(() => ({ ok: true, playing: true })),
    nativePause: vi.fn(() => ({ ok: true, playing: false, positionMs: 12000 })),
    nativeSeek: vi.fn((_id: string, positionMs: number) => ({
      ok: true,
      positionMs,
    })),
    nativeDispose: vi.fn(() => true),
    nativeSyncQueue: vi.fn((_json: string) => true),
    stopService: vi.fn(),
  };
  vi.stubGlobal("window", { __YPM_ANDROID__: bridge });
  return bridge;
}

describe("HTML 播放协调器", () => {
  let player: Player;

  beforeEach(() => {
    vi.useFakeTimers();
    vi.stubGlobal("Audio", TestAudio);
    vi.stubGlobal("navigator", {});
    vi.stubGlobal("document", { title: "" });
    vi.stubGlobal("localStorage", { getItem: () => null, setItem: vi.fn() });
    settings.preloadNextTrack = false;
    settings.crossfadeSeconds = 0;
    player = reactive(new Player());
  });

  afterEach(() => {
    player.dispose();
    vi.useRealTimers();
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
    vi.clearAllMocks();
    getTrackDetail.mockReset();
    audioNodes.length = 0;
  });

  it("首次操作为音量赋值时，异步播放和暂停仍能更新视图与会话快照", async () => {
    player.volume = 0.5;
    const changes: boolean[] = [];
    const stop = watch(
      () => player.playing,
      (value) => changes.push(value),
    );
    try {
      await start(player);
      expect(player.playbackState.playing).toBe(true);
      player.pause();
      await advance(300);
      expect(player.playbackState.playing).toBe(false);
      expect(changes).toEqual([true, false]);
    } finally {
      stop();
    }
  });

  it("重复释放仅清理一次，旧会话不能再创建播放槽", async () => {
    await start(player);
    player.setSleepTimer(1);
    const session = player.session;
    const generation = player.loadGeneration;
    player.dispose();
    player.dispose();
    expect(player.disposed).toBe(true);
    expect(player.loadGeneration).toBe(generation + 1);
    expect(player.session).toBe(session);
    expect(player.play()).toMatchObject({
      status: "failed",
      error: "STALE_SESSION",
    });
    await advance(61000);
    expect(audioNodes).toHaveLength(1);
    expect(audioNodes[0].src).toBe("");
    expect(vi.getTimerCount()).toBe(0);
  });

  it("上报沿用实际音质并与存档共享已上报标记", async () => {
    getTrackDetail.mockResolvedValueOnce({ songs: [{ id: 2, dt: 120000 }] });
    vi.spyOn(TrackSources.prototype, "resolve").mockResolvedValue({
      sourceType: "netease",
      sourceUrl: "https://example.test/audio",
      actualLevel: "exhigh",
    });
    await start(player, [2]);
    player._audioSourceMeta = null;
    expect(
      player._buildScrobblePayload(player.currentTrack, { action: "play" }).level,
    ).toBe("exhigh");
    player._lastScrobbledKey = "play-previous";
    player._scrobble(true);
    expect(player._lastScrobbledKey).toBe(player.playId);
  });

  describe("跨端队列协议", () => {
    it("真实万首队列向 Media3 增量传输，桥接重置时补发完整布局", async () => {
      const bridge = installAndroidBridge();
      const { nativeSyncQueue } = bridge;
      await player.switchAudioBackend("native");
      nativeSyncQueue.mockClear();
      const tracks = Array.from({ length: 10000 }, (_, i) => ids[i % 3]);
      player.replacePlaylist(tracks, "local", "local", tracks[8888], 8888);
      await advance();
      const payloads = () =>
        nativeSyncQueue.mock.calls.map(([json]) => JSON.parse(json));
      const first = payloads()[0];
      expect(first.queue.entries).toHaveLength(10000);
      expect(first.queue.entries[8888]).toEqual([8889, tracks[8888]]);
      expect(first.state.current).toBe(8889);
      expect(JSON.parse(bridge.nativePrepare.mock.calls[0][0]).entryId).toBe(
        8889,
      );
      expect(player.session.connect().capabilities.backend).toBe("native");
      player.session.send("setQueueMode", {
        shuffle: true,
        reversed: true,
        repeatMode: "all",
      });
      const shuffled = payloads()[1];
      expect(shuffled.queue.shuffled).toHaveLength(10000);
      expect(shuffled.queue.shuffled[shuffled.state.cursor]).toBe(8889);
      expect(shuffled.state).toMatchObject({
        reversed: true,
        repeatMode: "all",
      });
      player.addTrackToPlayNext(ids[0]);
      const update = payloads()[2];
      expect(update.queue).toBeUndefined();
      expect(update.state.upNext).toEqual([[10001, ids[0]]]);
      expect(update.state.queueRevision).toBe(player.queueRevision);
      window.__YPM_ANDROID_NATIVE_EVENT__({
        type: "mediaTransition",
        entryId: 10001,
      });
      await advance();
      expect(player.currentEntryId).toBe("e-10001");
      expect(player.currentTrack.id).toBe(ids[0]);
      expect(player.upNext).toHaveLength(0);
      expect(player._queue.anchor.entryId).toBe("e-8889");
      nativeSyncQueue.mockReturnValueOnce(false);
      player.switchRepeatMode();
      const retry = payloads().at(-1);
      expect(retry.queue).toEqual(shuffled.queue);
      expect(retry.state.repeatMode).toBe("one");
      expect(retry.state.current).toBe(10001);
    });
  });

  describe("PB-06 播放器后端交接", () => {
    function handoffPlayer(oldSlot: Record<string, unknown>) {
      const entry = { entryId: "e-1", trackId: ids[0] };
      const track = { id: ids[0], name: "测试曲目", dt: 120000, _local: true };
      const job = {
        entry,
        track,
        source: { sourceUrl: "https://example.test/audio" },
        slot: oldSlot,
        levelOverride: null,
      };
      const handoff = new BackendHandoffCoordinator("native");
      const player = {
        _currentPlayContext: job,
        _slot: oldSlot,
        _entry: entry,
        _handoff: handoff,
        _progress: 7,
        _playWhenReady: true,
        loadGeneration: 1,
        currentTrack: track,
        volume: 1,
        _isWebAudioNeeded: () => false,
        _computeNormGainDb: () => 0,
        _setPlaying: vi.fn(),
        _bindSlot: vi.fn(),
      };
      return { player, handoff, job, entry, track };
    }

    function handoffSlot() {
      return {
        node: null,
        onReady: null,
        onError: null as ((error: string) => void) | null,
        onDeviceLost: null as (() => void) | null,
        onInterrupted: null,
        state: () => "loaded",
        playing: () => false,
        volume: vi.fn(() => 1),
        seek: vi.fn(() => 17),
        seekConfirmed: vi.fn(async () => 17000),
        setGain: vi.fn(async () => {}),
        dispose: vi.fn(async () => {}),
      };
    }

    it.each(["deviceLost", "decodeError"])(
      "旧输出等待释放时收到候选 %s，暂停后的交接仍回滚",
      async (failure) => {
        let release!: (result: { silent: boolean; positionMs: number }) => void;
        const old = {
          release: vi.fn(
            () =>
              new Promise((resolve) => {
                release = resolve;
              }),
          ),
        };
        const { player, handoff, job } = handoffPlayer(old);
        const candidate = handoffSlot();
        const restored = handoffSlot();
        vi.spyOn(backends, "supportsNativeSource").mockReturnValue(true);
        vi.spyOn(backends, "createPlaybackSlot")
          .mockReturnValueOnce(candidate as never)
          .mockReturnValueOnce(restored as never);
        const switching = handoff.switchBackend({
          targetBackend: "html",
          checkpoint: { positionMs: 7000, playWhenReady: true, volume: 1 },
          adapters: slotAdapters(player, {}),
        });
        await advance();
        expect(old.release).toHaveBeenCalledOnce();
        if (failure === "deviceLost") candidate.onDeviceLost?.();
        else candidate.onError?.("DECODE_FAILED");
        handoff.recordControlIntent("pause");
        release({ silent: true, positionMs: 17000 });
        await advance();
        expect(await switching).toMatchObject({
          ok: false,
          error: failure === "deviceLost" ? "DEVICE_LOST" : "DECODE_FAILED",
          recovered: true,
          activeBackend: "native",
        });
        expect(candidate.seekConfirmed).not.toHaveBeenCalled();
        expect(candidate.dispose).toHaveBeenCalledOnce();
        expect(player._slot).toBe(restored);
        expect(job.slot).toBe(restored);
        expect(player._playWhenReady).toBe(false);
        expect(player._bindSlot).toHaveBeenCalledOnce();
      },
    );

    it("释放超时后开始新交接，旧释放回执不能清空新事务槽位", async () => {
      let firstRelease!: (result: {
        silent: boolean;
        positionMs: number;
      }) => void;
      let nextRelease!: (result: {
        silent: boolean;
        positionMs: number;
      }) => void;
      const old = {
        release: vi
          .fn()
          .mockImplementationOnce(
            () =>
              new Promise((resolve) => {
                firstRelease = resolve;
              }),
          )
          .mockImplementationOnce(
            () =>
              new Promise((resolve) => {
                nextRelease = resolve;
              }),
          ),
      };
      const { player, handoff, job } = handoffPlayer(old);
      const firstCandidate = handoffSlot();
      const nextCandidate = handoffSlot();
      vi.spyOn(backends, "createPlaybackSlot")
        .mockReturnValueOnce(firstCandidate as never)
        .mockReturnValueOnce(nextCandidate as never);
      const checkpoint = { positionMs: 7000, playWhenReady: false, volume: 1 };
      const first = handoff.switchBackend({
        targetBackend: "html",
        checkpoint,
        adapters: slotAdapters(player, {}),
      });
      await advance(10000);
      expect(await first).toMatchObject({
        ok: false,
        reason: "old-backend-not-silent",
      });
      const next = handoff.switchBackend({
        targetBackend: "html",
        checkpoint,
        adapters: slotAdapters(player, {}),
      });
      await advance();
      expect(old.release).toHaveBeenCalledTimes(2);
      const owner = handoff.ownerToken;
      firstRelease({ silent: true, positionMs: 9000 });
      await advance();
      expect(handoff.phase).toBe("switching");
      expect(handoff.ownerToken).toBe(owner);
      expect(player._slot).toBe(old);
      expect(job.slot).toBe(old);
      expect(player._progress).toBe(7);
      expect(player._setPlaying).not.toHaveBeenCalled();
      nextRelease({ silent: true, positionMs: 17000 });
      await advance();
      expect(await next).toMatchObject({
        ok: true,
        activeBackend: "html",
        positionMs: 17000,
      });
      expect(player._slot).toBe(nextCandidate);
      expect(job.slot).toBe(nextCandidate);
    });

    it("Windows 起播期间反复暂停和播放，交接只采纳最后一次暂停回执", async () => {
      await start(player);
      const slotId = "windows-1";
      const startNative = vi
        .fn()
        .mockImplementationOnce(async () => {
          await new Promise((resolve) => setTimeout(resolve, 80));
          return { playing: true, positionMs: 4000 };
        })
        .mockResolvedValueOnce({ playing: true, positionMs: 4100 })
        .mockRejectedValueOnce(new Error("DEVICE_LOST"));
      const invoke = vi.fn(async (command: string) => {
        if (command === "audio_prepare") return { slotId, durationMs: 120000 };
        if (command === "audio_seek") return 0;
        if (command === "audio_start") return startNative();
        if (command === "audio_pause") {
          await new Promise((resolve) => setTimeout(resolve, 100));
          return { playing: false, positionMs: 4100 };
        }
      });
      installWindowsBridge(invoke);

      const switching = player.switchAudioBackend("native");
      await advance();
      expect(startNative).toHaveBeenCalledOnce();
      player.pause();
      await advance(79);
      expect(invoke).not.toHaveBeenCalledWith("audio_pause", { slotId });
      await advance(1);
      expect(invoke).toHaveBeenCalledWith("audio_pause", { slotId });
      expect(player.sessionPhase).toBe("switching");
      expect(player.playing).toBe(false);
      player.play();
      player.pause();
      await advance(100);
      expect(player.sessionPhase).toBe("switching");
      await advance(100);
      expect(await switching).toMatchObject({ ok: true, playing: false });
      expect(player.seek()).toBe(4.1);
      expect(player.playWhenReady).toBe(false);

      player.play();
      await advance();
      expect(player.lastError?.code).toBe("DEVICE_LOST");
      expect(player.playWhenReady).toBe(false);
    });

    it("Windows 新曲启动回执未返回时暂停，迟到起播不能恢复出声", async () => {
      await start(player);
      let prepared = 0;
      let started = 0;
      const invoke = vi.fn(async (command: string) => {
        if (command === "audio_prepare")
          return { slotId: "win-" + ++prepared, durationMs: 120000 };
        if (command === "audio_seek") return 0;
        if (command === "audio_start") {
          if (++started === 2)
            await new Promise((resolve) => setTimeout(resolve, 100));
          return { playing: true, positionMs: 0 };
        }
        if (command === "audio_pause") return { playing: false, positionMs: 0 };
      });
      installWindowsBridge(invoke);
      expect((await player.switchAudioBackend("native")).ok).toBe(true);
      player.playNextTrack();
      await advance();
      expect(started).toBe(2);
      player.pause();
      await advance(400);
      expect(player.playWhenReady).toBe(false);
      expect(player.playing).toBe(false);
      expect(invoke).toHaveBeenCalledWith("audio_pause", { slotId: "win-2" });
      expect(player.currentTrackID).toBe(ids[1]);
    });

    it("交接等待 HTML 定位完成后才起播", async () => {
      await start(player);
      installAndroidBridge();
      expect((await player.switchAudioBackend("native")).ok).toBe(true);
      const switching = player.switchAudioBackend("html");
      await advance();
      const candidate = audioNodes[1];
      candidate.seekDelay = 80;
      candidate.ready();
      await advance(79);
      expect(player.sessionPhase).toBe("switching");
      expect(candidate.play).not.toHaveBeenCalled();
      expect(candidate.seeking).toBe(true);
      await advance(1);
      expect(await switching).toMatchObject({ ok: true, playing: true });
      expect(candidate.currentTime).toBe(12);
      expect(candidate.play).toHaveBeenCalledOnce();
    });

    it.each(["拒绝定位", "落点错误"])(
      "HTML %s时回滚原生后端并保持暂停",
      async (failure) => {
        await start(player);
        installAndroidBridge();
        expect((await player.switchAudioBackend("native")).ok).toBe(true);
        const switching = player.switchAudioBackend("html");
        await advance();
        const candidate = audioNodes[1];
        candidate.rejectSeek = failure === "拒绝定位";
        candidate.seekResultOffset = failure === "落点错误" ? -12 : 0;
        candidate.ready();
        await advance();
        expect(await switching).toMatchObject({ ok: false, recovered: true });
        expect(candidate.play).not.toHaveBeenCalled();
        expect(player.activeBackend).toBe("native");
        expect(player.playing).toBe(false);
        expect(player.playWhenReady).toBe(false);
        expect(player.seek()).toBe(12);
      },
    );

    it("Windows 过期暂停失败不打断最新暂停意图", async () => {
      await start(player);
      let starts = 0;
      let pauses = 0;
      const invoke = vi.fn(async (command: string) => {
        if (command === "audio_prepare")
          return { slotId: "win-1", durationMs: 120000 };
        if (command === "audio_seek") return 0;
        if (command === "audio_start") {
          if (++starts === 1)
            await new Promise((resolve) => setTimeout(resolve, 80));
          return { playing: true, positionMs: 4100 };
        }
        if (command === "audio_pause") {
          const pause = ++pauses;
          await new Promise((resolve) => setTimeout(resolve, 100));
          if (pause === 1) throw new Error("PAUSE_FAILED");
          return { playing: false, positionMs: 4100 };
        }
      });
      installWindowsBridge(invoke);
      const switching = player.switchAudioBackend("native");
      await advance();
      player.pause();
      await advance(80);
      player.play();
      player.pause();
      await advance(100);
      expect(player.sessionPhase).toBe("switching");
      await advance(100);
      expect(await switching).toMatchObject({ ok: true, playing: false });
      expect(pauses).toBe(2);
      expect(player.playWhenReady).toBe(false);
      expect(player.seek()).toBe(4.1);
    });

    it("Windows 释放超时阻止 HTML 出声，迟到确认不能覆盖重试后的新曲", async () => {
      await start(player);
      let confirmRelease!: () => void;
      const release = new Promise<void>((resolve) => {
        confirmRelease = resolve;
      });
      let slot = 0;
      const invoke = vi.fn(
        async (command: string, args?: { slotId: string }) => {
          if (command === "audio_prepare")
            return { slotId: "win-" + ++slot, durationMs: 120000 };
          if (command === "audio_seek") return 0;
          if (command === "audio_start")
            return { playing: true, positionMs: 0 };
          if (command === "audio_pause")
            return { playing: false, positionMs: 12000 };
          if (command === "audio_dispose" && args?.slotId === "win-1")
            return release;
        },
      );
      installWindowsBridge(invoke);
      expect((await player.switchAudioBackend("native")).ok).toBe(true);
      const switching = player.switchAudioBackend("html");
      await advance();
      const candidate = audioNodes[1];
      candidate.ready();
      await advance(9999);
      expect(invoke).toHaveBeenCalledWith("audio_dispose", { slotId: "win-1" });
      expect(player.sessionPhase).toBe("switching");
      await advance(1);
      expect(await switching).toMatchObject({
        ok: false,
        activeBackend: "native",
        reason: "old-backend-not-silent",
      });
      expect(candidate.play).not.toHaveBeenCalled();
      expect(player.playing).toBe(false);
      expect(player.playWhenReady).toBe(false);

      player.playNextTrack();
      await advance();
      expect(player.currentTrackID).toBe(ids[1]);
      expect(player.playing).toBe(true);
      const current = player.session.getSnapshot();
      confirmRelease();
      await advance();
      expect(player.session.getSnapshot()).toEqual(current);
      expect(candidate.play).not.toHaveBeenCalled();
    });

    it("Media3 切歌后拒绝过期回调，回切 HTML 时使用新条目音源和位置", async () => {
      await start(player);
      installAndroidBridge();
      expect((await player.switchAudioBackend("native")).ok).toBe(true);
      const emit = window.__YPM_ANDROID_NATIVE_EVENT__;
      const current = {
        slotId: "android-1",
        sessionId: player.session.sessionId,
        queueRevision: player.queueRevision + 1,
        loadGeneration: 2,
        entryId: 2,
      };
      emit({ ...current, type: "mediaTransition", trackId: ids[1] });
      await advance();
      expect(player.currentTrackID).toBe(ids[1]);
      expect(player.queueRevision).toBe(current.queueRevision);
      emit({ ...current, type: "state", positionMs: 12000, playing: true });
      const snapshot = player.session.getSnapshot();
      expect(snapshot.positionMs).toBe(12000);
      for (const stale of [
        { sessionId: "old-session" },
        { slotId: "old-slot" },
        { queueRevision: current.queueRevision - 1 },
      ]) {
        const event = { ...current, ...stale };
        const field = Object.keys(stale)[0];
        emit({ ...event, type: "state", positionMs: 56000, playing: false });
        expect(player.session.getSnapshot(), field + " state").toEqual(
          snapshot,
        );
        emit({
          ...event,
          type: "mediaTransition",
          loadGeneration: 3,
          entryId: 3,
          trackId: ids[2],
        });
        expect(
          player.session.getSnapshot(),
          field + " mediaTransition",
        ).toEqual(snapshot);
      }

      const switching = player.switchAudioBackend("html");
      await advance();
      const candidate = audioNodes[1];
      expect(candidate.src).toBe(
        "/local/audio?id=" + encodeURIComponent(ids[1]),
      );
      candidate.ready();
      await advance();
      expect(await switching).toMatchObject({ ok: true, playing: true });
      expect(candidate.currentTime).toBe(12);
      expect(player.currentEntryId).toBe(snapshot.currentEntryId);
    });

    it("Media3 同曲多轮重播先收到快照时，迟到过渡事件不会再次推进", async () => {
      await start(player);
      const bridge = installAndroidBridge();
      const initial = player.session.sessionId;
      expect((await player.switchAudioBackend("native")).ok).toBe(true);
      expect(player.session.sessionId).not.toBe(initial);
      const entryId = player.currentEntryId;
      const sequence = Number(player.playId.split("-")[1]);
      const snap = {
        ok: true,
        active: true,
        sessionId: player.session.sessionId,
        activeSlotId: "android-1",
        currentEntryId: 1,
        loadGeneration: 4,
        revision: 10,
        queueRevision: player.queueRevision,
        playId: "play-" + (sequence + 3),
        positionMs: 2500,
        playing: true,
      };
      Object.assign(bridge, { nativeGetSnapshot: () => ({ ...snap }) });
      player.reconcileAndroidNativeSession();
      expect(player.playId).toBe(snap.playId);
      expect(player.currentEntryId).toBe(entryId);
      const current = player.session.getSnapshot();
      window.__YPM_ANDROID_NATIVE_EVENT__({
        ...snap,
        slotId: snap.activeSlotId,
        type: "mediaTransition",
        entryId: 1,
        revision: 9,
        positionMs: 0,
      });
      expect(player.session.getSnapshot()).toEqual(current);
    });

    it("原曲在准备期间自然结束时撤销候选，只播放一次后继条目", async () => {
      const audio = await start(player);
      const bridge = installAndroidBridge();
      const switching = player.switchAudioBackend("native");
      audio.finish();
      await advance();
      expect((await switching).ok).toBe(false);
      expect(bridge.nativeStart).not.toHaveBeenCalled();
      expect(player.activeBackend).toBe("html");
      expect(player.pendingEntryId).toBe(player.entries[1].entryId);
      expect(audioNodes).toHaveLength(2);
      audioNodes[1].ready();
      await advance(300);
      expect(player.currentTrackID).toBe(ids[1]);
      expect(audioNodes[1].play).toHaveBeenCalledOnce();
      expect(player.playing).toBe(true);
    });

    it("交接期间切音质和播放歌单均不触发请求或占用加载状态", async () => {
      getTrackDetail.mockResolvedValueOnce({ songs: [{ id: 2, dt: 120000 }] });
      const resolve = vi
        .spyOn(TrackSources.prototype, "resolve")
        .mockResolvedValue({
          sourceType: "netease",
          sourceUrl: "https://example.test/audio",
        });
      const detail = vi.spyOn(playlist, "getPlaylistDetail").mockResolvedValue({
        playlist: { trackIds: [{ id: 3 }] },
      });
      await start(player, [2]);
      const generation = player.loadGeneration;
      installAndroidBridge();
      const switching = player.switchAudioBackend("native");
      player.switchQuality("exhigh");
      await player.playPlaylistByID(3);
      await advance();
      expect(detail).not.toHaveBeenCalled();
      expect(resolve).toHaveBeenCalledOnce();
      expect(player.loading).toBe(false);
      expect(player.loadGeneration).toBe(generation);
      expect(player.currentTrackID).toBe(2);
      expect((await switching).ok).toBe(true);
    });

    it("暂停中请求播放后准备失败，原槽执行最新播放意图", async () => {
      const audio = await start(player);
      player.pause();
      await advance(300);
      expect(audio.paused).toBe(true);
      const bridge = installAndroidBridge();
      bridge.nativePrepare.mockReturnValueOnce({
        ok: false,
        slotId: "",
        durationMs: 0,
      });
      const switching = player.switchAudioBackend("native");
      player.play();
      await advance(300);
      expect((await switching).ok).toBe(false);
      expect(player.activeBackend).toBe("html");
      expect(player.playWhenReady).toBe(true);
      expect(player.playing).toBe(true);
      expect(audio.paused).toBe(false);
      expect(audioNodes).toHaveLength(1);
    });

    it("准备期间停止应撤销候选，迟到的就绪通知不能重启播放", async () => {
      const audio = await start(player);
      const bridge = installAndroidBridge();
      const switching = player.switchAudioBackend("native");
      expect(player.sessionPhase).toBe("switching");
      player.stop();
      await advance();
      expect(await switching).toMatchObject({ ok: false, cancelled: true });
      expect(bridge.nativeStart).not.toHaveBeenCalled();
      expect(audio.paused).toBe(true);
      expect(player.currentEntryId).toBeNull();
      expect(player.playing).toBe(false);
      expect(player.playWhenReady).toBe(false);
    });

    it("准备期间暂停并冻结切歌，交接后从原位置显式恢复", async () => {
      const audio = await start(player);
      audio.currentTime = 12;
      const bridge = installAndroidBridge();
      const switching = player.switchAudioBackend("native");
      expect(player.playNextTrack().error).toBe("SWITCH_IN_PROGRESS");
      player.pause();
      await advance(300);
      expect(await switching).toMatchObject({ ok: true, playing: false });
      expect(bridge.nativeStart).not.toHaveBeenCalled();
      expect(player.currentEntryId).toBe(player.entries[0].entryId);
      expect(player.seek()).toBe(12);
      expect(player.playWhenReady).toBe(false);
      player.play();
      await advance();
      expect(bridge.nativeStart).toHaveBeenCalledOnce();
      expect(player.playing).toBe(true);
    });

    it("新后端起播失败后暂停在原条目及位置，允许重新播放", async () => {
      const audio = await start(player);
      const { sessionId, queueRevision, playId } = player.session.getSnapshot();
      audio.currentTime = 12;
      const bridge = installAndroidBridge();
      bridge.nativeStart.mockReturnValueOnce({ ok: false, playing: false });
      const switching = player.switchAudioBackend("native");
      await advance();
      audioNodes[1]?.ready();
      await advance();
      expect(await switching).toMatchObject({ ok: false, recovered: true });
      const restored = player.session.getSnapshot();
      expect(restored.sessionId).not.toBe(sessionId);
      expect(restored).toMatchObject({ queueRevision, playId });
      expect(bridge.nativeDispose).toHaveBeenCalledWith("android-1");
      expect(player.activeBackend).toBe("html");
      expect(player.playing).toBe(false);
      expect(player.playWhenReady).toBe(false);
      expect(player.currentEntryId).toBe(player.entries[0].entryId);
      expect(player.seek()).toBe(12);
      player.play();
      await advance();
      audioNodes.at(-1)!.ready();
      await advance(300);
      expect(audioNodes.at(-1)!.paused).toBe(false);
      expect(player.playing).toBe(true);
    });

    it("原生释放未确认时阻止 HTML 候选出声", async () => {
      await start(player);
      const bridge = installAndroidBridge();
      expect((await player.switchAudioBackend("native")).ok).toBe(true);
      bridge.nativeDispose.mockReturnValueOnce(false);
      const switching = player.switchAudioBackend("html");
      await advance();
      const candidate = audioNodes[1];
      candidate.ready();
      await advance();
      expect((await switching).ok).toBe(false);
      expect(candidate.play).not.toHaveBeenCalled();
      expect(player.activeBackend).toBe("native");
    });

    it("HTML 已发起播放但确认尚未返回时停止，迟到确认失效", async () => {
      await start(player);
      installAndroidBridge();
      expect((await player.switchAudioBackend("native")).ok).toBe(true);
      const switching = player.switchAudioBackend("html");
      await advance();
      const candidate = audioNodes[1];
      candidate.startDelay = 500;
      candidate.ready();
      await advance();
      expect(candidate.play).toHaveBeenCalledOnce();
      player.stop();
      await advance(600);
      expect(candidate.paused).toBe(true);
      expect(player.playing).toBe(false);
      expect(player.playWhenReady).toBe(false);
      expect(player.currentEntryId).toBeNull();
      expect(await switching).toMatchObject({ ok: false, cancelled: true });
    });
  });

  describe("PC 区间循环与后台调度", () => {
    const rule = {
      ownerId: "org.example.practice-mode",
      startMs: 1000,
      endMs: 3000,
    };

    function installLoopBridge(
      update = async (_rule: unknown) => 1200,
      durationMs = 120000,
    ) {
      let index = 0;
      const invoke = vi.fn(
        async (command: string, args: Record<string, any>) => {
          if (command === "audio_prepare")
            return { slotId: "pc-" + ++index, durationMs };
          if (command === "audio_seek") return args.positionMs;
          if (command === "audio_set_range_loop") return update(args.rule);
          if (
            ["audio_start", "audio_pause", "audio_read_clock"].includes(command)
          )
            return { playing: command !== "audio_pause", positionMs: 1200 };
        },
      );
      installWindowsBridge(invoke);
      return invoke;
    }

    it("HTML 交接至原生前安装区间，关闭前端轮询，暂停和恢复不重复登记", async () => {
      const audio = await start(player);
      expect(player.session.connect().capabilities.rangeLoop).toMatchObject({
        supported: true,
        accuracy: "approx-html",
        minIntervalMs: 1000,
      });
      expect(player.setRangeLoop(rule).ok).toBe(true);
      audio.currentTime = 3.1;
      await advance(110);
      expect(audio.currentTime).toBe(1);
      const invoke = installLoopBridge();
      expect((await player.switchAudioBackend("native")).ok).toBe(true);
      const commands = () => invoke.mock.calls.map(([name]) => name);
      expect(commands().indexOf("audio_set_range_loop")).toBeLessThan(
        commands().indexOf("audio_start"),
      );
      expect(player.rangeLoop).toMatchObject({
        ...rule,
        accuracy: "native-clock",
      });
      expect(player.session.connect().capabilities.rangeLoop.accuracy).toBe(
        "native-clock",
      );
      expect(player._loop.timer).toBeNull();
      player.pause();
      await advance(300);
      player.play();
      await advance(300);
      expect(
        commands().filter((name) => name === "audio_set_range_loop"),
      ).toHaveLength(1);
      expect(player.clearRangeLoop("another").error).toBe("NOT_OWNER");
      player.setSleepTimerAfterTrack();
      await advance();
      expect(invoke).toHaveBeenCalledWith("audio_set_range_loop", {
        slotId: "pc-1",
        rule: null,
      });
      expect(player.rangeLoop).toBeNull();
      expect(player.setRangeLoop(rule).error).toBe("SLEEP_TIMER_ACTIVE");
      expect(player.session.getSnapshot().rangeLoopCapability).toEqual({
        supported: false,
        reason: "SLEEP_TIMER_ACTIVE",
      });
    });

    it("切回 HTML 等待旧槽确认区间，再由宿主时钟接管", async () => {
      await start(player);
      const invoke = installLoopBridge(async () => {
        await new Promise((resolve) => setTimeout(resolve, 80));
        return 1200;
      });
      await player.switchAudioBackend("native");
      const setting = player.setRangeLoop(rule);
      const switching = player.switchAudioBackend("html");
      await advance();
      const candidate = audioNodes[1];
      candidate.ready();
      await advance(79);
      expect(candidate.play).not.toHaveBeenCalled();
      expect(invoke).not.toHaveBeenCalledWith("audio_dispose", {
        slotId: "pc-1",
      });
      await advance(1);
      expect(await setting.completion).toMatchObject({ ok: true });
      expect(await switching).toMatchObject({ ok: true, playing: true });
      expect(player.rangeLoop).toMatchObject({
        ...rule,
        accuracy: "approx-html",
      });
      candidate.currentTime = 3.1;
      await advance(110);
      expect(candidate.currentTime).toBe(1);
      player.clearRangeLoop(rule.ownerId);
      expect(player._loop.timer).toBeNull();
    });

    it("解码时长未知时禁用循环，曲库标称时长只用于展示", async () => {
      await start(player);
      const invoke = installLoopBridge(undefined, 0);
      await player.switchAudioBackend("native");
      expect(player.duration).toBe(120);
      expect(player.session.connect().capabilities.rangeLoop).toEqual({
        supported: false,
        reason: "UNSUPPORTED",
      });
      expect(player.setRangeLoop(rule).error).toBe("UNSUPPORTED");
      expect(
        invoke.mock.calls.some(([name]) => name === "audio_set_range_loop"),
      ).toBe(false);
    });

    it("候选音源时长不足时继续交接，自动解除超出时长的区间", async () => {
      await start(player);
      expect(player.setRangeLoop(rule).ok).toBe(true);
      const invoke = installLoopBridge(undefined, 2500);
      expect(await player.switchAudioBackend("native")).toMatchObject({
        ok: true,
        playing: true,
      });
      expect(player.rangeLoop).toBeNull();
      expect(
        invoke.mock.calls.some(([name]) => name === "audio_set_range_loop"),
      ).toBe(false);
      expect(player.setRangeLoop(rule).error).toBe("INVALID_ARGUMENT");
    });

    it("交接期间撤权，候选槽确认清除后才完成撤权和起播", async () => {
      await start(player);
      player.setRangeLoop(rule);
      const invoke = installLoopBridge(async () => {
        await new Promise((resolve) => setTimeout(resolve, 50));
        return 1200;
      });
      const switching = player.switchAudioBackend("native");
      await advance();
      const cleared = player.session.send("clearRangeLoop", {
        ownerId: rule.ownerId,
      });
      expect(cleared.status).toBe("accepted");
      await advance(99);
      expect(
        player.session.getCommandResult("ui", cleared.commandId)?.status,
      ).toBe("accepted");
      expect(invoke).not.toHaveBeenCalledWith("audio_start", {
        slotId: "pc-1",
      });
      await advance(1);
      expect(await switching).toMatchObject({ ok: true, playing: true });
      expect(
        player.session.getCommandResult("ui", cleared.commandId)?.status,
      ).toBe("completed");
      expect(player.rangeLoop).toBeNull();
      expect(
        invoke.mock.calls
          .filter(([name]) => name === "audio_set_range_loop")
          .map(([, args]) => args.rule),
      ).toEqual([{ startMs: 1000, endMs: 3000 }, null]);
    });

    it("规则确认前撤权，旧回执失效，清除在同一槽串行完成", async () => {
      await start(player);
      const invoke = installLoopBridge(async (next) => {
        if (next) await new Promise((resolve) => setTimeout(resolve, 80));
        return 1300;
      });
      await player.switchAudioBackend("native");
      const snapshot = player.session.getSnapshot();
      const command = {
        protocolVersion: 1,
        sessionId: snapshot.sessionId,
        expectedEntryId: snapshot.currentEntryId,
        expectedPlayId: snapshot.playId,
        clientId: "practice",
        commandId: "set-b",
        type: "setRangeLoop",
        payload: rule,
      };
      expect(player.session.dispatch(command).status).toBe("accepted");
      expect(player.session.dispatch(command).status).toBe("accepted");
      const clear = player.clearRangeLoop(rule.ownerId);
      expect(player.rangeLoop).toBeNull();
      await advance(80);
      expect(await clear.completion).toMatchObject({ ok: true, cleared: true });
      expect(
        player.session.getCommandResult("practice", "set-b"),
      ).toMatchObject({
        status: "failed",
        error: "SUPERSEDED",
      });
      expect(
        invoke.mock.calls
          .filter(([name]) => name === "audio_set_range_loop")
          .map(([, args]) => args.rule),
      ).toEqual([{ startMs: 1000, endMs: 3000 }, null]);
      expect(player.rangeLoop).toBeNull();
      expect(player.playing).toBe(true);
    });

    it("连续拖动只发送最后一次定位，清除区间沿用最新落点", async () => {
      await start(player);
      const invoke = installLoopBridge(async (next) => {
        if (next) await new Promise((resolve) => setTimeout(resolve, 80));
        return next ? 1200 : 2400;
      });
      await player.switchAudioBackend("native");
      invoke.mockClear();
      const setting = player.setRangeLoop(rule);
      player.session.send("seekTo", { positionMs: 1800 });
      player.session.send("seekTo", { positionMs: 2400 });
      const cleared = player.clearRangeLoop(rule.ownerId);
      await advance(80);
      expect(await setting.completion).toMatchObject({ error: "SUPERSEDED" });
      expect(await cleared.completion).toMatchObject({ ok: true });
      expect(invoke.mock.calls.map(([name]) => name)).toEqual([
        "audio_set_range_loop",
        "audio_seek",
        "audio_set_range_loop",
      ]);
      expect(invoke.mock.calls[1][1].positionMs).toBe(2400);
      expect(player.seek()).toBeCloseTo(2.4);
    });

    it("手动选曲在新槽接管前解除原曲循环，停止后迟到确认不能复活规则", async () => {
      await start(player);
      const invoke = installLoopBridge();
      await player.switchAudioBackend("native");
      const result = player.setRangeLoop(rule);
      expect(await result.completion).toMatchObject({ ok: true });
      player.playNextTrack();
      expect(invoke).toHaveBeenCalledWith("audio_set_range_loop", {
        slotId: "pc-1",
        rule: null,
      });
      await advance();
      expect(player.currentTrackID).toBe(ids[1]);
      expect(player.rangeLoop).toBeNull();
      const pending = player.setRangeLoop(rule);
      player.session.send("stop");
      expect(await pending.completion).toMatchObject({
        ok: false,
        error: "SUPERSEDED",
      });
      expect(player.playing).toBe(false);
      expect(player.rangeLoop).toBeNull();
    });

    it("旧槽清除失败时仍然完成正在准备的手动选曲", async () => {
      await start(player, [ids[0], 2]);
      const invoke = installLoopBridge(async (next) => {
        if (!next) throw new Error("SEEK_FAILED");
        return 1200;
      });
      await player.switchAudioBackend("native");
      await player.setRangeLoop(rule).completion;
      const finish = deferTrackDetail();
      player.playNextTrack();
      await advance();
      expect(getTrackDetail).toHaveBeenCalledOnce();
      expect(invoke).toHaveBeenCalledWith("audio_dispose", { slotId: "pc-1" });
      expect(player.rangeLoop).toBeNull();
      expect(player.loading).toBe(true);
      finish();
      await advance();
      expect(player.currentTrackID).toBe(2);
      expect(player.playing).toBe(true);
    });

    it("已安装区间清除失败时停止输出，避免旧规则在后台继续播放", async () => {
      await start(player);
      const invoke = installLoopBridge(async (next) => {
        if (!next) throw new Error("SEEK_FAILED");
        return 1200;
      });
      await player.switchAudioBackend("native");
      await player.setRangeLoop(rule).completion;
      expect(
        await player.clearRangeLoop(rule.ownerId).completion,
      ).toMatchObject({
        ok: false,
        error: "SEEK_FAILED",
      });
      expect(player.rangeLoop).toBeNull();
      expect(player.playing).toBe(false);
      expect(invoke).toHaveBeenCalledWith("audio_dispose", { slotId: "pc-1" });
    });
  });

  describe("Windows 首播设备预开", () => {
    async function setupPreopen() {
      let leaseId = 16;
      const invoke = vi.fn(async (command: string) => {
        if (command === "audio_preopen") {
          const id = ++leaseId;
          await new Promise((resolve) => setTimeout(resolve, 50));
          return { leaseId: id, validForMs: 1000 };
        }
        if (command === "audio_prepare") return { slotId: "pc-1", durationMs: 120000 };
        if (command === "audio_start") return { playing: true, positionMs: 0 };
      });
      const slots = installWindowsBridge(invoke);
      vi.spyOn(backends, "preopenPlaybackOutput").mockImplementation(() =>
        windowsAudio.preopenNativeOutput("default", invoke),
      );
      expect((await player.switchAudioBackend("native")).ok).toBe(true);
      return { slots, invoke };
    }

    function deferPlaylist() {
      let finish!: (rows: (string | number)[]) => void;
      vi.spyOn(playlist, "getPlaylistDetail").mockImplementationOnce(
        () => new Promise(resolve => {
          finish = rows => resolve({ playlist: { trackIds: rows.map(id => ({ id })) } });
        }),
      );
      return (rows: (string | number)[] = [ids[0]]) => finish(rows);
    }

    it("请求歌单时预开，曲目和播放槽接管同一个租约", async () => {
      const { invoke } = await setupPreopen();
      const finish = deferPlaylist();
      const loading = player.playPlaylistByID(3);
      await advance(50);
      expect(invoke.mock.calls.map(([cmd]) => cmd)).toEqual(["audio_preopen"]);
      finish();
      await loading;
      await advance();
      expect(player.playing).toBe(true);
      expect(invoke.mock.calls.slice(0, 3).map(([cmd]) => cmd)).toEqual([
        "audio_preopen", "audio_prepare", "audio_start",
      ]);
      expect(invoke).not.toHaveBeenCalledWith("audio_cancel_preopen", expect.anything());
    });

    it.each(["play", "empty", "stop"])(
      "私人 FM 拉取期间并行预开，%s 后只交接或取消一次",
      async (action) => {
        const { invoke } = await setupPreopen();
        const track = { id: ids[0], name: "A", dt: 120000, _local: true };
        personalFM.mockImplementationOnce(async () => {
          await new Promise((resolve) => setTimeout(resolve, 100));
          return { data: action === "empty" ? [] : [track] };
        });
        player.playPersonalFM();
        await advance(60);
        expect(invoke.mock.calls.map(([cmd]) => cmd)).toEqual(["audio_preopen"]);
        if (action === "stop") player.stop();
        await advance(60);
        const commands = invoke.mock.calls.map(([cmd]) => cmd);
        if (action === "play") {
          expect(commands.slice(0, 3)).toEqual([
            "audio_preopen", "audio_prepare", "audio_start",
          ]);
          expect(player.playing).toBe(true);
        } else {
          expect(commands).toEqual(["audio_preopen", "audio_cancel_preopen"]);
          expect(player.playing).toBe(false);
        }
      },
    );

    it("列表预开登记失败时，曲目解析仍可预开一次", async () => {
      const { invoke } = await setupPreopen();
      invoke.mockRejectedValueOnce(new Error("DEVICE_BUSY"));
      const finish = deferPlaylist();
      const loading = player.playPlaylistByID(3);
      await advance();
      finish();
      await loading;
      await advance(50);
      expect(invoke.mock.calls.slice(0, 4).map(([cmd]) => cmd)).toEqual([
        "audio_preopen", "audio_preopen", "audio_prepare", "audio_start",
      ]);
      expect(player.playing).toBe(true);
    });

    it.each([750, 1100])("歌单请求用时 %i 毫秒时只续期一次，暂停取消新租约", async ms => {
      const { invoke } = await setupPreopen();
      const finish = deferPlaylist();
      const loading = player.playPlaylistByID(3);
      await advance(ms);
      const detail = deferTrackDetail();
      finish([2]);
      await loading;
      await advance();
      expect(invoke.mock.calls.map(([cmd]) => cmd)).toEqual(["audio_preopen", "audio_preopen"]);
      player.pause();
      await advance(50);
      expect(invoke).toHaveBeenLastCalledWith("audio_cancel_preopen", { leaseId: 18 });
      player.stop();
      detail();
      await advance();
      expect(invoke).toHaveBeenCalledTimes(3);
    });

    it.each(["pause", "stop", "empty", "replace"])(
      "歌单等待期间 %s 只释放旧租约，迟到列表不能重启播放",
      async action => {
        const { invoke } = await setupPreopen();
        const finish = deferPlaylist();
        const loading = player.playPlaylistByID(3);
        if (action === "pause") player.pause();
        if (action === "stop") player.stop();
        if (action === "replace") {
          player.replacePlaylist([ids[1]], 2, "local");
        }
        finish(action === "empty" ? [] : [ids[0]]);
        await loading;
        await advance(50);
        const calls = invoke.mock.calls;
        expect(calls.filter(([cmd]) => cmd === "audio_cancel_preopen")).toEqual([
          ["audio_cancel_preopen", { leaseId: 17 }],
        ]);
        expect(calls.filter(([cmd]) => cmd === "audio_preopen")).toHaveLength(
          action === "replace" ? 2 : 1,
        );
        expect(player.playing).toBe(action === "replace");
        expect(player.loading).toBe(false);
        if (action === "replace") expect(player.currentTrackID).toBe(ids[1]);
        if (action === "pause") expect(player.currentTrackID).toBe(ids[0]);
      },
    );

    it("详情未返回时暂停，迟到的预开回执只释放一次", async () => {
      const { invoke } = await setupPreopen();
      const finish = deferTrackDetail();
      player.replacePlaylist([2], 1, "playlist");
      await advance();
      expect(getTrackDetail).toHaveBeenCalledOnce();
      expect(invoke).toHaveBeenCalledWith("audio_preopen", { deviceId: null });
      player.pause();
      await advance(50);
      expect(invoke).toHaveBeenCalledWith("audio_cancel_preopen", { leaseId: 17 });
      player.stop();
      finish();
      await advance();
      expect(invoke.mock.calls.map(([command]) => command)).toEqual([
        "audio_preopen", "audio_cancel_preopen",
      ]);
    });

    it.each([true, false])("播放槽等预开登记后才准备，期间停止 %s", async (stop) => {
      const { slots, invoke } = await setupPreopen();
      player.replacePlaylist(ids, "local", "local");
      await advance();
      expect(slots).toHaveLength(1);
      expect(slots[0].state()).toBe("loading");
      expect(invoke).toHaveBeenCalledOnce();
      if (stop) player.stop();
      await advance(50);
      const commands = invoke.mock.calls.map(([command]) => command);
      if (stop) {
        expect(commands).toEqual(["audio_preopen", "audio_cancel_preopen"]);
        expect(slots[0].state()).toBe("unloaded");
      } else {
        expect(commands.slice(0, 2)).toEqual(["audio_preopen", "audio_prepare"]);
        expect(commands).not.toContain("audio_cancel_preopen");
        expect(player.playing).toBe(true);
      }
    });

    it("槽位未返回时定向取消，迟到的成功回执只释放原槽", async () => {
      let finish!: (value: { slotId: string }) => void;
      const pending = new Promise<{ slotId: string }>(resolve => { finish = resolve; });
      const invoke = vi.fn(async (command: string, args: any) => {
        if (command === "audio_prepare") return pending;
      });
      const slot = windowsAudio.createNativeAudioSlot({ invoke });
      const { requestId } = invoke.mock.calls[0][1].req;
      expect(requestId).toBeGreaterThan(0);
      await slot.dispose();
      expect(invoke).toHaveBeenCalledWith("audio_cancel_prepare", { requestId });
      finish({ slotId: "late" });
      await advance();
      expect(invoke).toHaveBeenCalledWith("audio_dispose", { slotId: "late" });
      expect(slot.state()).toBe("unloaded");
    });

    it("HTML 播放不预开原生设备", async () => {
      const preopen = vi.spyOn(backends, "preopenPlaybackOutput");
      await start(player);
      expect(preopen).not.toHaveBeenCalled();
    });
  });

  describe("Windows 原生预载与真实 Player 队列交接", () => {
    it("手动切歌只回收已交接的旧槽，停止时仅释放当前槽", async () => {
      let sequence = 0;
      const invoke = vi.fn(async (command: string) => {
        if (command === "audio_prepare") {
          return { slotId: "manual-" + ++sequence, durationMs: 120000 };
        }
        if (command === "audio_start") {
          return {
            playing: true,
            positionMs: 0,
            retiredSlotId: sequence > 1 ? "manual-" + (sequence - 1) : null,
          };
        }
      });
      const slots = installWindowsBridge(invoke);
      expect((await player.switchAudioBackend("native")).ok).toBe(true);
      player.replacePlaylist(ids, "local", "local");
      await advance();
      for (let i = 1; i < ids.length; i++) {
        player.playNextTrack();
        await advance();
        expect(player.currentTrackID).toBe(ids[i]);
        expect(slots[i - 1].state()).toBe("unloaded");
        expect(slots[i].playing()).toBe(true);
      }
      player.stop();
      await advance();
      expect(invoke.mock.calls.filter(([cmd]) => cmd === "audio_dispose")).toEqual([
        ["audio_dispose", { slotId: "manual-3" }],
      ]);
    });

    async function nativePreloadSession() {
      let sequence = 0;
      let finishPreload!: () => void;
      const waitingForPreload = new Promise<void>(resolve => {
        finishPreload = resolve;
      });
      const clocks = new Map<string, Record<string, unknown>>();
      const invoke = vi.fn(async (command: string, args: Record<string, any> = {}) => {
        if (command === "audio_prepare") {
          const slotId = "native-player-" + ++sequence;
          clocks.set(slotId, {
            slotId,
            positionMs: args.req.initialPositionMs,
            durationMs: 120000,
            playing: false,
            ended: false,
          });
          if (sequence === 2) await waitingForPreload;
          return { slotId, durationMs: 120000, positionMs: args.req.initialPositionMs };
        }
        if (command === "audio_set_gain" || command === "audio_dispose") return;
        if (command === "audio_schedule_transition") {
          const clock = clocks.get(args.toSlotId)!;
          Object.assign(clock, {
            fromSlotId: args.fromSlotId,
            transitionStarted: false,
            transitionCompleted: false,
          });
          return { ...clock };
        }
        const clock = clocks.get(args.slotId)!;
        if (command === "audio_start") clock.playing = true;
        else if (command === "audio_pause") clock.playing = false;
        else if (command === "audio_seek") {
          clock.positionMs = args.positionMs;
          return args.positionMs;
        } else if (
          command !== "audio_read_clock" &&
          command !== "audio_cancel_transition"
        ) throw new Error("UNEXPECTED_COMMAND: " + command);
        return { ...clock };
      });
      const slots = installWindowsBridge(invoke);
      settings.preloadNextTrack = true;
      settings.crossfadeSeconds = 3;
      expect((await player.switchAudioBackend("native")).ok).toBe(true);
      player.replacePlaylist(ids, "local", "local");
      await advance();
      expect(player.currentTrackID).toBe(ids[0]);
      expect(player.playing).toBe(true);
      expect(slots).toHaveLength(2);
      expect(slots[1].state()).toBe("loading");
      expect(invoke.mock.calls.some(([command]) => command === "audio_schedule_transition")).toBe(false);
      const before = player.session.getSnapshot();
      finishPreload();
      await advance();
      const [from, next] = slots;
      expect(next.state()).toBe("loaded");
      expect(player.progress).toBeLessThan(1);
      expect(invoke).toHaveBeenCalledWith("audio_schedule_transition", {
        fromSlotId: from.slotId,
        toSlotId: next.slotId,
        fadeMs: 3000,
      });
      expect(player.currentTrackID).toBe(ids[0]);
      expect(player.queueRevision).toBe(before.queueRevision);
      return { from, next, invoke, clocks, before, slots };
    }

    it("挂起恢复后按时钟提交一次后继，睡眠及撤销时收回许可，释放最后一个槽后注销监听", async () => {
      const unlisten = vi.fn();
      const listen = vi.fn(async (_event: string, _onEvent: (event: any) => void) => unlisten);
      vi.stubGlobal("window", { __TAURI__: { event: { listen } } });
      const { from, next, clocks, before, invoke } = await nativePreloadSession();
      expect(listen).toHaveBeenCalledOnce();
      expect(player.backgroundSlotId).toBe(from.slotId);
      player.setSleepTimer(20);
      expect(player.backgroundSlotId).toBeNull();
      player.clearSleepTimer();
      expect(player.backgroundSlotId).toBe(from.slotId);
      await advance(1500);
      expect(invoke.mock.calls.filter(([name]) => name === "audio_read_clock")).toHaveLength(0);
      await advance(8500);
      expect(invoke.mock.calls.filter(([name]) => name === "audio_read_clock")).toHaveLength(1);
      Object.assign(clocks.get(from.slotId!)!, { playing: false, ended: true });
      Object.assign(clocks.get(next.slotId!)!, {
        transitionStarted: true, transitionCompleted: true, playing: true, positionMs: 3750,
      });
      const notify = listen.mock.calls[0][1];
      notify({ payload: { type: "resumed" } });
      notify({ payload: { slotId: next.slotId } });
      await advance();
      expect(player.currentTrackID).toBe(ids[1]);
      expect(player.queueRevision).toBe(before.queueRevision + 1);
      expect(next.seek()).toBeCloseTo(3.75);
      expect(player.backgroundSlotId).toBe(next.slotId);
      expect(unlisten).not.toHaveBeenCalled();
      player.pause();
      expect(player.backgroundSlotId).toBeNull();
      player.stop();
      await advance();
      expect(unlisten).toHaveBeenCalledOnce();
    });

    it("预载就绪立即预约，重复开始状态只提交一次并等完成后释放原曲", async () => {
      const { from, next, invoke, clocks, before } = await nativePreloadSession();
      const originalSlotId = from.slotId;
      const targetClock = clocks.get(next.slotId!)!;
      Object.assign(targetClock, {
        transitionStarted: true,
        playing: true,
        positionMs: 70,
      });
      await next.reconcile();
      const started = player.session.getSnapshot();
      expect(started.currentEntryId).toBe(player.entries[1].entryId);
      expect(started.queueRevision).toBe(before.queueRevision + 1);
      expect(started.playId).not.toBe(before.playId);
      expect(player.currentTrackID).toBe(ids[1]);
      expect(from.state()).toBe("loaded");
      expect(invoke).not.toHaveBeenCalledWith("audio_dispose", { slotId: originalSlotId });
      await next.reconcile();
      expect(player.session.getSnapshot()).toEqual(started);
      expect(invoke.mock.calls.filter(([command]) => command === "audio_start")).toHaveLength(1);
      expect(invoke.mock.calls.filter(([command]) => command === "audio_prepare")).toHaveLength(2);
      Object.assign(targetClock, { transitionCompleted: true, positionMs: 3000 });
      await next.reconcile();
      await advance();
      expect(from.state()).toBe("unloaded");
      expect(invoke.mock.calls.filter(([command, args]) => command === "audio_dispose" && args.slotId === originalSlotId)).toHaveLength(1);
      expect(player.currentTrackID).toBe(ids[1]);
      expect(player.queueRevision).toBe(started.queueRevision);
      expect(player.playId).toBe(started.playId);
    });

    it("原生开始和完成事件丢失，旧曲结束时通过时钟恢复游标并继续预载", async () => {
      const { from, next, invoke, clocks, before, slots } = await nativePreloadSession();
      const originalSlotId = from.slotId;
      Object.assign(clocks.get(originalSlotId!)!, {
        playing: false,
        ended: true,
        positionMs: 120000,
      });
      Object.assign(clocks.get(next.slotId!)!, {
        transitionStarted: true,
        transitionCompleted: true,
        playing: true,
        positionMs: 3500,
      });
      await advance(1500);
      expect(player.currentTrackID).toBe(ids[1]);
      expect(player.currentEntryId).toBe(player.entries[1].entryId);
      expect(player.queueRevision).toBe(before.queueRevision + 1);
      expect(player.playing).toBe(true);
      expect(player.progress).toBeGreaterThanOrEqual(3.5);
      expect(from.state()).toBe("unloaded");
      expect(invoke.mock.calls.filter(([command, args]) => command === "audio_dispose" && args.slotId === originalSlotId)).toHaveLength(1);
      expect(invoke.mock.calls.filter(([command]) => command === "audio_start")).toHaveLength(1);
      expect(slots).toHaveLength(3);
      expect(invoke).toHaveBeenCalledWith("audio_schedule_transition", {
        fromSlotId: next.slotId,
        toSlotId: slots[2].slotId,
        fadeMs: 3000,
      });
      const recovered = player.session.getSnapshot();
      await next.reconcile();
      expect(player.session.getSnapshot()).toEqual(recovered);
    });
  });


  describe("异步选曲命令", () => {
    it.each([true, false])("策略建议不可用时只回退一次到内置后继，预载 %s", async preload => {
      settings.preloadNextTrack = preload;
      const first = await start(player);
      const resolver = vi.fn(async () => ({ selectedEntryId: player.entries[2].entryId }));
      player.setNextPolicyResolver(resolver);
      const resolve = vi.spyOn(TrackSources.prototype, "resolve").mockResolvedValueOnce(null);
      if (preload) {
        first.currentTime = 12;
        await advance(1000);
        expect(player.currentTrackID).toBe(ids[0]);
      }
      first.finish();
      await advance();
      expect(resolve.mock.calls.map(([track]) => track.id)).toEqual([ids[2], ids[1]]);
      audioNodes[1].ready();
      await advance();
      expect(player.currentTrackID).toBe(ids[1]);
      expect(resolver).toHaveBeenCalledOnce();
    });

    it("连续两次下一首依次推进候选，最终选择第三首", async () => {
      await start(player);
      player.setNextPolicyResolver(async () => null);
      expect(player.playNextTrack().status).toBe("accepted");
      expect(player.playNextTrack().status).toBe("accepted");
      await advance();
      expect(player.pendingEntryId).toBe(player.entries[2].entryId);
      audioNodes.at(-1)!.ready();
      await advance();
      expect(player.currentTrackID).toBe(ids[2]);
    });

    it.each(["暂停", "停止"])("选曲时%s后不再起播", async (action) => {
      await start(player);
      const resolver = vi.fn(async () => {
        await new Promise((resolve) => setTimeout(resolve, 50));
        return { selectedEntryId: player.entries[2].entryId };
      });
      player.setNextPolicyResolver(resolver);
      const command = {
        sessionId: player.session.sessionId,
        protocolVersion: 1,
        clientId: "main",
        commandId: "next-async",
        type: "next",
        payload: {},
      };
      expect(player.session.dispatch(command).status).toBe("accepted");
      await advance();
      expect(resolver).toHaveBeenCalledOnce();
      if (action === "停止") player.stop();
      else player.pause();
      await advance(300);
      audioNodes[1]?.ready();
      await advance(300);
      expect(player.playing).toBe(false);
      expect(player.playWhenReady).toBe(false);
      expect(audioNodes.every((audio) => audio.paused)).toBe(true);
      const result = player.session.getCommandResult("main", "next-async");
      if (action === "停止") {
        expect(player.currentEntryId).toBeNull();
        expect(result?.status).toBe("failed");
      } else {
        expect(player.currentTrackID).toBe(ids[2]);
        expect(result?.status).toBe("completed");
      }
    });
  });

  describe("冷启动时本地曲库尚未加载", () => {
    const id = "local:resume";
    const nextId = "local:next";
    const track = { id, name: "存档曲名", dt: 120000, _local: true };

    beforeEach(() => {
      const saved = JSON.stringify({
        _enabled: true,
        _list: [id, nextId],
        entryIds: [3, 4],
        _current: 0,
        _currentTrack: track,
        _progress: 4,
      });
      vi.spyOn(localStorage, "getItem").mockImplementation((key) =>
        key === "player" ? saved : null,
      );
    });

    it("缺少原生宿主时按存档恢复本地条目，并暂停在第 4 秒", async () => {
      vi.stubGlobal("window", {});
      player.init();
      await advance();
      const audio = audioNodes[0];
      audio.ready();
      await advance();
      expect(player.currentEntryId).toBe("e-3");
      expect(player.currentTrack.name).toBe(track.name);
      expect(audio.currentTime).toBe(4);
      expect(audio.play).not.toHaveBeenCalled();
      expect(player.playing).toBe(false);
      expect(getTrackDetail).not.toHaveBeenCalled();
    });

    it("恢复和下一首均按 ID 查询原生曲库，优先采用曲库元数据", async () => {
      const invoke = vi
        .fn()
        .mockResolvedValueOnce([{ ...track, name: "更新曲名" }])
        .mockResolvedValueOnce([{ ...track, id: nextId, name: "下一首" }]);
      vi.stubGlobal("window", { __TAURI__: { core: { invoke } } });
      player.init();
      await advance();
      audioNodes[0].ready();
      await advance();
      expect(player.currentTrack.name).toBe("更新曲名");
      player.playNextTrack();
      await advance();
      audioNodes[1].ready();
      await advance();
      expect(invoke.mock.calls).toEqual([
        ["get_local_tracks", { ids: [id] }],
        ["get_local_tracks", { ids: [nextId] }],
      ]);
      expect(player.currentTrackID).toBe(nextId);
      expect(player.playing).toBe(true);
      expect(getTrackDetail).not.toHaveBeenCalled();
    });

    it("原生曲库返回空列表时禁止使用存档绕过白名单", async () => {
      const invoke = vi.fn().mockResolvedValue([]);
      vi.stubGlobal("window", { __TAURI__: { core: { invoke } } });
      player.init();
      await advance();
      expect(invoke).toHaveBeenCalledWith("get_local_tracks", { ids: [id] });
      expect(player.lastError?.code).toBe("TRACK_UNAVAILABLE");
      expect(audioNodes).toHaveLength(0);
      expect(getTrackDetail).not.toHaveBeenCalled();
    });
  });

  it("应该合并相同目标的播放和暂停，静音时也能完成暂停", async () => {
    const audio = await start(player);
    player.volume = 0;
    player.setPlaying(false);
    player.setPlaying(false);
    await advance(300);
    expect(player.playing).toBe(false);
    expect(audio.pause).toHaveBeenCalledTimes(1);

    player.setPlaying(true);
    player.setPlaying(true);
    await advance(300);
    expect(player.playing).toBe(true);
    expect(audio.play).toHaveBeenCalledTimes(2);
    expect(audio.volume).toBe(0);
  });

  it("应该在暂停淡出时响应再次切换并恢复音量", async () => {
    const audio = await start(player);
    player.playOrPause();
    await advance(64);
    expect(player.playWhenReady).toBe(false);
    player.playOrPause();
    await advance(300);
    expect(player.playing).toBe(true);
    expect(audio.paused).toBe(false);
    expect(audio.volume).toBe(player.volume);
  });

  it("应该忽略暂停后迟到的起播确认", async () => {
    player.replacePlaylist(ids, "local", "local");
    await advance();
    const audio = audioNodes[0];
    audio.startDelay = 500;
    audio.ready();
    await advance();
    expect(audio.play).toHaveBeenCalledOnce();
    expect(player.playing).toBe(false);
    player.setPlaying(false);
    await advance(600);
    expect(audio.paused).toBe(true);
    expect(player.playing).toBe(false);
    expect(player.playWhenReady).toBe(false);
  });

  it.each(["解析", "缓冲"])("应该在%s期间记住暂停意图", async (stage) => {
    player.replacePlaylist(ids, "local", "local");
    if (stage === "缓冲") await advance();
    player.setPlaying(false);
    await advance();
    const audio = audioNodes[0];
    audio.ready();
    await advance(300);
    expect(player.playWhenReady).toBe(false);
    expect(audio.play).not.toHaveBeenCalled();
    player.setPlaying(true);
    await advance(300);
    expect(player.playing).toBe(true);
  });

  it("应该只采纳最后一次定位并保留暂停状态", async () => {
    const audio = await start(player);
    player.setPlaying(false);
    await advance(300);
    for (const time of [10, 60, 20]) player.seek(time);
    await advance(1500);
    expect(player.seek()).toBe(20);
    expect(player.progress).toBe(20);
    expect(audio.currentTime).toBe(20);
    expect(audio.paused).toBe(true);
  });

  it("应该忽略过期的歌曲详情，即使旧曲在手选目标准备时结束", async () => {
    const first = await start(player, [ids[0], 2, ids[2]]);
    const release = deferTrackDetail();
    player.playNextTrack();
    await advance();
    expect(getTrackDetail).toHaveBeenCalledOnce();
    player.playNextTrack();
    await advance();
    first.finish();
    audioNodes[1].ready();
    release();
    await advance(300);
    expect(player.currentTrackID).toBe(ids[2]);
    expect(player.playing).toBe(true);
    expect(audioNodes).toHaveLength(2);
    expect(audioNodes[1].play).toHaveBeenCalledOnce();
  });

  it("应该定期单独保存秒数，避免播放进度反复写入整个队列", async () => {
    const audio = await start(player);
    const write = vi.mocked(localStorage.setItem);
    write.mockClear();
    audio.currentTime = 12.5;
    await advance(5000);
    expect(write).toHaveBeenCalledWith("playerCurrentTrackTime", "12.5");
    expect(write).not.toHaveBeenCalledWith("player", expect.anything());
  });

  it("应该让自然结束接管已就绪的下一首，准备期间保持队列版本", async () => {
    settings.preloadNextTrack = true;
    const first = await start(player);
    const revision = player.queueRevision;
    first.currentTime = 12;
    await advance(1000);
    const next = audioNodes[1];
    next.ready();
    expect(player.queueRevision).toBe(revision);
    expect(next.play).not.toHaveBeenCalled();
    first.finish();
    await advance(300);
    expect(player.currentEntryId).toBe(player.entries[1].entryId);
    expect(next.play).toHaveBeenCalledOnce();
    expect(audioNodes).toHaveLength(2);
  });

  it("应该复用预加载中尚未完成的详情请求", async () => {
    settings.preloadNextTrack = true;
    const release = deferTrackDetail();
    const first = await start(player, [ids[0], 2]);
    first.currentTime = 12;
    await advance(1000);
    expect(getTrackDetail).toHaveBeenCalledOnce();
    player.playNextTrack();
    await advance();
    expect(player.currentTrackID).toBe(ids[0]);
    release();
    await advance();
    audioNodes[1].ready();
    await advance(300);
    expect(getTrackDetail).toHaveBeenCalledOnce();
    expect(audioNodes).toHaveLength(2);
    expect(player.currentTrackID).toBe(2);
    expect(player.playing).toBe(true);
  });

  it("应该在插播改变候选后释放旧预加载，并在插播就绪后消费条目", async () => {
    settings.preloadNextTrack = true;
    const first = await start(player);
    first.currentTime = 12;
    await advance(1000);
    const stale = audioNodes[1];
    player.addTrackToPlayNext(ids[2]);
    const inserted = player.upNext[0].entryId;
    player.playNextTrack();
    await advance();
    stale.ready();
    expect(stale.src).toBe("");
    expect(stale.play).not.toHaveBeenCalled();
    expect(player.upNext[0].entryId).toBe(inserted);
    expect(player.currentTrackID).toBe(ids[0]);
    audioNodes[2].ready();
    await advance(300);
    expect(player.upNext).toHaveLength(0);
    expect(player.currentEntryId).toBe(inserted);
    expect(player.currentTrackID).toBe(ids[2]);
  });

  it("应该保留被手选歌曲取代的插播条目", async () => {
    await start(player);
    player.addTrackToPlayNext(ids[2]);
    const inserted = player.upNext[0].entryId;
    player.playNextTrack();
    await advance();
    player.playEntry(player.entries[1].entryId);
    await advance();
    audioNodes[1].ready();
    audioNodes[2].ready();
    await advance(300);
    expect(player.currentTrackID).toBe(ids[1]);
    expect(player.upNext[0].entryId).toBe(inserted);
    expect(audioNodes[1].play).not.toHaveBeenCalled();
  });

  it("应该按条目区分连续同曲，删除当前项后播放其原有后继", async () => {
    await start(player, [ids[0], ids[0], ids[1]]);
    const [first, second, last] = player.entries;
    expect(first.entryId).not.toBe(second.entryId);
    player.playNextTrack();
    await advance();
    audioNodes[1].ready();
    await advance(300);
    expect(player.currentEntryId).toBe(second.entryId);
    player.removeEntry(second.entryId);
    await advance();
    audioNodes[2].ready();
    await advance(300);
    expect(player.currentEntryId).toBe(last.entryId);
    expect(player.entries).toEqual([first, last]);
  });

  it("应该在清空队列时同时停止旧曲与正在准备的插播", async () => {
    const first = await start(player);
    player.addTrackToPlayNext(ids[2]);
    player.playNextTrack();
    await advance();
    player.clearPlaylist();
    audioNodes[1].ready();
    await advance(300);
    expect(first.paused).toBe(true);
    expect(audioNodes[1].play).not.toHaveBeenCalled();
    expect(player.playing).toBe(false);
    expect(player.playWhenReady).toBe(false);
    expect(player.entries).toHaveLength(0);
    expect(player.upNext).toHaveLength(0);
  });

  it("旧槽的就绪回调不会取消新槽的缓冲超时", async () => {
    player.replacePlaylist(ids, "local", "local");
    await advance();
    const staleReady = player._pendingSlot.onReady;
    player.playNextTrack();
    await advance();
    staleReady();
    await advance(8100);
    expect(audioNodes[0].play).not.toHaveBeenCalled();
    expect(audioNodes[1].src).toBe("");
    expect(player.lastError?.code).toBe("LOAD_TIMEOUT");
  });

  it("应该在暂停时启动睡眠倒计时，按墙钟到期并保持暂停", async () => {
    const first = await start(player);
    player.setPlaying(false);
    await advance(300);
    player.setSleepTimer(1);
    await advance(30000);
    expect(player.sleepTimer.remainingSec).toBe(30);
    await advance(31000);
    expect(player.sleepTimer.mode).toBe("off");
    expect(player.playWhenReady).toBe(false);
    expect(first.play).toHaveBeenCalledOnce();
  });

  it.each(["单曲循环", "交叉淡化"])("应该让播完本首优先于%s", async (mode) => {
    const first = await start(player);
    if (mode === "单曲循环") player.repeatMode = "one";
    else settings.crossfadeSeconds = 5;
    player.setSleepTimerAfterTrack();
    first.currentTime = first.duration - 3;
    await advance(1000);
    expect(player.playing).toBe(true);
    first.finish();
    await advance(500);
    expect(player.sleepTimer.mode).toBe("off");
    expect(player.playing).toBe(false);
    expect(player.playWhenReady).toBe(false);
    expect(first.play).toHaveBeenCalledOnce();
    expect(audioNodes).toHaveLength(1);
  });
  it("按 v1 样本重放重试、冲突和错误，状态事件只发布一次", () => {
    const session = player.session;
    const { snapshot } = session.connect();
    expect(snapshot).toMatchObject(contract.initial);
    const events: unknown[] = [];
    const stop = session.subscribe((event) => events.push(event));
    for (const { command, expected } of contract.steps) {
      const result = session.dispatch({
        ...command,
        protocolVersion: contract.protocolVersion,
        clientId: contract.clientId,
        sessionId: snapshot.sessionId,
      });
      expect(result).toMatchObject(expected);
    }
    stop();
    expect(events).toMatchObject(contract.events);
    expect(player.upNext).toHaveLength(1);
  });

  it("PB-05 断线后用相同会话重读快照和在途命令，拒绝旧页和旧会话", async () => {
    await start(player);
    const session = player.session;
    const { snapshot } = session.connect();
    const command = {
      sessionId: snapshot.sessionId,
      protocolVersion: 1,
      clientId: "main",
      commandId: "c1",
      type: "next",
      payload: {},
    };
    expect(session.dispatch(command).status).toBe("accepted");
    expect(session.dispatch(command).status).toBe("accepted");
    await advance();
    audioNodes[1].ready();
    await advance();
    const { snapshot: current } = session.connect();
    expect(current.currentEntryId).toBe(player.entries[1].entryId);
    expect(current.revision).toBeGreaterThan(snapshot.revision);
    expect(session.getCommandResult("main", "c1")?.status).toBe("completed");
    expect(session.dispatch(command).status).toBe("completed");
    expect(session.dispatch({ ...command, sessionId: "expired" }).error).toBe(
      "STALE_SESSION",
    );
    expect(
      session.getQueuePage({ queueRevision: snapshot.queueRevision }).error,
    ).toBe("QUEUE_CONFLICT");
    expect(
      session.getQueuePage({
        queueRevision: current.queueRevision,
        offset: 1,
        limit: 1,
      }).entries,
    ).toEqual([player.entries[1]]);
    expect(audioNodes).toHaveLength(2);
  });

  it("PB-03 单曲重播后拒绝上一轮定位请求", async () => {
    const audio = await start(player);
    player.repeatMode = "one";
    const session = player.session;
    const initial = session.getSnapshot();
    audio.finish();
    await advance();
    const command = {
      sessionId: initial.sessionId,
      clientId: "main",
      protocolVersion: 1,
      commandId: "seek",
      type: "seekTo",
      expectedEntryId: initial.currentEntryId,
      expectedPlayId: initial.playId,
      payload: { positionMs: 20000 },
    };
    expect(session.dispatch(command).error).toBe("STALE_SNAPSHOT");
    expect(
      session.dispatch({
        ...command,
        commandId: "seek-2",
        expectedPlayId: player.playId,
      }).status,
    ).toBe("completed");
    expect(session.getSnapshot().positionMs).toBe(20000);
  });

  it("PB-04 插播起播遭拒绝时保留当前歌曲与候选条目", async () => {
    const first = await start(player);
    player.addTrackToPlayNext(ids[2]);
    const before = player.session.getSnapshot();
    player.playNextTrack();
    await advance();
    audioNodes[1].play.mockRejectedValueOnce(new Error("启动失败"));
    audioNodes[1].ready();
    await advance();
    expect(player.currentEntryId).toBe(before.currentEntryId);
    expect(player.queueRevision).toBe(before.queueRevision);
    expect(player.upNext).toHaveLength(1);
    expect(first.paused).toBe(false);
    expect(player.playbackState.playing).toBe(true);
  });

  it("PB-04 拖动期间队列已变化时拒绝旧的重排请求", async () => {
    await start(player);
    const { queueRevision, entries } = player;
    const [first, second] = entries;
    player.reversed = true;
    expect(player.moveEntry(second.entryId, 0, queueRevision).error).toBe(
      "QUEUE_CONFLICT",
    );
    expect(player.entries[0]).toBe(first);
    player.repeatMode = "on";
    player.playNextTrack();
    await advance();
    audioNodes[1].ready();
    await advance();
    expect(player.currentEntryId).toBe(entries[2].entryId);
  });

  it("Android 降音沿用用户最新音量，静音时切换焦点不能出声", async () => {
    const audio = await start(player);
    player.setDucked(true);
    expect(audio.volume).toBeCloseTo(0.28);
    player.volume = 0.5;
    expect(audio.volume).toBeCloseTo(0.14);
    player.setDucked(false);
    expect(audio.volume).toBe(0.5);
    player.volume = 0;
    player.setDucked(true);
    expect(audio.volume).toBe(0);
  });
  it("系统中断可撤销另一槽位尚未确认的播放", async () => {
    const first = await start(player);
    player.playNextTrack();
    await advance();
    const second = audioNodes[1];
    second.startDelay = 500;
    second.ready();
    first.pause();
    await advance(600);
    expect(second.paused).toBe(true);
    expect(player.playbackState).toMatchObject({
      playing: false,
      playWhenReady: false,
      loading: false,
    });
  });

  it("自然结束后的自动候选被删除时选择下一项", async () => {
    const first = await start(player);
    first.finish();
    await advance();
    player.removeEntry(player.entries[1].entryId);
    await advance();
    expect(audioNodes[1].src).toBe("");
    audioNodes[2].ready();
    await advance();
    expect(player.currentTrackID).toBe(ids[2]);
    expect(player.playing).toBe(true);
  });

  it("自动准备下一首时定位旧曲，恢复该曲并废弃旧候选", async () => {
    const first = await start(player);
    first.finish();
    await advance();
    player.seek(12);
    await advance();
    expect(first.play).toHaveBeenCalledTimes(2);
    expect(player.playbackState).toMatchObject({
      playing: true,
      loading: false,
    });
    expect(audioNodes[1].src).toBe("");
    expect(player.seek()).toBe(12);
  });

  it("交叉淡化中的静音同时终止旧音频", async () => {
    settings.crossfadeSeconds = 5;
    const first = await start(player);
    first.currentTime = 116;
    await advance(1000);
    const next = audioNodes[1];
    next.ready();
    await advance(500);
    expect(first.paused).toBe(false);
    expect(next.volume).toBeGreaterThan(0);
    player.mute();
    expect(first.paused).toBe(true);
    expect(next.volume).toBe(0);
  });

  it("候选无法解码时同一淡化窗口只尝试一次", async () => {
    settings.crossfadeSeconds = 5;
    const first = await start(player);
    first.currentTime = 116;
    await advance(1000);
    audioNodes[1].emit("error");
    await advance(3000);
    expect(audioNodes).toHaveLength(2);
    expect(player.playing).toBe(true);
    first.finish();
    await advance();
    audioNodes[2].ready();
    await advance();
    expect(player.currentTrackID).toBe(ids[1]);
  });

  it("损坏的首曲和播放中断后无法恢复的曲目均可顺序跳过", async () => {
    player.replacePlaylist(ids, "local", "local");
    await advance();
    audioNodes[0].emit("error");
    await advance();
    audioNodes[1].ready();
    await advance();
    expect(player.currentTrackID).toBe(ids[1]);
    audioNodes[1].emit("error");
    await advance();
    audioNodes[2].ready();
    await advance();
    expect(player.currentTrackID).toBe(ids[2]);
    expect(player.playing).toBe(true);
  });

  it("FM 异步获取候选后保留同一命令，空列表明确失败", async () => {
    const session = player.session;
    const command = {
      protocolVersion: 1,
      clientId: "host",
      sessionId: session.sessionId,
      commandId: "f1",
      type: "playFM",
      payload: {},
    };
    personalFM.mockResolvedValueOnce({ data: [] });
    expect(session.dispatch(command).status).toBe("accepted");
    await advance();
    expect(session.dispatch(command).error).toBe("FM_UNAVAILABLE");
    personalFM.mockResolvedValueOnce({
      data: ids.map((id) => ({ id, name: id, _local: true, dt: 120000 })),
    });
    const next = { ...command, commandId: "f2" };
    expect(session.dispatch(next).status).toBe("accepted");
    await advance();
    audioNodes[0].ready();
    await advance();
    expect(session.dispatch(next).status).toBe("completed");
    expect(player.isPersonalFM).toBe(true);
  });

  it("缓存写入中的预加载被接管后，只有备用源可重建故障槽位", async () => {
    settings.preloadNextTrack = true;
    const first = await start(player);
    const source = {
      sourceUrl: "https://example.test/audio",
      sourceType: "netease",
      cacheSpec: { track: { id: ids[1] } },
    };
    let finishCache!: () => void;
    const pendingCache = new Promise<void>((resolve) => {
      finishCache = resolve;
    });
    cacheTrackSource.mockReturnValueOnce(pendingCache);
    vi.spyOn(TrackSources.prototype, "resolve").mockResolvedValueOnce(source);
    let finishRecovery!: (result: typeof source) => void;
    vi.spyOn(TrackSources.prototype, "recover").mockReturnValueOnce(
      new Promise((resolve) => {
        finishRecovery = resolve;
      }),
    );
    first.currentTime = 12;
    await advance(1000);
    expect(cacheTrackSource).toHaveBeenCalledOnce();
    player.playNextTrack();
    audioNodes[1].emit("error");
    finishCache();
    await advance();
    expect(audioNodes).toHaveLength(2);
    finishRecovery({ ...source, sourceUrl: "https://example.test/backup" });
    await advance();
    audioNodes[2].ready();
    await advance();
    expect(audioNodes).toHaveLength(3);
    expect(player.currentTrackID).toBe(ids[1]);
  });

  describe("PB-07 音源故障恢复", () => {
    const url = (path: string, expi?: number, level = "hires") => ({
      data: [{ url: "https://example.test/" + path, expi, level }],
    });

    beforeEach(() => {
      isAccountLoggedIn.mockReturnValue(true);
      getTrackDetail.mockResolvedValue({ songs: [{ id: 2, dt: 120000 }] });
    });

    afterEach(() => {
      isAccountLoggedIn.mockReturnValue(false);
      getMP3.mockReset();
    });

    it.each([
      { action: "继续播放", playing: true, position: 17 },
      { action: "手动定位", playing: false, position: 42.5 },
    ])(
      "暂停后地址过期，$action 时刷新并保留收听身份",
      async ({ playing, position }) => {
        getMP3
          .mockResolvedValueOnce(url("expired", 1))
          .mockResolvedValueOnce(url("fresh"));
        const old = await start(player, [2]);
        const playId = player.playId;
        old.currentTime = 17;
        player.pause();
        await advance(2000);
        expect(getMP3).toHaveBeenCalledOnce();
        if (playing) player.play();
        else player.seek(position);
        await advance();
        expect(old.play).toHaveBeenCalledOnce();
        expect(getMP3).toHaveBeenCalledTimes(2);
        const fresh = audioNodes[1];
        expect(fresh.src).toBe("https://example.test/fresh");
        fresh.ready();
        await advance();
        expect(fresh.currentTime).toBe(position);
        expect(fresh.play).toHaveBeenCalledTimes(playing ? 1 : 0);
        expect(player.playing).toBe(playing);
        expect(player.playWhenReady).toBe(playing);
        expect(player.playId).toBe(playId);
      },
    );

    async function failNativeCache() {
      const invoke = vi.fn(async () => {
        await new Promise((resolve) => setTimeout(resolve, 100));
        return true;
      });
      vi.stubGlobal("window", { __TAURI__: { core: { invoke } } });
      getMP3
        .mockResolvedValueOnce({
          data: [{ ...url("cached").data[0], nativeCache: "grant-2" }],
        })
        .mockResolvedValueOnce(url("fresh"));
      const audio = await start(player, [2]);
      const playId = player.playId;
      audio.currentTime = 23;
      audio.error = { code: 3 };
      audio.emit("error");
      expect(invoke.mock.calls).toEqual([
        ["playback_cache_verify", { grant: "grant-2" }],
      ]);
      expect(getMP3).toHaveBeenCalledOnce();
      return playId;
    }

    it("原生校验确认缓存损坏后按原音质重试并续播", async () => {
      const playId = await failNativeCache();
      await advance(100);
      expect(getMP3.mock.calls).toEqual([
        [2, "hires"],
        [2, "hires"],
      ]);
      expect(audioNodes[1].src).toBe("https://example.test/fresh");
      audioNodes[1].ready();
      await advance();
      expect(audioNodes[1].currentTime).toBe(23);
      expect(player.playId).toBe(playId);
      expect(player.playing).toBe(true);
    });

    it("原生校验期间停止，迟到结果不会重新解析或起播", async () => {
      await failNativeCache();
      player.stop();
      await advance(100);
      expect(getMP3).toHaveBeenCalledOnce();
      expect(audioNodes).toHaveLength(1);
      expect(player.playing).toBe(false);
      expect(player.playWhenReady).toBe(false);
      expect(player.lastError).toBeNull();
    });

    it("短效预加载过期后仅在切歌时刷新，旧槽位失效", async () => {
      settings.preloadNextTrack = true;
      getMP3
        .mockResolvedValueOnce(url("old", 1))
        .mockResolvedValueOnce(url("fresh"));
      const first = await start(player, [ids[0], 2]);
      first.currentTime = 12;
      await advance(1000);
      const old = audioNodes[1];
      old.ready();
      await advance(5000);
      expect(getMP3).toHaveBeenCalledOnce();
      expect(old.src).toBe("");
      player.playNextTrack();
      await advance();
      expect(getMP3).toHaveBeenCalledTimes(2);
      expect(audioNodes[2].src).toBe("https://example.test/fresh");
      audioNodes[2].ready();
      await advance();
      expect(player.currentTrackID).toBe(2);
    });

    it("有效期未知的预加载在长时间暂停后仍可直接接管", async () => {
      settings.preloadNextTrack = true;
      getMP3.mockResolvedValueOnce(url("ready"));
      const first = await start(player, [ids[0], 2]);
      first.currentTime = 12;
      await advance(1000);
      audioNodes[1].ready();
      player.pause();
      await advance(13 * 60 * 1000);
      player.playNextTrack();
      await advance();
      expect(getMP3).toHaveBeenCalledOnce();
      expect(audioNodes).toHaveLength(2);
      expect(player.currentTrackID).toBe(2);
    });

    it("授权失效时停止当前请求，不连续切换队列中的其他歌曲", async () => {
      getMP3.mockRejectedValueOnce("AUTH_REQUIRED");
      player.replacePlaylist([2, 3, 4], 1, "playlist");
      await advance();
      expect(player.lastError?.code).toBe("AUTH_REQUIRED");
      expect(player.playWhenReady).toBe(false);
      expect(getTrackDetail).toHaveBeenCalledOnce();
      expect(getMP3).toHaveBeenCalledOnce();
    });

    it("损坏的缓存只清理一次，同一曲目重新解析可用来源", async () => {
      getTrackSource.mockResolvedValueOnce({
        id: "guest:2",
        source: new Uint8Array(12),
      });
      getMP3.mockResolvedValueOnce(url("fresh"));
      player.replacePlaylist([2], 1, "playlist");
      await advance();
      expect(deleteTrackSource).toHaveBeenCalledOnce();
      expect(deleteTrackSource).toHaveBeenCalledWith(2, "guest:2");
      expect(getMP3).toHaveBeenCalledOnce();
      expect(audioNodes[0].src).toBe("https://example.test/fresh");
    });

    it("详情请求超时后丢弃迟到结果", async () => {
      let resolveDetail!: () => void;
      getTrackDetail.mockImplementationOnce(async () => {
        await new Promise<void>((done) => {
          resolveDetail = done;
        });
        return { songs: [{ id: 2 }] };
      });
      player.replacePlaylist([2], 1, "playlist");
      await advance(45000);
      expect(player.lastError?.code).toBe("NETWORK_TIMEOUT");
      expect(player.loading).toBe(false);
      resolveDetail();
      await advance();
      expect(getMP3).not.toHaveBeenCalled();
      expect(audioNodes).toHaveLength(0);
    });

    it("恢复期间总时限到期时终止降级，迟到结果不能重建槽位", async () => {
      let finishRecovery!: () => void;
      getMP3
        .mockImplementationOnce(async () => {
          await new Promise((done) => setTimeout(done, 35000));
          return url("primary");
        })
        .mockImplementationOnce(async () => {
          await new Promise<void>((done) => {
            finishRecovery = done;
          });
          return url("late", 600, "lossless");
        });
      player.replacePlaylist([2], 1, "playlist");
      await advance(35000);
      audioNodes[0].emit("error");
      await advance(10000);
      expect(player.lastError?.code).toBe("NETWORK_TIMEOUT");
      finishRecovery();
      await advance();
      expect(getMP3).toHaveBeenCalledTimes(2);
      expect(audioNodes).toHaveLength(1);
    });

    it("降级返回已失败的实际音质时，跳过重复地址并终止重试", async () => {
      getMP3
        .mockResolvedValueOnce(url("primary"))
        .mockResolvedValueOnce(url("same-level"))
        .mockResolvedValueOnce(url("last", 600, "exhigh"));
      player.replacePlaylist([2], 1, "playlist");
      await advance();
      audioNodes[0].error = { code: 3 };
      audioNodes[0].emit("error");
      await advance();
      expect(audioNodes[1].src).toBe("https://example.test/last");
      audioNodes[1].error = { code: 3 };
      audioNodes[1].emit("error");
      await advance();
      expect(getMP3.mock.calls.map(([, level]) => level)).toEqual([
        "hires",
        "lossless",
        "exhigh",
      ]);
      expect(player.lastError?.code).toBe("DECODE_FAILED");
      expect(audioNodes).toHaveLength(2);
    });

    it("缓存读取期间停止，不再删除缓存、请求音源或起播", async () => {
      let finishRead!: () => void;
      getTrackSource.mockImplementationOnce(async () => {
        await new Promise<void>((done) => {
          finishRead = done;
        });
        return null;
      });
      player.replacePlaylist([2], 1, "playlist");
      await advance();
      player.stop();
      finishRead();
      await advance(60000);
      expect(getMP3).not.toHaveBeenCalled();
      expect(deleteTrackSource).not.toHaveBeenCalled();
      expect(player.lastError).toBeNull();
      expect(audioNodes).toHaveLength(0);
    });
  });
});
