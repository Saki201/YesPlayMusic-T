import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const testDoubles = vi.hoisted(() => ({
  authRevision: { value: 0 },
  watch: vi.fn(() => vi.fn()),
  buildSessionCookie: vi.fn(() => 'MUSIC_U=new-cookie'),
  isLoggedIn: vi.fn(() => true),
  doLogout: vi.fn(),
  setPlaybackCacheScope: vi.fn(),
  updateCachePolicy: vi.fn(),
  syncAndroidAuthProfile: vi.fn(() => false),
  revokeAndroidAuthProfile: vi.fn(() => true),
  startPlaybackStorage: vi.fn(),
  invoke: vi.fn(),
}));

vi.mock('vue', () => ({ watch: testDoubles.watch }));
vi.mock('@/utils/auth', () => ({
  authRevision: testDoubles.authRevision,
  buildSessionCookie: testDoubles.buildSessionCookie,
  doLogout: testDoubles.doLogout,
  isLoggedIn: testDoubles.isLoggedIn,
}));
vi.mock('@/utils/db', () => ({
  setPlaybackCacheScope: testDoubles.setPlaybackCacheScope,
  updateCachePolicy: testDoubles.updateCachePolicy,
}));
vi.mock('@/playback/native/androidAudioSlot', () => ({
  revokeAndroidAuthProfile: testDoubles.revokeAndroidAuthProfile,
  syncAndroidAuthProfile: testDoubles.syncAndroidAuthProfile,
}));
vi.mock('../playback/html/storage', () => ({
  startPlaybackStorage: testDoubles.startPlaybackStorage,
}));

import { resolveOfficialTrack, startPlayback } from '@/playback/client/host';

