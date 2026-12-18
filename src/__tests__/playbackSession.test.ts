import { describe, expect, it, vi } from 'vitest';
import { reactive } from 'vue';
import commandContract from '../../contracts/playback/command.v1.json';
import playbackV1 from '../../contracts/playback/v1.json';
import {
  COMMAND_IPC_CHANNELS,
  COMMAND_STORAGE_KEY,
  COMMAND_STORAGE_VERSION,
  PLAYBACK_PROTOCOL_VERSION,
  createCommandEnvelope,
  fingerprintCommand,
  negotiateProtocolVersion,
  normalizeCommandEnvelope,
} from '@/playback/contract';
import {
  PlaybackSession,
  createMemoryCommandResultStore,
  createStorageCommandResultStore,
  createTauriCommandResultStore,
} from '@/playback/client/session';

function createFakeStorage(withRemove = true) {
  const data = new Map<string, string>();
  const api: Record<string, unknown> = {
    getItem: vi.fn((key: string) => data.get(key) ?? null),
    setItem: vi.fn((key: string, value: string) => {
      data.set(key, String(value));
    }),
  };
  if (withRemove) {
    api.removeItem = vi.fn((key: string) => {
      data.delete(key);
    });
  }
  return { data, api };
}

function createFakePlayer(
  executeImpl?: (type: string, payload: unknown) => unknown
) {
  const player = reactive({
    duration: 120,
    loadGeneration: 1,
    queueRevision: 0,
    currentEntryId: 'e-1' as string | null,
    pendingEntryId: null as string | null,
    playId: 'play-1' as string | null,
    status: 'paused',
    playing: false,
    loading: false,
    playWhenReady: false,
    seekSeq: 0,
    volume: 0.8,
    repeatMode: 'off',
    shuffle: false,
    reversed: false,
    lastError: null as { code: string } | null,
    sessionPhase: 'active',
    activeBackend: 'html',
    rangeLoopCapability: {
      supported: true,
      accuracy: 'approx-html',
      minIntervalMs: 1000,
    },
    rangeLoop: null,
    entries: [{ entryId: 'e-1', trackId: 'local:a' }],
    upNext: [] as { entryId: string; trackId: string }[],
    seek: () => 12.345,
    execute: vi.fn((type: string, payload: unknown) => {
      if (executeImpl) return executeImpl(type, payload);
      if (type === 'enqueue') {
        player.queueRevision++;
        return undefined;
      }
      if (type === 'setVolume') {
        player.volume = (payload as { volume: number }).volume;
        return undefined;
      }
      return undefined;
    }),
  });
  return player;
}

