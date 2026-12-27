import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  AndroidNativeAudioSlot,
  getAndroidNativeCapabilities,
  subscribeAndroidNativeEvents,
  syncAndroidNativeQueue,
} from '@/playback/native/androidAudioSlot';
import { BackendHandoffCoordinator } from '@/playback/client/handoff';
import queueSample from '../../contracts/playback/playback-queue.json';

describe('A1 Android 工程幂等注入脚本（scripts/patch-android-project.mjs）', () => {
  it('重复执行两次结果字节级一致且无重复依赖与清单声明', () => {
    const tmpRoot = fs.mkdtempSync(
      path.join(os.tmpdir(), 'ypm-android-patch-')
    );
    try {
      const appMain = path.join(tmpRoot, 'app', 'src', 'main');
      const pkgDir = path.join(
        appMain,
        'java',
        'com',
        'qier222',
        'yesplaymusic_t'
      );
      fs.mkdirSync(pkgDir, { recursive: true });
      fs.writeFileSync(
        path.join(pkgDir, 'MainActivity.kt'),
        'package com.qier222.yesplaymusic_t\nclass MainActivity : TauriActivity()\n',
        'utf8'
      );
      fs.writeFileSync(
        path.join(tmpRoot, 'app', 'build.gradle.kts'),
        'plugins { id("com.android.application") }\ndependencies {\n    implementation("androidx.core:core-ktx:1.13.1")\n}\n',
        'utf8'
      );
      fs.writeFileSync(
        path.join(appMain, 'AndroidManifest.xml'),
        [
          '<manifest xmlns:android="http://schemas.android.com/apk/res/android">',
          '    <application android:label="YesPlayMusic-T">',
          '        <activity android:name=".MainActivity" android:exported="true" />',
          '    </application>',
          '</manifest>',
        ].join('\n'),
        'utf8'
      );

      const scriptPath = path.resolve(
        process.cwd(),
        'scripts',
        'patch-android-project.mjs'
      );
      execFileSync(process.execPath, [scriptPath, '--target-dir', tmpRoot], {
        stdio: 'pipe',
      });

      const gradleAfterFirst = fs.readFileSync(
        path.join(tmpRoot, 'app', 'build.gradle.kts'),
        'utf8'
      );
      const manifestAfterFirst = fs.readFileSync(
        path.join(appMain, 'AndroidManifest.xml'),
        'utf8'
      );

      // 校验所有 Kotlin 源文件、固定 JNI 包与单测文件已写入且包名替换完整
      for (const kt of [
        'MainActivity.kt',
        'MediaPlaybackService.kt',
        'AndroidProfileVault.kt',
        'AndroidPlaybackCoordinator.kt',
        'NativePlaybackService.kt',
      ]) {
        const content = fs.readFileSync(path.join(pkgDir, kt), 'utf8');
        expect(content).toContain('package com.qier222.yesplaymusic_t');
        expect(content).not.toContain('__YPM_PACKAGE__');
      }
      const bridgePath = path.join(
        appMain,
        'java',
        'com',
        'qier222',
        'ypm',
        'bridge',
        'NativeRustBridge.kt'
      );
      expect(fs.existsSync(bridgePath)).toBe(true);
      expect(fs.readFileSync(bridgePath, 'utf8')).toContain(
        'package com.qier222.ypm.bridge'
      );
      const testPath = path.join(
        tmpRoot,
        'app',
        'src',
        'test',
        'java',
        'com',
        'qier222',
        'yesplaymusic_t',
        'AndroidCoordinatorTest.kt'
      );
      expect(fs.existsSync(testPath)).toBe(true);
      const samplePath = path.join(
        tmpRoot,
        'app/src/test/resources/playback-queue.json'
      );
      expect(JSON.parse(fs.readFileSync(samplePath, 'utf8'))).toEqual(
        queueSample
      );

      // 校验 Media3 依赖与 Manifest 服务声明均精确出现一次
      expect(gradleAfterFirst.match(/media3-exoplayer:1\.5\.1/g)).toHaveLength(
        1
      );
      expect(gradleAfterFirst.match(/media3-session:1\.5\.1/g)).toHaveLength(1);
      const nativeServices =
        manifestAfterFirst.match(
          /<service\b[^>]*android:name="\.NativePlaybackService"[^>]*>[\s\S]*?<\/service>/g
        ) ?? [];
      expect(nativeServices).toHaveLength(1);
      expect(nativeServices[0]).toContain(
        'android:foregroundServiceType="mediaPlayback"'
      );
      expect(nativeServices[0]).toContain(
        'android:name="androidx.media3.session.MediaSessionService"'
      );
      for (const permission of [
        'FOREGROUND_SERVICE',
        'FOREGROUND_SERVICE_MEDIA_PLAYBACK',
      ]) {
        expect(manifestAfterFirst).toContain(
          `android:name="android.permission.${permission}"`
        );
      }
      expect(
        manifestAfterFirst.match(
          /androidx\.media3\.session\.MediaButtonReceiver/g
        )
      ).toHaveLength(1);

      // 二次执行必须完全幂等
      execFileSync(process.execPath, [scriptPath, '--target-dir', tmpRoot], {
        stdio: 'pipe',
      });
      expect(
        fs.readFileSync(path.join(tmpRoot, 'app', 'build.gradle.kts'), 'utf8')
      ).toBe(gradleAfterFirst);
      expect(
        fs.readFileSync(path.join(appMain, 'AndroidManifest.xml'), 'utf8')
      ).toBe(manifestAfterFirst);
    } finally {
      fs.rmSync(tmpRoot, { recursive: true, force: true });
    }
  });
});