describe('Android 档案保存失败时的播放会话授权', () => {
  beforeEach(() => {
    testDoubles.authRevision.value = 0;
    testDoubles.watch.mockClear();
    testDoubles.buildSessionCookie
      .mockReset()
      .mockReturnValue('MUSIC_U=new-cookie');
    testDoubles.isLoggedIn.mockReturnValue(true);
    testDoubles.syncAndroidAuthProfile.mockReset().mockReturnValue(false);
    testDoubles.revokeAndroidAuthProfile.mockReturnValue(true);
    testDoubles.invoke
      .mockReset()
      .mockResolvedValue({ token: 'new-account-token' });
    testDoubles.startPlaybackStorage.mockImplementation(
      async (_player, profile, invoke) => {
        await invoke('playback_open', { scope: profile });
        return vi.fn();
      }
    );
    vi.stubEnv('IS_TAURI', 'true');
    vi.stubGlobal(
      'CustomEvent',
      class {
        constructor(type, options) {
          this.type = type;
          this.detail = options?.detail;
        }
      }
    );
    vi.stubGlobal('window', {
      __TAURI__: { core: { invoke: testDoubles.invoke } },
      dispatchEvent: vi.fn(),
    });
  });

  afterEach(() => {
    vi.unstubAllEnvs();
    vi.unstubAllGlobals();
  });

  it('does not activate the new Rust token before Android profile persistence succeeds', async () => {
    const player = { loadGeneration: 1, init: vi.fn() };
    const store = {
      state: {
        player,
        data: { loginMode: 'account', user: { userId: '99' } },
        settings: { cacheLimit: 0, automaticallyCacheSongs: false },
      },
    };

    const stop = await startPlayback(store);

    expect(testDoubles.syncAndroidAuthProfile).toHaveBeenCalledWith(
      'account-99',
      'MUSIC_U=new-cookie'
    );
    expect(testDoubles.invoke).toHaveBeenCalledTimes(1);
    expect(testDoubles.invoke).toHaveBeenCalledWith(
      'playback_open',
      expect.objectContaining({ scope: 'account-99' })
    );
    expect(resolveOfficialTrack({ trackId: 'track-1' })).toBeUndefined();
    expect(window.dispatchEvent).toHaveBeenCalledWith(
      expect.objectContaining({
        type: 'ypm:android-profile-status',
        detail: { code: 'PROFILE_PERSIST_FAILED', operation: 'save' },
      })
    );

    stop();
  });

  it('keeps native playback unavailable and reports a failed revoke while opening guest scope', async () => {
    testDoubles.revokeAndroidAuthProfile.mockReturnValue(false);
    testDoubles.startPlaybackStorage.mockImplementation(
      async (_player, profile, invoke) => {
        await invoke('playback_open', { scope: profile });
        return vi.fn();
      }
    );
    const player = { loadGeneration: 1, init: vi.fn() };
    const store = {
      state: {
        player,
        data: { loginMode: null, user: null },
        settings: { cacheLimit: 0, automaticallyCacheSongs: false },
      },
    };

    const stop = await startPlayback(store);

    expect(testDoubles.revokeAndroidAuthProfile).toHaveBeenCalledTimes(1);
    expect(window.dispatchEvent).toHaveBeenCalledWith(
      expect.objectContaining({
        type: 'ypm:android-profile-status',
        detail: { code: 'PROFILE_PERSIST_FAILED', operation: 'revoke' },
      })
    );
    expect(resolveOfficialTrack({ trackId: 'track-1' })).toBeUndefined();

    stop();
  });

  it('skips stale player.init when sessionId, loadGeneration, or non-null playId changed during open, but allows restore from null playId', async () => {
    const createStore = (player: Record<string, unknown>) => ({
      state: {
        player,
        data: { loginMode: null, user: null },
        settings: { cacheLimit: 0, automaticallyCacheSongs: false },
      },
    });

    // playId 从 null 恢复到 play-5 时仍应执行 init
    const restored = {
      loadGeneration: 1,
      playId: null as string | null,
      session: { sessionId: 's-1' },
      init: vi.fn(),
    };
    testDoubles.startPlaybackStorage.mockImplementationOnce(async () => {
      restored.playId = 'play-5';
      return vi.fn();
    });
    const stopRestored = await startPlayback(createStore(restored));
    expect(restored.init).toHaveBeenCalledWith(null, 'guest');
    stopRestored();

    // sessionId 变化时跳过 init
    const sessionMoved = {
      loadGeneration: 1,
      playId: null,
      session: { sessionId: 's-1' },
      init: vi.fn(),
    };
    testDoubles.startPlaybackStorage.mockImplementationOnce(async () => {
      sessionMoved.session.sessionId = 's-2';
      return vi.fn();
    });
    const stopSession = await startPlayback(createStore(sessionMoved));
    expect(sessionMoved.init).not.toHaveBeenCalled();
    stopSession();

    // 非空 playId 变化时跳过 init
    const playMoved = {
      loadGeneration: 1,
      playId: 'play-1',
      session: { sessionId: 's-1' },
      init: vi.fn(),
    };
    testDoubles.startPlaybackStorage.mockImplementationOnce(async () => {
      playMoved.playId = 'play-2';
      return vi.fn();
    });
    const stopPlay = await startPlayback(createStore(playMoved));
    expect(playMoved.init).not.toHaveBeenCalled();
    stopPlay();
  });

  it('打开档案时同账号凭据变化，使用最新凭据完成同步后才放行解析', async () => {
    testDoubles.syncAndroidAuthProfile.mockReturnValue(true);
    testDoubles.invoke.mockImplementationOnce(async () => {
      testDoubles.authRevision.value++;
      testDoubles.buildSessionCookie.mockReturnValue('MUSIC_U=latest');
      return { token: 'opening-token' };
    });
    const player = { loadGeneration: 1, init: vi.fn() };
    const stop = await startPlayback({
      state: {
        player,
        data: { loginMode: 'account', user: { userId: '99' } },
        settings: { cacheLimit: 0, automaticallyCacheSongs: false },
      },
    });
    expect(testDoubles.invoke).toHaveBeenCalledWith('playback_refresh', {
      token: 'opening-token',
      cookie: 'MUSIC_U=latest',
    });
    expect(testDoubles.syncAndroidAuthProfile.mock.calls).toEqual([
      ['account-99', 'MUSIC_U=latest'],
    ]);
    await resolveOfficialTrack({ trackId: 'track-1' });
    expect(testDoubles.invoke).toHaveBeenLastCalledWith('playback_resolve', {
      token: 'opening-token',
      trackId: 'track-1',
    });
    stop();
  });

  it('deduplicates concurrent playback_refresh and rejects stale storage writes after account handoff', async () => {
    let onScopeChange!: (
      next: [string, number],
      prev: [string, number]
    ) => unknown;
    testDoubles.watch
      .mockImplementationOnce(() => vi.fn())
      .mockImplementationOnce((_source, cb) => {
        onScopeChange = cb;
        return vi.fn();
      });
    testDoubles.syncAndroidAuthProfile.mockReturnValue(true);

    let finishFirstRefresh!: () => void;
    let finishCloseSave!: () => void;
    let firstInvoke!: (cmd: string, payload: unknown) => Promise<unknown>;
    const firstStop = vi.fn(() => {
      const saving = firstInvoke('playback_save', { revision: 1 });
      return saving;
    });
    testDoubles.startPlaybackStorage
      .mockImplementationOnce(async (_player, profile, invoke) => {
        firstInvoke = invoke;
        await invoke('playback_open', { scope: profile });
        return firstStop;
      })
      .mockImplementationOnce(async (_player, profile, invoke) => {
        await invoke('playback_open', { scope: profile });
        return vi.fn();
      });
    testDoubles.invoke.mockImplementation((cmd: string) => {
      if (cmd === 'playback_open') {
        return Promise.resolve({
          token: `tok-${testDoubles.invoke.mock.calls.length}`,
        });
      }
      if (cmd === 'playback_refresh' && !finishFirstRefresh) {
        return new Promise<void>(resolve => {
          finishFirstRefresh = resolve;
        });
      }
      if (cmd === 'playback_save') {
        return new Promise<boolean>(resolve => {
          finishCloseSave = () => resolve(true);
        });
      }
      return Promise.resolve(true);
    });

    const player = {
      loadGeneration: 1,
      playId: null,
      session: { sessionId: 's-1' },
      init: vi.fn(),
      resetAccount: vi.fn(),
    };
    const store = {
      state: {
        player,
        data: { loginMode: 'account', user: { userId: '1' } },
        settings: { cacheLimit: 0, automaticallyCacheSongs: false },
      },
    };
    const stop = await startPlayback(store);
    testDoubles.syncAndroidAuthProfile.mockClear();

    // 连续触发 3 次 authRevision 变更，合并为 1 次在途 + 1 次尾随刷新
    testDoubles.authRevision.value = 1;
    testDoubles.buildSessionCookie.mockReturnValue('MUSIC_U=v1');
    onScopeChange(['account-1', 1], ['account-1', 0]);
    testDoubles.authRevision.value = 2;
    testDoubles.buildSessionCookie.mockReturnValue('MUSIC_U=v2');
    onScopeChange(['account-1', 2], ['account-1', 1]);
    testDoubles.authRevision.value = 3;
    testDoubles.buildSessionCookie.mockReturnValue('MUSIC_U=v3');
    onScopeChange(['account-1', 3], ['account-1', 2]);
    expect(
      testDoubles.invoke.mock.calls.filter(([c]) => c === 'playback_refresh')
    ).toHaveLength(1);
    finishFirstRefresh();
    await new Promise(resolve => setTimeout(resolve, 0));
    expect(
      testDoubles.invoke.mock.calls.filter(([c]) => c === 'playback_refresh')
    ).toHaveLength(2);
    expect(testDoubles.syncAndroidAuthProfile).toHaveBeenCalledTimes(1);
    expect(testDoubles.syncAndroidAuthProfile).toHaveBeenCalledWith(
      'account-1',
      'MUSIC_U=v3'
    );

    // 切换账号：允许收尾 playback_save，拒绝 playback_claim_writer，收尾后拒绝迟到 playback_save
    store.state.data.user = { userId: '2' };
    const switching = onScopeChange(['account-2', 3], ['account-1', 3]);
    expect(firstStop).toHaveBeenCalledTimes(1);
    await expect(
      firstInvoke('playback_claim_writer', { token: 'tok-1' })
    ).rejects.toBe('STALE_SESSION');
    finishCloseSave();
    await switching;
    await expect(firstInvoke('playback_save', { revision: 2 })).rejects.toBe(
      'STALE_SESSION'
    );

    // stop 幂等
    stop();
    stop();
    expect(resolveOfficialTrack({ trackId: 'x' })).toBeUndefined();
  });
});