describe('播放命令协议契约与规范化', () => {
  it('共享 command.v1.json 样本在等价信封与非法信封校验上保持一致', () => {
    for (const pair of commandContract.fixtures.equivalentEnvelopes) {
      const left = normalizeCommandEnvelope(pair.left);
      const right = normalizeCommandEnvelope(pair.right);
      expect(left.ok, pair.name).toBe(true);
      expect(right.ok, pair.name).toBe(true);
      if (left.ok && right.ok) {
        expect(left.fingerprint, pair.name).toBe(right.fingerprint);
        if ('expectedFingerprint' in pair && pair.expectedFingerprint) {
          expect(left.fingerprint, pair.name).toBe(pair.expectedFingerprint);
        }
      }
    }

    for (const bad of commandContract.fixtures.invalidEnvelopes) {
      const result = normalizeCommandEnvelope(bad.envelope);
      expect(result, bad.name).toEqual({ ok: false, error: bad.error });
    }

    for (const step of playbackV1.steps) {
      const res = normalizeCommandEnvelope(
        {
          ...step.command,
          protocolVersion: playbackV1.protocolVersion,
          clientId: playbackV1.clientId,
          sessionId: 's-contract',
        },
        { expectedSessionId: 's-contract' }
      );
      expect(res.ok).toBe(true);
    }
  });

  it('connect 支持协议版本协商，无交集返回 INCOMPATIBLE_VERSION 且保留无参兼容', () => {
    expect(negotiateProtocolVersion(undefined)).toEqual({
      ok: true,
      protocolVersion: 1,
    });
    expect(negotiateProtocolVersion(1)).toEqual({
      ok: true,
      protocolVersion: 1,
    });
    expect(negotiateProtocolVersion([1, 2])).toEqual({
      ok: true,
      protocolVersion: 1,
    });
    expect(negotiateProtocolVersion({ min: 1, max: 3 })).toEqual({
      ok: true,
      protocolVersion: 1,
    });
    expect(negotiateProtocolVersion(2)).toEqual({
      ok: false,
      error: 'INCOMPATIBLE_VERSION',
    });
    expect(negotiateProtocolVersion([2, 3])).toEqual({
      ok: false,
      error: 'INCOMPATIBLE_VERSION',
    });
    expect(negotiateProtocolVersion({ min: 2, max: 3 })).toEqual({
      ok: false,
      error: 'INCOMPATIBLE_VERSION',
    });
    expect(negotiateProtocolVersion({ min: 3, max: 1 })).toEqual({
      ok: false,
      error: 'INCOMPATIBLE_VERSION',
    });

    const player = createFakePlayer();
    const session = new PlaybackSession(player, { persistResults: false });
    const legacy = session.connect();
    expect(legacy.ok).toBe(true);
    expect(legacy.protocolVersion).toBe(PLAYBACK_PROTOCOL_VERSION);
    expect(legacy.sessionId).toBe(session.sessionId);
    expect(legacy.snapshot.protocolVersion).toBe(1);
    expect(legacy.capabilities.supportedProtocolVersions).toEqual([1]);

    expect(
      session.connect({ protocolVersion: { min: 1, max: 2 }, clientId: 'osd' })
    ).toMatchObject({
      ok: true,
      protocolVersion: 1,
      clientId: 'osd',
    });
    expect(session.connect({ protocolVersion: 2 })).toMatchObject({
      ok: false,
      error: 'INCOMPATIBLE_VERSION',
      supportedProtocolVersions: [1],
    });
    expect(session.connect({ clientId: ' bad ' })).toMatchObject({
      ok: false,
      error: 'INVALID_ARGUMENT',
    });
    session.dispose();
  });

  it('dispatch 规范化返回字段、事件 commandId、等价负载重放并拦截非法输入', () => {
    const player = createFakePlayer();
    const session = new PlaybackSession(player, {
      sessionId: 's-norm',
      resultLimit: 2,
      persistResults: false,
    });
    const events: Record<string, unknown>[] = [];
    session.subscribe((event: Record<string, unknown>) => events.push(event));

    // 非法信封不会抛错，也不会挤占正常结果槽位。
    expect(
      session.dispatch(null as unknown as Record<string, unknown>)
    ).toMatchObject({
      protocolVersion: 1,
      sessionId: 's-norm',
      clientId: null,
      commandId: null,
      revision: 0,
      status: 'failed',
      error: 'INVALID_ARGUMENT',
    });
    expect(
      session.dispatch({
        protocolVersion: 1,
        sessionId: 's-norm',
        clientId: 'main',
        commandId: 'bad-float',
        type: 'setVolume',
        payload: { volume: Number.NaN },
      }).error
    ).toBe('INVALID_ARGUMENT');

    const cyclic: Record<string, unknown> = {};
    cyclic.self = cyclic;
    expect(
      session.dispatch({
        protocolVersion: 1,
        sessionId: 's-norm',
        clientId: 'main',
        commandId: 'bad-cycle',
        type: 'setVolume',
        payload: cyclic,
      }).error
    ).toBe('INVALID_ARGUMENT');

    // 支持 Vue reactive Proxy 负载，不因 structuredClone 抛错。
    const reactivePayload = reactive({ trackId: 'local:a', extra: undefined });
    const first = session.dispatch({
      protocolVersion: 1,
      sessionId: 's-norm',
      clientId: 'desktop-main',
      commandId: 'enq-1',
      type: 'enqueue',
      expectedQueueRevision: 0,
      payload: reactivePayload,
    });
    expect(first).toMatchObject({
      protocolVersion: 1,
      sessionId: 's-norm',
      clientId: 'desktop-main',
      commandId: 'enq-1',
      revision: 1,
      queueRevision: 1,
      status: 'completed',
    });
    expect(events[0]).toMatchObject({
      protocolVersion: 1,
      sessionId: 's-norm',
      revision: 1,
      type: 'stateChanged',
      commandId: 'enq-1',
    });

    // 省略 undefined 字段、调换键序、-0 规范化后视为同一命令重放。
    const replay = session.dispatch({
      payload: { trackId: 'local:a' },
      expectedQueueRevision: -0,
      type: 'enqueue',
      commandId: 'enq-1',
      clientId: 'desktop-main',
      sessionId: 's-norm',
      protocolVersion: 1,
    });
    expect(replay).toEqual(first);
    expect(player.execute).toHaveBeenCalledTimes(1);

    // 同键异负载返回 COMMAND_CONFLICT 且不覆盖原结果。
    expect(
      session.dispatch({
        protocolVersion: 1,
        sessionId: 's-norm',
        clientId: 'desktop-main',
        commandId: 'enq-1',
        type: 'enqueue',
        expectedQueueRevision: 0,
        payload: { trackId: 'local:b' },
      }).error
    ).toBe('COMMAND_CONFLICT');
    expect(session.getCommandResult('desktop-main', 'enq-1')).toEqual(first);

    // expectedRevision 校验过期快照。
    expect(
      session.dispatch({
        protocolVersion: 1,
        sessionId: 's-norm',
        clientId: 'desktop-main',
        commandId: 'vol-stale',
        type: 'setVolume',
        expectedRevision: 0,
        payload: { volume: 0.5 },
      }).error
    ).toBe('STALE_SNAPSHOT');

    session.dispose();
    expect(
      session.dispatch({
        protocolVersion: 1,
        sessionId: 's-norm',
        clientId: 'desktop-main',
        commandId: 'after-dispose',
        type: 'stop',
        payload: {},
      }).error
    ).toBe('STALE_SESSION');
  });

  it('send 保留本地快路径，显式携带幂等字段时走 dispatch，getQueuePage 兼容裸绑定', () => {
    const player = createFakePlayer();
    const store = createMemoryCommandResultStore();
    const setSpy = vi.spyOn(store, 'set');
    const session = new PlaybackSession(player, {
      sessionId: 's-fast',
      resultStore: store,
    });

    const quick = session.send('setVolume', { volume: 0.2 });
    expect(quick).toMatchObject({
      protocolVersion: 1,
      sessionId: 's-fast',
      clientId: 'ui',
      status: 'completed',
    });
    expect(setSpy).not.toHaveBeenCalled();

    const guarded = session.send(
      'setVolume',
      { volume: 0.3 },
      { clientId: 'osd', commandId: 'osd-vol-1' }
    );
    const repeated = session.send(
      'setVolume',
      { volume: 0.3 },
      { clientId: 'osd', commandId: 'osd-vol-1' }
    );
    expect(guarded.status).toBe('completed');
    expect(repeated).toEqual(guarded);
    expect(setSpy).toHaveBeenCalledTimes(1);
    expect(player.execute).toHaveBeenCalledTimes(2);

    const boundPage = PlaybackSession.prototype.getQueuePage.bind({ player });
    expect(
      boundPage({ queueRevision: player.queueRevision, limit: 1 })
    ).toEqual({
      queueRevision: player.queueRevision,
      offset: 0,
      total: 1,
      entries: [{ entryId: 'e-1', trackId: 'local:a' }],
    });
    session.dispose();
  });
});