describe('AND-01 / AND-02 / PB-06 Android Media3 原生槽位与单会话交接', () => {
  function createMockAndroidBridge() {
    const calls = [];
    const bridge = {
      getNativeAudioCapabilities: vi.fn(() =>
        JSON.stringify({
          backend: 'android-media3-exoplayer',
          available: true,
          headlessRustLoaded: true,
          deviceHotplugPause: true,
          bitPerfect: false,
        })
      ),
      nativePrepare: vi.fn(reqJson => {
        calls.push('nativePrepare');
        const req = JSON.parse(reqJson);
        return JSON.stringify({
          ok: true,
          slotId: 'android-m3-1',
          durationMs: req.durationMs || 200000,
          positionMs: req.initialPositionMs || 0,
          signalChain: {
            input: {
              sourceKind: 'remote',
              container: 'audio/flac',
              codec: 'flac',
            },
            decode: { sampleRateHz: 48000, bitDepth: 16, channels: 2 },
            processing: { dspOrder: [], estimatedLatencyMs: 80 },
            output: {
              backend: 'android-media3',
              actualDeviceName: 'Pixel Buds Pro',
              sampleRateHz: 48000,
              bitDepth: 16,
              isFloat: false,
              underruns: 0,
            },
            verification: {
              verifiedBitPerfect: false,
              notes: 'Media3 AudioTrack 系统混音',
            },
          },
        });
      }),
      nativeStart: vi.fn(() => {
        calls.push('nativeStart');
        return JSON.stringify({
          ok: true,
          slotId: 'android-m3-1',
          positionMs: 12000,
          playing: true,
        });
      }),
      nativePause: vi.fn(() => {
        calls.push('nativePause');
        return JSON.stringify({
          ok: true,
          slotId: 'android-m3-1',
          positionMs: 25000,
          playing: false,
        });
      }),
      nativeSeek: vi.fn((_id, posMs) => {
        calls.push(`nativeSeek:${posMs}`);
        return JSON.stringify({ ok: true, positionMs: posMs });
      }),
      nativeSetGain: vi.fn((slotId, vol, muted) => {
        calls.push(`nativeSetGain:${slotId}:${vol}:${muted}`);
      }),
      nativeGetSnapshot: vi.fn(() =>
        JSON.stringify({
          ok: true,
          active: true,
          playing: true,
          positionMs: 15000,
          durationMs: 200000,
          currentEntryId: 102,
          signalChain: {
            output: { backend: 'android-media3', sampleRateHz: 48000 },
          },
        })
      ),
      nativeDispose: vi.fn(slotId => {
        calls.push(`nativeDispose:${slotId}`);
        return true;
      }),
      stopService: vi.fn(() => {
        calls.push('stopLegacyHtmlService');
      }),
    };
    return { bridge, calls };
  }

  it('AND-01 & AND-02：静默准备、启动、自动切歌对齐、拔耳机暂停与幂等释放', async () => {
    const { bridge, calls } = createMockAndroidBridge();
    const caps = getAndroidNativeCapabilities(bridge);
    expect(caps.available).toBe(true);
    expect(caps.backend).toBe('android-media3-exoplayer');

    const slot = new AndroidNativeAudioSlot({
      entryId: 'e-101',
      trackId: '1901371647',
      title: 'Amber Nocturne',
      durationMs: 200000,
      src: 'https://m7.music.126.net/demo.flac',
      initialPositionSec: 12,
      volume: 0.7,
      bridge,
    });
    const onReady = vi.fn();
    const onDeviceLost = vi.fn();
    const onTransition = vi.fn();
    slot.onReady = onReady;
    slot.onDeviceLost = onDeviceLost;
    slot.onNativeTransition = onTransition;

    await Promise.resolve();
    expect(onReady).toHaveBeenCalledTimes(1);
    expect(slot.state()).toBe('loaded');
    // 静默预备阶段严禁提前启动或抢占焦点
    expect(calls).toEqual(['nativePrepare']);
    expect(JSON.parse(bridge.nativePrepare.mock.calls[0][0]).entryId).toBe(101);
    slot.volume(0.8);
    expect(bridge.nativeSetGain).toHaveBeenCalledWith(
      'android-m3-1',
      0.8,
      false
    );

    const onStarted = vi.fn();
    slot.play(onStarted);
    expect(onStarted).toHaveBeenCalledTimes(1);
    expect(slot.playing()).toBe(true);

    // 锁屏/后台由 Media3 自动切歌后只通知前端对齐，不重复发 next
    slot._handleNativeEvent({
      type: 'mediaTransition',
      entryId: 102,
      trackId: '1901371648',
    });
    expect(onTransition).toHaveBeenCalledTimes(1);
    expect(onTransition.mock.calls[0][0].entryId).toBe('e-102');

    // 拔耳机/蓝牙断连立即暂停且触发 onDeviceLost
    slot._handleNativeEvent({
      type: 'deviceLost',
      reason: 'becoming_noisy',
      positionMs: 25000,
    });
    expect(slot.playing()).toBe(false);
    expect(onDeviceLost).toHaveBeenCalledTimes(1);

    // 幂等释放：重复调用只触发一次 nativeDispose
    slot.unload();
    slot.unload();
    expect(bridge.nativeDispose).toHaveBeenCalledTimes(1);
  });

  it('PB-06：HTML 与 Android Media3 双向交接严格保证单会话顺序（先释放旧服务再授予新输出权）', async () => {
    const { bridge, calls } = createMockAndroidBridge();
    const coord = new BackendHandoffCoordinator('html');
    let activeSlot = null;

    // 1. HTML -> Media3 原生
    const toNative = await coord.switchBackend({
      targetBackend: 'native',
      checkpoint: { playWhenReady: true, positionMs: 12000, volume: 0.8 },
      adapters: {
        html: {
          prepare: async () => null,
          release: async () => {
            calls.push('htmlPauseAndUnload');
            bridge.stopService();
            return { positionMs: 12000, silent: true };
          },
          takeover: async () => ({ positionMs: 12000, playing: true }),
          dispose: async () => {},
        },
        native: {
          prepare: async () => {
            activeSlot = new AndroidNativeAudioSlot({
              entryId: 'e-101',
              trackId: '1901371647',
              src: 'https://m7.music.126.net/demo.flac',
              initialPositionSec: 12,
              volume: 0.8,
              bridge,
            });
            await Promise.resolve();
            return activeSlot;
          },
          release: async () => {
            activeSlot?.unload();
            return { positionMs: 25000, silent: true };
          },
          takeover: async (_token, state) => {
            state.prepared.play();
            return { positionMs: 12000, playing: state.prepared.playing() };
          },
          dispose: async () => activeSlot?.unload(),
        },
      },
    });

    expect(toNative.ok).toBe(true);
    expect(coord.activeBackend).toBe('native');
    // 顺序必须为：静默准备 Media3 → 释放 HTML 并停止旧保活服务 → 授予 Media3 输出权
    expect(calls.indexOf('nativePrepare')).toBeLessThan(
      calls.indexOf('stopLegacyHtmlService')
    );
    expect(calls.indexOf('stopLegacyHtmlService')).toBeLessThan(
      calls.indexOf('nativeStart')
    );

    // 2. Media3 原生 -> HTML 回切
    const toHtml = await coord.switchBackend({
      targetBackend: 'html',
      checkpoint: { playWhenReady: true, positionMs: 25000, volume: 0.8 },
      adapters: {
        html: {
          prepare: async () => ({ id: 'html-slot' }),
          release: async () => ({ positionMs: 25000, silent: true }),
          takeover: async () => {
            calls.push('htmlStart');
            return { positionMs: 25000, playing: true };
          },
          dispose: async () => {},
        },
        native: {
          prepare: async () => null,
          release: async () => {
            activeSlot?.unload();
            return { positionMs: 25000, silent: true };
          },
          takeover: async () => ({ positionMs: 25000, playing: false }),
          dispose: async () => activeSlot?.unload(),
        },
      },
    });

    expect(toHtml.ok).toBe(true);
    expect(coord.activeBackend).toBe('html');
    expect(calls.indexOf('nativeDispose:android-m3-1')).toBeLessThan(
      calls.indexOf('htmlStart')
    );
  });
});