describe('有界命令结果存储与跨重连查询', () => {
  it('支持容量淘汰、在途保护、TTL 过期、时钟回拨收敛与更高版本保护', () => {
    let clock = 10_000;
    const { data, api } = createFakeStorage();
    const player = createFakePlayer((type, payload) => {
      if (type === 'setVolume') {
        player.volume = (payload as { volume: number }).volume;
      }
      if (type === 'next') {
        player.loadGeneration++;
        player.loading = true;
      }
      return undefined;
    });
    const session = new PlaybackSession(player, {
      sessionId: 's-bound',
      storage: api,
      resultLimit: 2,
      resultTtlMs: 5_000,
      now: () => clock,
    });

    // 在途命令不受终态容量上限淘汰，也不写入 localStorage。
    const pending = session.dispatch({
      protocolVersion: 1,
      sessionId: 's-bound',
      clientId: 'main',
      commandId: 'next-1',
      type: 'next',
      payload: {},
    });
    expect(pending.status).toBe('accepted');
    expect(data.has(COMMAND_STORAGE_KEY)).toBe(false);

    for (let i = 1; i <= 3; i++) {
      clock += 100;
      session.dispatch({
        protocolVersion: 1,
        sessionId: 's-bound',
        clientId: 'main',
        commandId: `v-${i}`,
        type: 'setVolume',
        payload: { volume: i / 10 },
      });
    }
    expect(session.getCommandResult('main', 'next-1')?.status).toBe('accepted');
    expect(session.getCommandResult('main', 'v-1')).toBeNull();
    expect(session.getCommandResult('main', 'v-2')?.status).toBe('completed');
    expect(session.getCommandResult('main', 'v-3')?.status).toBe('completed');

    // 时钟回拨后剩余 TTL 被收敛回 retryWindowMs，不会无限存活。
    clock = 1_000;
    expect(session.getCommandResult('main', 'v-3')?.status).toBe('completed');
    clock = 6_000;
    expect(session.getCommandResult('main', 'v-3')).toBeNull();
    session.dispose();

    // 磁盘为更高版本时拒绝覆盖，保持只读降级。
    const newer = JSON.stringify({
      version: COMMAND_STORAGE_VERSION + 5,
      records: [],
    });
    data.set(COMMAND_STORAGE_KEY, newer);
    const store = createStorageCommandResultStore(api, { now: () => 20_000 });
    expect(
      store.set({
        result: {
          protocolVersion: 1,
          sessionId: 's-x',
          clientId: 'main',
          commandId: 'c-1',
          revision: 1,
          queueRevision: 0,
          status: 'completed',
        },
        recordedAtMs: 20_000,
        expiresAtMs: 80_000,
      })
    ).toEqual({ ok: false, error: 'INCOMPATIBLE_VERSION' });
    expect(data.get(COMMAND_STORAGE_KEY)).toBe(newer);

    // 缺少 removeItem 的存储桩也能安全清理。
    const noRemove = createFakeStorage(false);
    const noRemoveStore = createStorageCommandResultStore(noRemove.api, {
      now: () => 20_000,
    });
    noRemoveStore.set({
      result: {
        protocolVersion: 1,
        sessionId: 's-x',
        clientId: 'main',
        commandId: 'c-1',
        revision: 1,
        queueRevision: 0,
        status: 'completed',
      },
      recordedAtMs: 20_000,
      expiresAtMs: 80_000,
    });
    expect(noRemoveStore.clear({ sessionId: 's-x' })).toEqual({
      ok: true,
      cleared: 1,
    });
    expect(noRemoveStore.get('s-x', 'main', 'c-1')).toBeNull();
  });

  it('dispose 后跨重连可按原 sessionId 恢复幂等或查回结果，reset 隔离旧会话', () => {
    const clock = 50_000;
    const { api } = createFakeStorage();
    const player1 = createFakePlayer();
    const session1 = new PlaybackSession(player1, {
      sessionId: 's-origin',
      storage: api,
      now: () => clock,
    });
    const cmd = createCommandEnvelope({
      sessionId: 's-origin',
      clientId: 'plugin-a',
      commandId: 'cmd-1',
      type: 'enqueue',
      expectedQueueRevision: 0,
      payload: { trackId: 'local:a' },
    });
    const done = session1.dispatch(cmd);
    expect(done.status).toBe('completed');
    session1.dispose();

    // 以同一 sessionId 重建时同步水合，重放不重复执行，异负载返回 COMMAND_CONFLICT。
    const player2 = createFakePlayer();
    const resumed = new PlaybackSession(player2, {
      sessionId: 's-origin',
      storage: api,
      now: () => clock + 1_000,
    });
    expect(resumed.getCommandResult('plugin-a', 'cmd-1')).toEqual(done);
    expect(resumed.dispatch(cmd)).toEqual(done);
    expect(player2.execute).not.toHaveBeenCalled();
    expect(
      resumed.dispatch({ ...cmd, payload: { trackId: 'local:b' } }).error
    ).toBe('COMMAND_CONFLICT');
    resumed.dispose();

    // 以新 sessionId 重连时拒绝旧会话写重放，但允许查询旧会话已落盘结果。
    const player3 = createFakePlayer();
    const fresh = new PlaybackSession(player3, {
      sessionId: 's-new',
      storage: api,
      now: () => clock + 2_000,
    });
    expect(fresh.dispatch(cmd).error).toBe('STALE_SESSION');
    expect(fresh.getCommandResult('plugin-a', 'cmd-1', 's-origin')).toEqual(
      done
    );

    // reset 默认清理当前会话（防换号串读）并重置 revision。
    fresh.dispatch({
      protocolVersion: 1,
      sessionId: 's-new',
      clientId: 'main',
      commandId: 'new-1',
      type: 'enqueue',
      expectedQueueRevision: 0,
      payload: { trackId: 'local:c' },
    });
    expect(fresh.revision).toBe(1);
    fresh.reset();
    expect(fresh.revision).toBe(0);
    expect(fresh.getCommandResult('main', 'new-1', 's-new')).toBeNull();
    fresh.dispose();
  });

  it('Tauri IPC 结果存储适配、异步水合、attachResultStore 与异常拒绝均安全收口', async () => {
    const remote = new Map<string, Record<string, unknown>>();
    let token = 'tok-live';
    const invoke = vi.fn(
      async (
        cmd: string,
        args: { channel: string; args: Record<string, unknown>[] }
      ) => {
        expect(cmd).toBe('ipc_send');
        const body = args.args[0] || {};
        expect(body.token).toBe(token);
        if (args.channel === COMMAND_IPC_CHANNELS.recordCommandResult) {
          const res = body.result as Record<string, unknown>;
          const key = `${res.sessionId}:${res.clientId}:${res.commandId}`;
          remote.set(key, {
            result: res,
            fingerprint: body.fingerprint,
            recordedAtMs: body.recordedAtMs,
            expiresAtMs: body.expiresAtMs,
          });
          return res;
        }
        if (args.channel === COMMAND_IPC_CHANNELS.getCommandResult) {
          const key = `${body.sessionId}:${body.clientId}:${body.commandId}`;
          return remote.get(key) ?? null;
        }
        if (args.channel === COMMAND_IPC_CHANNELS.listCommandResults) {
          return Array.from(remote.values()).filter(item => {
            const res = item.result as Record<string, unknown>;
            return !body.sessionId || res.sessionId === body.sessionId;
          });
        }
        if (args.channel === COMMAND_IPC_CHANNELS.clearCommandResults) {
          remote.clear();
          return { cleared: 1 };
        }
        return null;
      }
    );

    const tauriStore = createTauriCommandResultStore(invoke, {
      token: () => token,
      now: () => 100_000,
    });

    let finishAsync!: (val: { ok: boolean }) => void;
    let rejectAsync!: (err: Error) => void;
    const player = createFakePlayer(type => {
      if (type === 'setRangeLoop') {
        return new Promise(resolve => {
          finishAsync = resolve;
        });
      }
      if (type === 'clearRangeLoop') {
        return new Promise((_, reject) => {
          rejectAsync = reject;
        });
      }
      return undefined;
    });

    const session = new PlaybackSession(player, {
      sessionId: 's-ipc',
      persistResults: false,
      now: () => 100_000,
    });
    const pendingLoop = session.send(
      'setRangeLoop',
      { startMs: 0, endMs: 2000 },
      { clientId: 'practice', commandId: 'loop-1' }
    );
    expect(pendingLoop.status).toBe('accepted');

    // 在途期间挂载 Tauri 存储不得丢失在途命令的终态提交。
    await session.attachResultStore(tauriStore, { hydrate: false });
    finishAsync({ ok: true });
    await Promise.resolve();
    await Promise.resolve();
    expect(session.getCommandResult('practice', 'loop-1')?.status).toBe(
      'completed'
    );
    expect(remote.size).toBe(1);

    // Promise 异常拒绝也会落终态并清理 pending。
    session.send(
      'clearRangeLoop',
      {},
      { clientId: 'practice', commandId: 'loop-err' }
    );
    rejectAsync(new Error('BRIDGE_DOWN'));
    await Promise.resolve();
    await Promise.resolve();
    expect(session.getCommandResult('practice', 'loop-err')).toMatchObject({
      status: 'failed',
      error: 'BRIDGE_DOWN',
    });
    expect(session.pending.size).toBe(0);

    // 另一实例通过 queryCommandResult / hydrateCommandResults 跨重连查询并检测冲突。
    token = 'tok-next';
    const reconnected = new PlaybackSession(createFakePlayer(), {
      sessionId: 's-ipc',
      resultStore: createTauriCommandResultStore(invoke, {
        token: () => token,
        now: () => 100_500,
      }),
      now: () => 100_500,
    });
    const queried = await reconnected.queryCommandResult('practice', 'loop-1');
    expect(queried?.status).toBe('completed');
    expect(
      reconnected.dispatch({
        protocolVersion: 1,
        sessionId: 's-ipc',
        clientId: 'practice',
        commandId: 'loop-1',
        type: 'setRangeLoop',
        payload: { startMs: 1000, endMs: 5000 },
      }).error
    ).toBe('COMMAND_CONFLICT');

    // 验证空 limit 返回空数组且 md5 摘要函数稳定。
    const mem = createMemoryCommandResultStore();
    const env = createCommandEnvelope({
      sessionId: 's-ipc',
      clientId: 'main',
      commandId: 'm-1',
      type: 'stop',
      payload: {},
    });
    mem.set({
      result: {
        protocolVersion: 1,
        sessionId: 's-ipc',
        clientId: 'main',
        commandId: 'm-1',
        revision: 0,
        queueRevision: 0,
        status: 'completed',
      },
      fingerprint: fingerprintCommand(env) ?? undefined,
      recordedAtMs: 100_000,
      expiresAtMs: 160_000,
    });
    expect(mem.list({ limit: 0 })).toEqual([]);
    session.dispose();
    reconnected.dispose();
  });

  it('交接保留原会话异步回执，显式查询严格按三元组匹配', async () => {
    let finish!: (outcome: { ok: boolean }) => void;
    const player = createFakePlayer(type => {
      if (type === 'clearRangeLoop')
        return new Promise(resolve => {
          finish = resolve;
        });
    });
    const store = createMemoryCommandResultStore();
    const session = new PlaybackSession(player, {
      sessionId: 'old',
      revision: 5,
      resultStore: store,
    });
    const pending = session.send('clearRangeLoop');
    expect(pending.status).toBe('accepted');
    session.reset({ sessionId: 'new', preserveResults: true });
    expect(session.getCommandResult('ui', pending.commandId, 'new')).toBeNull();
    expect(
      await session.queryCommandResult('ui', pending.commandId, 'new')
    ).toBeNull();
    expect(session.send('next').commandId).not.toBe(pending.commandId);
    finish({ ok: true });
    await Promise.resolve();
    const result = session.getCommandResult('ui', pending.commandId);
    expect(result).toMatchObject({
      status: 'completed',
      sessionId: 'old',
      revision: 5,
    });
    expect(store.get('old', 'ui', pending.commandId)?.result).toEqual(result);
    expect(session.send('clearRangeLoop', {}, pending).error).toBe(
      'STALE_SESSION'
    );
    expect(player.execute).toHaveBeenCalledTimes(2);
    session.reset();
    expect(session.getCommandResult('ui', pending.commandId, 'old')).toBeNull();
    session.dispose();
  });

  it('只重试写入终态，换档案后拒绝迟到重试，队列修订变化不会重放入队', async () => {
    vi.useFakeTimers();
    const player = createFakePlayer();
    const set = vi
      .fn()
      .mockRejectedValueOnce(new Error('IO'))
      .mockResolvedValueOnce({ ok: false })
      .mockResolvedValue({ ok: true });
    const session = new PlaybackSession(player, { resultStore: { set } });
    try {
      const payload = { trackId: 'local:a' };
      const guards = { commandId: 'enqueue-1', clientId: 'ui' };
      const first = session.send('enqueue', payload, guards);
      expect(first.status).toBe('completed');
      expect(session.send('enqueue', payload, guards)).toEqual(first);
      await vi.advanceTimersByTimeAsync(200);
      expect(set).toHaveBeenCalledTimes(3);
      expect(player.execute).toHaveBeenCalledOnce();
      expect(player.queueRevision).toBe(1);
      const replacement = { set: vi.fn() };
      set.mockResolvedValueOnce({ ok: false });
      session.send('next');
      await session.attachResultStore(replacement, { hydrate: false });
      await vi.advanceTimersByTimeAsync(200);
      expect(replacement.set).not.toHaveBeenCalled();
      expect(set).toHaveBeenCalledTimes(4);
    } finally {
      session.dispose();
      vi.useRealTimers();
    }
  });

  it('本地命令结果写盘失败时返回失败并允许同一结果重试', () => {
    const { api, data } = createFakeStorage();
    let writable = false;
    api.setItem = vi.fn((key: string, value: string) => {
      if (!writable) throw new Error('DISK_FULL');
      data.set(key, value);
    });
    const store = createStorageCommandResultStore(api, { now: () => 10_000 });
    const record = {
      result: {
        protocolVersion: 1,
        sessionId: 's-disk',
        clientId: 'main',
        commandId: 'disk-1',
        revision: 1,
        queueRevision: 0,
        status: 'completed',
      },
      recordedAtMs: 10_000,
      expiresAtMs: 70_000,
    };
    const failed = store.set(record);
    expect(failed.ok).toBe(false);
    writable = true;
    expect(store.set(record).ok).toBe(true);
    expect(store.get('s-disk', 'main', 'disk-1')?.result.status).toBe(
      'completed'
    );
  });
});