describe('AndroidNativeAudioSlot 版本校验、去重与生命周期隔离', () => {
  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  function createBridge(overrides: Record<string, unknown> = {}) {
    let seq = 0;
    return {
      nativePrepare: vi.fn((reqJson: string) => {
        const req = JSON.parse(reqJson);
        return JSON.stringify({
          ok: true,
          slotId: `android-${++seq}`,
          durationMs: req.durationMs || 180000,
          positionMs: req.initialPositionMs || 0,
        });
      }),
      nativeStart: vi.fn((slotId: string) =>
        JSON.stringify({
          ok: true,
          slotId,
          playing: true,
          positionMs: 0,
          loadGeneration: 2,
          sessionId: 's-1',
        })
      ),
      nativePause: vi.fn((slotId: string) =>
        JSON.stringify({ ok: true, slotId, playing: false, positionMs: 4000 })
      ),
      nativeSeek: vi.fn((_slotId: string, positionMs: number) =>
        JSON.stringify({ ok: true, positionMs })
      ),
      nativeGetSnapshot: vi.fn((): string | null => null),
      nativeDispose: vi.fn(() => true),
      nativeSyncQueue: vi.fn(() => true),
      ...overrides,
    };
  }

  describe('Media3 异步起播', () => {
    const start = {
      ok: true,
      slotId: 'android-1',
      sessionId: 's-1',
      playId: 'play-2',
      revision: 10,
      playWhenReady: true,
      playing: false,
      signalChain: {},
    };
    const playing = { ...start, type: 'state', revision: 11, playing: true };
    let slot: AndroidNativeAudioSlot;

    async function prepare(response: object = start) {
      vi.useFakeTimers();
      const win: Record<string, unknown> = {};
      vi.stubGlobal('window', win);
      const bridge = createBridge({
        nativeStart: vi.fn(() => JSON.stringify(response)),
      });
      slot = new AndroidNativeAudioSlot({
        entryId: 'e-1',
        trackId: 't-1',
        src: 'https://example.test/1.flac',
        volume: 0,
        bridge,
      });
      await Promise.resolve();
      const emit = win.__YPM_ANDROID_NATIVE_EVENT__ as (raw: unknown) => void;
      const onStarted = vi.fn();
      const onError = vi.fn();
      slot.onError = onError;
      slot.play(onStarted);
      return { bridge, emit, onStarted, onError };
    }

    afterEach(() => slot.dispose());

    for (const error of ['SERVICE_START_FAILED', 'START_TIMEOUT']) {
      it(`冷启动返回 ${error} 时停止等待并允许用户重试`, async () => {
        const { bridge, emit, onStarted, onError } = await prepare({
          ok: false,
          error,
        });
        expect(onError).toHaveBeenCalledWith(error);
        await vi.advanceTimersByTimeAsync(10000);
        expect(bridge.nativeGetSnapshot).not.toHaveBeenCalled();
        expect(bridge.nativeStart).toHaveBeenCalledTimes(1);
        expect(slot.playing()).toBe(false);

        const retry = vi.fn();
        bridge.nativeStart.mockReturnValueOnce(JSON.stringify(start));
        slot.play(retry);
        emit(playing);
        expect(bridge.nativeStart).toHaveBeenCalledTimes(2);
        expect(retry).toHaveBeenCalledTimes(1);
        expect(onStarted).not.toHaveBeenCalled();
      });
    }

    it('缓冲中不重复启动，当前播放实例进入播放态后仅确认一次', async () => {
      const { bridge, emit, onStarted } = await prepare();
      slot.play();
      expect(bridge.nativeStart).toHaveBeenCalledTimes(1);
      emit({ ...playing, revision: 9 });
      emit({ ...playing, slotId: 'android-2' });
      emit({ ...playing, playId: 'play-1' });
      emit({ ...start, type: 'state' });
      expect(slot.playing()).toBe(false);
      expect(onStarted).not.toHaveBeenCalled();
      emit(playing);
      emit(playing);
      expect(slot.playing()).toBe(true);
      expect(onStarted).toHaveBeenCalledTimes(1);
      expect(bridge.nativeGetSnapshot).not.toHaveBeenCalled();
    });

    it('首次激活时队列未绑定，收到当前条目的播放事件后才恢复增益', async () => {
      const activation = {
        ...start,
        sessionId: null,
        playId: null,
        activeSlotId: start.slotId,
        currentEntryId: 1,
        loadGeneration: 1,
        queueRevision: 0,
        seekSeq: 0,
      };
      const { emit, onStarted } = await prepare(activation);
      onStarted.mockImplementation(() => slot.fade(0, 0.8, 100));
      expect(slot.volume()).toBe(0);
      emit({ ...activation, type: 'state', revision: 11, playing: true });
      expect(onStarted).toHaveBeenCalledTimes(1);
      expect(slot.volume()).toBe(0.8);
    });

    it('丢失起播事件时每 2 秒核对快照，确认后恢复 10 秒间隔', async () => {
      const { bridge, onStarted } = await prepare();
      const active = { ...start, active: true, activeSlotId: start.slotId };
      bridge.nativeGetSnapshot
        .mockReturnValueOnce(JSON.stringify(active))
        .mockReturnValue(JSON.stringify({ ...active, playing: true }));
      await vi.advanceTimersByTimeAsync(2000);
      expect(bridge.nativeGetSnapshot).toHaveBeenCalledTimes(1);
      expect(onStarted).not.toHaveBeenCalled();
      await vi.advanceTimersByTimeAsync(2000);
      expect(onStarted).toHaveBeenCalledTimes(1);
      await vi.advanceTimersByTimeAsync(10000);
      expect(bridge.nativeGetSnapshot).toHaveBeenCalledTimes(3);
      expect(onStarted).toHaveBeenCalledTimes(1);
    });

    it('缓冲中暂停后再次播放，只确认恢复请求', async () => {
      const { bridge, emit, onStarted } = await prepare();
      bridge.nativePause.mockReturnValueOnce(
        JSON.stringify({
          ok: true,
          playing: false,
          positionMs: 0,
          revision: 12,
        })
      );
      slot.pause();
      emit(playing);
      expect(slot.playing()).toBe(false);
      await vi.advanceTimersByTimeAsync(2000);
      expect(bridge.nativeGetSnapshot).not.toHaveBeenCalled();
      const resumed = vi.fn();
      bridge.nativeStart.mockReturnValueOnce(
        JSON.stringify({ ...start, revision: 13 })
      );
      slot.play(resumed);
      emit({ ...playing, revision: 14 });
      expect(bridge.nativeStart).toHaveBeenCalledTimes(2);
      expect(onStarted).not.toHaveBeenCalled();
      expect(resumed).toHaveBeenCalledTimes(1);
    });

    for (const action of ['pause', 'dispose', 'error', 'deviceLost', 'ended']) {
      it(`缓冲中 ${action} 后迟到的状态不能确认起播`, async () => {
        const { bridge, emit, onStarted } = await prepare();
        if (action === 'pause') slot.pause();
        else if (action === 'dispose') slot.dispose();
        else emit({ ...start, type: action });
        await vi.advanceTimersByTimeAsync(2000);
        expect(bridge.nativeGetSnapshot).not.toHaveBeenCalled();
        emit(playing);
        expect(onStarted).not.toHaveBeenCalled();
      });
    }
  });

  it('拒绝旧 sessionId/loadGeneration/seekSeq/revision/playId，并去重切换与终态回调', async () => {
    const win: Record<string, unknown> = {};
    vi.stubGlobal('window', win);
    const bridge = createBridge();
    const slot = new AndroidNativeAudioSlot({
      entryId: 'e-10',
      trackId: 't-10',
      src: 'https://example.test/10.flac',
      sessionId: 's-1',
      playId: 'play-2',
      bridge,
    });
    const onTransition = vi.fn();
    const onState = vi.fn();
    const onDeviceLost = vi.fn();
    const onEnd = vi.fn();
    slot.onNativeTransition = onTransition;
    slot.onNativeState = onState;
    slot.onDeviceLost = onDeviceLost;
    slot.onEnd = onEnd;
    await Promise.resolve();
    slot.play();

    // nativeStart 提升了原生 loadGeneration 到 2，拒绝 loadGeneration=1 与其他旧字段
    for (const stale of [
      { type: 'state', sessionId: 's-old', positionMs: 50000, playing: false },
      { type: 'state', loadGeneration: 1, positionMs: 50000, playing: false },
      { type: 'state', playId: 'play-1', positionMs: 50000, playing: false },
      {
        type: 'state',
        playId: 'play-wrong',
        positionMs: 50000,
        playing: false,
      },
      { type: 'mediaTransition', entryId: 11, loadGeneration: 2 },
      {
        type: 'mediaTransition',
        entryId: 11,
        playId: 'play-1',
        loadGeneration: 3,
      },
      { type: 'ended', playId: 'play-1' },
      { type: 'deviceLost', sessionId: 's-old' },
    ]) {
      slot._handleNativeEvent(stale);
    }
    expect(onTransition).not.toHaveBeenCalled();
    expect(onState).not.toHaveBeenCalled();
    expect(onEnd).not.toHaveBeenCalled();
    expect(onDeviceLost).not.toHaveBeenCalled();

    // 有效切换推进到 e-11 / play-3 / gen 3 / rev 10；重复切换与旧 revision 均被忽略
    slot._handleNativeEvent({
      type: 'mediaTransition',
      entryId: 11,
      loadGeneration: 3,
      playId: 'play-3',
      revision: 10,
      positionMs: 0,
      playing: true,
    });
    slot._handleNativeEvent({
      type: 'mediaTransition',
      entryId: 11,
      loadGeneration: 3,
      playId: 'play-3',
      revision: 10,
    });
    slot._handleNativeEvent({
      type: 'state',
      loadGeneration: 3,
      playId: 'play-3',
      revision: 9,
      positionMs: 99999,
      playing: false,
    });
    expect(onTransition).toHaveBeenCalledTimes(1);
    expect(onState).toHaveBeenCalledTimes(1);

    // 后续同条目/同世代快照对账不重复触发 onNativeTransition
    bridge.nativeGetSnapshot.mockReturnValueOnce(
      JSON.stringify({
        ok: true,
        active: true,
        activeSlotId: 'android-1',
        sessionId: 's-1',
        loadGeneration: 3,
        playId: 'play-3',
        revision: 10,
        currentEntryId: 11,
        positionMs: 3000,
        playing: true,
      })
    );
    expect(slot.reconcile()).not.toBeNull();
    expect(onTransition).toHaveBeenCalledTimes(1);
    expect(onState).toHaveBeenCalledTimes(2);

    // 旧 play-2 已被退役，即使 revision 更高也拒绝
    slot._handleNativeEvent({
      type: 'ended',
      loadGeneration: 3,
      playId: 'play-2',
      revision: 11,
    });
    expect(onEnd).not.toHaveBeenCalled();

    // 终态回调重复触发只派发一次；恢复播放后重新武装
    slot._handleNativeEvent({
      type: 'deviceLost',
      loadGeneration: 3,
      playId: 'play-3',
      revision: 12,
      positionMs: 3200,
    });
    slot._handleNativeEvent({
      type: 'deviceLost',
      loadGeneration: 3,
      playId: 'play-3',
      revision: 13,
      positionMs: 3200,
    });
    expect(onDeviceLost).toHaveBeenCalledTimes(1);
    slot._handleNativeEvent({
      type: 'state',
      loadGeneration: 3,
      playId: 'play-3',
      revision: 14,
      playing: true,
      positionMs: 3200,
    });
    slot._handleNativeEvent({
      type: 'ended',
      loadGeneration: 3,
      playId: 'play-3',
      revision: 15,
    });
    expect(onEnd).toHaveBeenCalledTimes(1);

    // 同步队列切到新会话 s-2 后保留原生 loadGeneration(3)，拒绝 s-1 且接受 s-2
    const fakePlayer = {
      _slot: slot,
      _queue: {
        layoutRevision: 1,
        revision: 1,
        entries: [],
        randomOrder: null,
        upNext: [],
        cursor: -1,
        repeatMode: 'off',
        reversed: false,
      },
      session: { sessionId: 's-2' },
      enabled: false,
      currentTrack: { id: 0 },
      volume: 1,
      _volumeBeforeMuted: 1,
      isPersonalFM: false,
      playWhenReady: false,
      playId: 'play-3',
      seek: () => 0,
    };
    expect(syncAndroidNativeQueue(fakePlayer, bridge)).toBe(true);
    slot._handleNativeEvent({
      type: 'state',
      sessionId: 's-1',
      loadGeneration: 3,
      playing: true,
    });
    expect(slot.playing()).toBe(false);
    slot._handleNativeEvent({
      type: 'state',
      sessionId: 's-2',
      loadGeneration: 2,
      playing: true,
    });
    expect(slot.playing()).toBe(false);
    slot._handleNativeEvent({
      type: 'state',
      sessionId: 's-2',
      loadGeneration: 3,
      playing: true,
    });
    expect(slot.playing()).toBe(true);

    slot.unload();
  });

  it('无 loadGeneration 的重复 mediaTransition 与异步 reconcile 并发去重并丢弃过期快照', async () => {
    vi.useFakeTimers();
    const win: Record<string, unknown> = {};
    vi.stubGlobal('window', win);
    const resolvers: ((val: string) => void)[] = [];
    const bridge = createBridge({
      nativeStart: vi.fn((slotId: string) =>
        JSON.stringify({ ok: true, slotId, playing: true, positionMs: 0 })
      ),
      nativeGetSnapshot: vi.fn(
        () =>
          new Promise<string>(resolve => {
            resolvers.push(resolve);
          })
      ),
    });
    const slot = new AndroidNativeAudioSlot({
      entryId: 'e-1',
      trackId: 't-1',
      src: 'https://example.test/1.flac',
      bridge,
    });
    const onTransition = vi.fn();
    slot.onNativeTransition = onTransition;
    await vi.advanceTimersByTimeAsync(0);
    slot.play();

    // play() 读取一次 signalChain（异步返回值被忽略），清零以便观察 reconcile
    resolvers.length = 0;
    bridge.nativeGetSnapshot.mockClear();

    slot._handleNativeEvent({ type: 'mediaTransition', entryId: 2 });
    slot._handleNativeEvent({ type: 'mediaTransition', entryId: 2 });
    expect(onTransition).toHaveBeenCalledTimes(1);

    // 异步 reconcile 并发合并，且期间到达的 deviceLost 使旧快照被丢弃
    const p1 = slot.reconcile(false);
    const p2 = slot.reconcile(false);
    expect(p2).toBe(p1);
    expect(resolvers).toHaveLength(1);
    slot._handleNativeEvent({ type: 'deviceLost', positionMs: 1200 });
    resolvers[0](
      JSON.stringify({
        ok: true,
        active: true,
        activeSlotId: 'android-1',
        playing: true,
        positionMs: 800,
      })
    );
    expect(await p1).toBeNull();
    expect(slot.playing()).toBe(false);

    // 挂起期间多次 refresh=true 合并为单次补读且跳过中间快照
    resolvers.length = 0;
    const onState = vi.fn();
    slot.onNativeState = onState;
    const r1 = slot.reconcile(false);
    void slot.reconcile(true);
    void slot.reconcile(true);
    expect(resolvers).toHaveLength(1);
    resolvers[0](
      JSON.stringify({
        ok: true,
        active: true,
        activeSlotId: 'android-1',
        playing: true,
        positionMs: 1000,
      })
    );
    await vi.advanceTimersByTimeAsync(0);
    expect(resolvers).toHaveLength(2);
    expect(onState).not.toHaveBeenCalled();
    resolvers[1](
      JSON.stringify({
        ok: true,
        active: true,
        activeSlotId: 'android-1',
        playing: true,
        positionMs: 2500,
      })
    );
    await expect(r1).resolves.toMatchObject({ positionMs: 2500 });
    expect(onState).toHaveBeenCalledTimes(1);

    slot.unload();
  });

  it('候选槽准备不劫持活动槽事件，最后一个槽与订阅释放后清理 window 钩子', async () => {
    const win: Record<string, unknown> = {};
    vi.stubGlobal('window', win);
    const bridge = createBridge();
    const first = new AndroidNativeAudioSlot({
      entryId: 'e-1',
      trackId: 't-1',
      src: 'https://example.test/1.flac',
      bridge,
    });
    const onFirstLost = vi.fn();
    first.onDeviceLost = onFirstLost;
    await Promise.resolve();
    first.play();

    const candidate = new AndroidNativeAudioSlot({
      entryId: 'e-2',
      trackId: 't-2',
      src: 'https://example.test/2.flac',
      bridge,
    });
    const onCandidateLost = vi.fn();
    candidate.onDeviceLost = onCandidateLost;
    await Promise.resolve();

    const emit = win.__YPM_ANDROID_NATIVE_EVENT__ as (raw: unknown) => void;
    expect(typeof emit).toBe('function');

    // 无 slotId 事件仍路由给正在播放的活动槽，而非刚准备好的候选槽
    emit({ type: 'deviceLost', sessionId: 's-1', loadGeneration: 2 });
    expect(onFirstLost).toHaveBeenCalledTimes(1);
    expect(onCandidateLost).not.toHaveBeenCalled();

    const unsub = subscribeAndroidNativeEvents(() => {});
    candidate.unload();
    first.unload();
    expect(typeof win.__YPM_ANDROID_NATIVE_EVENT__).toBe('function');
    unsub();
    expect(win.__YPM_ANDROID_NATIVE_EVENT__).toBeUndefined();
  });

  it('Android 事件优先低频 watchdog：30 秒稳态快照从 15 次降至 3 次，起播直出 signalChain 免快照', async () => {
    vi.useFakeTimers();
    try {
      const win: Record<string, unknown> = {};
      vi.stubGlobal('window', win);
      let snapshotCalls = 0;
      const bridge = createBridge({
        nativeStart: vi.fn((slotId: string) =>
          JSON.stringify({
            ok: true,
            slotId,
            playing: true,
            positionMs: 0,
            durationMs: 180000,
            signalChain: { output: { actualDeviceName: 'USB DAC' } },
          })
        ),
        nativeGetSnapshot: vi.fn(() => {
          snapshotCalls++;
          return JSON.stringify({
            ok: true,
            active: true,
            activeSlotId: 'android-1',
            playing: true,
            positionMs: snapshotCalls * 10000,
            durationMs: 180000,
          });
        }),
      });
      const slot = new AndroidNativeAudioSlot({
        entryId: 'e-1',
        trackId: 't-1',
        src: 'https://example.test/1.flac',
        bridge,
      });
      await Promise.resolve();
      slot.play();
      // 起播已带 signalChain，不触发额外 nativeGetSnapshot
      expect(snapshotCalls).toBe(0);
      expect(slot.signalChain).toEqual({
        output: { actualDeviceName: 'USB DAC' },
      });

      // 30 秒稳态播放仅触发 3 次 10s watchdog（原 2s 轮询为 15 次）
      await vi.advanceTimersByTimeAsync(30000);
      expect(snapshotCalls).toBe(3);
      slot.unload();
    } finally {
      vi.useRealTimers();
    }
  });
});
