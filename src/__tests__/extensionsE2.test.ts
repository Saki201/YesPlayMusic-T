import { beforeEach, describe, expect, it, vi } from 'vitest';
import { reactive } from 'vue';
import {
  buildStoredPluginZip,
  validatePluginArchive,
} from '@/extensions/contract';
import {
  buildPracticePluginZipBytes,
  PRACTICE_WORKER_SCRIPT,
} from '@/extensions/practicePlugin';
import { ExtensionManager } from '@/extensions/manager';
import { PlaybackQueue } from '@/playback/html/queue';
import { PlaybackSession } from '@/playback/client/session';
import { getLyric, peekLyricCache } from '@/api/track';
import { proposeNext } from '@/playback/client/nextPolicy';
import playbackQueue from '../../contracts/playback/playback-queue.json';

vi.mock('@/api/track', () => ({
  getLyric: vi.fn(),
  peekLyricCache: vi.fn(),
}));

function nativeResult(overrides = {}) {
  return {
    ok: true,
    effects: [],
    deniedEffects: [],
    viewState: {},
    policyDecision: null,
    logs: [],
    faults: 0,
    quarantined: false,
    ...overrides,
  };
}

async function createNativeFixture(dispatch, available = true, handlers = {}, extraPermissions = []) {
  const { store, player } = createMockPlayerStore();
  const pluginId = 'org.example.native-fixture';
  const permissions = [
    'ui.contribute',
    'playback.read',
    'policy.next',
    'playback.rangeLoop',
    ...extraPermissions,
  ];
  const pkg = {
    id: pluginId,
    version: '1.0.0',
    targets: ['windows', 'android'],
    publisher: 'QA Lab',
    generation: 1,
    enabled: true,
    entry: { worker: 'scripts/worker.js' },
    contributes: [
      { slot: 'policy.next' },
      { slot: 'theme.tokens', tokens: 'themes/t.json' },
    ],
    permissions,
    grantedPermissions: [...permissions],
    revokedPermissions: [],
  };
  const snapshot = {
    safeMode: false,
    scriptsEnabled: true,
    quarantined: [],
    selections: { desktop: { 'policy.next': pluginId }, mobile: {} },
    packages: [pkg],
  };
  const invoke = vi.fn(async (command, args) => {
    if (handlers[command]) return handlers[command](args, { pkg, snapshot });
    if (command === 'ext_runtime_stats')
      return { available, backend: 'quickjs' };
    if (command === 'ext_runtime_dispatch') return dispatch(args);
    if (command === 'ext_runtime_stop' || command === 'ext_mark_healthy')
      return;
    if (command === 'ext_set_enabled') {
      pkg.enabled = args.enabled;
      pkg.generation++;
    } else if (command === 'ext_update_permissions') {
      pkg.grantedPermissions = pkg.grantedPermissions.filter(
        p => !args.revoked.includes(p)
      );
      pkg.revokedPermissions = args.revoked;
      pkg.enabled = permissions.every(p => pkg.grantedPermissions.includes(p));
      pkg.generation++;
    } else if (command === 'ext_set_scripts_enabled') {
      snapshot.scriptsEnabled = args.enabled;
    } else if (command !== 'ext_get_state') {
      throw new Error('测试未提供命令 ' + command);
    }
    return JSON.parse(JSON.stringify(snapshot));
  });
  const manager = new ExtensionManager();
  await manager.init(store, { invoke });
  return { manager, player, invoke, pluginId, pkg, snapshot };
}

describe('E2 原生脚本 RPC 与生命周期（PL-03 / PL-04 / SEC-01）', () => {
  beforeEach(() => {
    vi.stubGlobal('localStorage', createMemoryStorage());
    vi.mocked(getLyric).mockReset();
    vi.mocked(peekLyricCache).mockReset();
  });

  it('按需合并万首队列分页与当前歌词，拒绝回调重入且保留最终视图', async () => {
    const queue = new PlaybackQueue();
    queue.replace(Array(10000).fill(42), 42);
    const dispatch = vi.fn(({ eventType }) => {
      if (eventType === 'data')
        return nativeResult({
          viewState: { ready: true },
          effects: [{ kind: 'queue.getPage' }, { kind: 'playback.clearRangeLoop' }],
        });
      return nativeResult({
        viewState: { ready: false },
        effects: [
          { kind: 'queue.getPage', payload: { offset: 9998, limit: 2 } },
          { kind: 'queue.getPage' },
          { kind: 'lyrics.getDocument', payload: { offset: 1, limit: 1 } },
        ],
      });
    });
    const { manager, player, pluginId } = await createNativeFixture(
      dispatch, true, {}, ['queue.read', 'lyrics.read']
    );
    player.currentTrack = { id: 42, path: 'private' };
    player.queueRevision = queue.revision;
    player.entries = queue.entries;
    player.session.getQueuePage = PlaybackSession.prototype.getQueuePage.bind({ player });
    vi.mocked(peekLyricCache).mockReturnValue({
      yrc: { lyric: '[1000,100](1000,100,0)甲\n[1500,250](1500,250,0)乙' },
      ytlrc: { lyric: '[00:01.50]B' },
    });
    const result = await manager.notifyPluginSnapshot(pluginId, player.session.getSnapshot());
    expect(dispatch).toHaveBeenCalledTimes(2);
    expect(dispatch.mock.calls[1][0]).toMatchObject({
      eventType: 'data',
      payload: {
        queuePage: {
          total: 10000,
          queueRevision: queue.revision,
          offset: 9998,
          entries: [
            { entryId: 'e-9999', trackId: 42 },
            { entryId: 'e-10000', trackId: 42 },
          ],
        },
        lyricsDocument: {
          documentRevision: expect.any(Number),
          offset: 1, total: 2,
          lines: [{
            startMs: 1500, endMs: 1750, content: '乙', translation: 'B',
            words: [{ startMs: 1500, endMs: 1750, text: '乙' }],
          }],
        },
      },
    });
    expect(dispatch.mock.calls[1][0].payload.lyricsDocument).not.toHaveProperty('trackKey');
    expect(getLyric).not.toHaveBeenCalled();
    expect(result.deniedEffects).toEqual([
      'DUPLICATE_READ: queue.getPage',
      'DATA_REENTRANT: queue.getPage',
      'DATA_REENTRANT: playback.clearRangeLoop',
    ]);
    expect(manager.getPluginViewState(pluginId)).toEqual({ ready: true });
    manager.dispose();
  });

  it('等待歌词期间队列发生变更时返回版本冲突', async () => {
    const dispatch = vi.fn(({ eventType }) => nativeResult({
      effects: eventType === 'action' ? [
        { kind: 'queue.getPage' }, { kind: 'lyrics.getDocument' },
      ] : [],
    }));
    const { manager, player, pluginId } = await createNativeFixture(
      dispatch, true, {}, ['queue.read', 'lyrics.read']
    );
    player.currentTrack = { id: 42 };
    player.queueRevision = 1;
    player.session.getQueuePage = PlaybackSession.prototype.getQueuePage.bind({ player });
    vi.mocked(getLyric).mockImplementation(async () => {
      player.queueRevision++;
      return { lrc: { lyric: '[00:01.00]甲' } };
    });
    await manager.dispatchPluginAction(pluginId, 'read');
    expect(dispatch.mock.calls[1][0].payload.queuePage).toEqual({
      error: 'QUEUE_CONFLICT', queueRevision: 2,
    });
    manager.dispose();
  });

  it('拒绝未授权和选曲期间的读取，普通快照无需额外 IPC', async () => {
    const dispatch = vi.fn(({ eventType }) => nativeResult({
      effects: eventType === 'snapshot' ? [] : [
        { kind: 'queue.getPage' }, { kind: 'lyrics.getDocument' },
      ],
    }));
    const { manager, player, pluginId } = await createNativeFixture(dispatch);
    await manager.notifyPluginSnapshot(pluginId, player.session.getSnapshot());
    const denied = await manager.dispatchPluginAction(pluginId, 'read');
    expect(denied.deniedEffects).toEqual([
      'PLUGIN_DENIED: queue.read', 'PLUGIN_DENIED: lyrics.read',
    ]);
    const policy = await manager._runtimeProxy.dispatch(pluginId, 'policy.next');
    expect(policy.deniedEffects).toEqual([
      'POLICY_REENTRANT: queue.getPage', 'POLICY_REENTRANT: lyrics.getDocument',
    ]);
    expect(dispatch).toHaveBeenCalledTimes(3);
    expect(peekLyricCache).not.toHaveBeenCalled();
    manager.dispose();
  });

  it.each(['切歌', '撤权', '新动作'])('%s后丢弃迟到歌词及视图', async reason => {
    const dispatch = vi.fn(({ payload }) => payload.command === 'read'
      ? nativeResult({ effects: [{ kind: 'lyrics.getDocument' }] })
      : nativeResult({ viewState: { latest: true } })
    );
    const { manager, player, pluginId } = await createNativeFixture(
      dispatch, true, {}, ['lyrics.read']
    );
    player.currentTrack = { id: 42 };
    let complete;
    vi.mocked(getLyric).mockImplementation(() => new Promise(resolve => {
      complete = resolve;
    }));
    const pending = manager.dispatchPluginAction(pluginId, 'read');
    await vi.waitFor(() => expect(getLyric).toHaveBeenCalledWith(42));
    if (reason === '撤权') await manager.updatePermissions(pluginId, [], ['lyrics.read']);
    if (reason === '切歌') player.simulateTrackSwitch('e-2', 'play-2');
    if (reason === '新动作') await manager.dispatchPluginAction(pluginId, 'new');
    complete({ lrc: { lyric: '[00:01.00]甲' } });
    expect(await pending).toMatchObject({ stale: true });
    expect(dispatch.mock.calls.map(([args]) => args.eventType)).not.toContain('data');
    expect(manager.getPluginViewState(pluginId)).toEqual(
      reason === '新动作' ? { latest: true } : {}
    );
    manager.dispose();
  });

  it('选曲过期且切歌时仍隔离故障实例并等待原生规则释放', async () => {
    let finish, cleared;
    const { manager, player, pluginId } = await createNativeFixture(
      () => new Promise(resolve => { finish = resolve; })
    );
    const clear = vi.spyOn(player, 'clearRangeLoop').mockReturnValueOnce({
      ok: true,
      completion: new Promise(resolve => { cleared = resolve; }),
    });
    const done = vi.fn();
    const policy = manager._runtimeProxy.dispatch(pluginId, 'policy.next', {}, {
      isCurrent: () => false,
    }).then(done);
    player.simulateTrackSwitch('e-2', 'play-2');
    finish(nativeResult({ ok: false, quarantined: true, faults: 3, error: 'SCRIPT_TIMEOUT' }));
    await vi.waitFor(() => expect(clear).toHaveBeenCalledWith(pluginId));
    expect(done).not.toHaveBeenCalled();
    expect(manager.getPlugin(pluginId).quarantined).toBe(true);
    cleared({ ok: true });
    await policy;
    expect(done).toHaveBeenCalledWith(expect.objectContaining({ quarantined: true }));
    manager.dispose();
  });

  it('练习插件实际打包的脚本与 QuickJS 测试共用源文件', async () => {
    const archive = await validatePluginArchive(buildPracticePluginZipBytes());
    expect(archive.scripts[archive.manifest.entry.worker]).toBe(
      PRACTICE_WORKER_SCRIPT
    );
  });

  it('同曲快照按会话版本去重，在途期间仅派发最新状态，禁止回写播放命令', async () => {
    let finish;
    const dispatch = vi
      .fn()
      .mockImplementationOnce(
        () =>
          new Promise(resolve => {
            finish = resolve;
          })
      )
      .mockImplementation(({ payload }) =>
        nativeResult({
          viewState: { volume: payload.volume },
          effects: [{ kind: 'playback.clearRangeLoop' }],
        })
      );
    const { manager, pluginId, player } = await createNativeFixture(dispatch);
    const publish = (revision, volume, sessionId = 'session-1') =>
      manager.notifyPluginSnapshot(pluginId, {
        ...player.session.getSnapshot(),
        sessionId,
        revision,
        volume,
        rangeLoopCapability: {
          supported: true,
          accuracy: 'native-clock',
          minIntervalMs: 1000,
        },
      });
    const commit = vi.spyOn(manager, 'setPluginViewState');
    const pending = publish(1, 0.1);
    await publish(1, 0.1);
    await publish(2, 0.2);
    await publish(3, 0.3);
    expect(dispatch).toHaveBeenCalledTimes(1);
    expect(dispatch.mock.calls[0][0].payload.rangeLoopCapability).toEqual({
      supported: true,
      accuracy: 'native-clock',
      minIntervalMs: 1000,
    });
    finish(nativeResult({ viewState: { volume: 0.1 } }));
    expect(await pending).toMatchObject({
      effects: [],
      deniedEffects: ['SNAPSHOT_REENTRANT: playback.clearRangeLoop'],
    });
    expect(commit).toHaveBeenCalledTimes(1);
    expect(manager.getPluginViewState(pluginId)).toEqual({ volume: 0.3 });
    await publish(3, 0.3);
    expect(dispatch).toHaveBeenCalledTimes(2);
    await publish(1, 0.4, 'session-2');
    expect(manager.getPluginViewState(pluginId)).toEqual({ volume: 0.4 });
    manager.dispose();
  });

  it('迟到的快照不能覆盖新动作，停用脚本丢弃积压的版本', async () => {
    let finish;
    const dispatch = vi.fn(({ eventType }) =>
      eventType === 'action'
        ? nativeResult({ viewState: { label: 'A' } })
        : new Promise(resolve => {
            finish = resolve;
          })
    );
    const { manager, player, pluginId } = await createNativeFixture(dispatch);
    const publish = revision =>
      manager.notifyPluginSnapshot(pluginId, {
        ...player.session.getSnapshot(),
        sessionId: 'session-1',
        revision,
      });
    const first = publish(1);
    await manager.dispatchPluginAction(pluginId, 'setA');
    finish(nativeResult({ viewState: { label: 'old' } }));
    await first;
    expect(manager.getPluginViewState(pluginId)).toEqual({ label: 'A' });
    const second = publish(2);
    await publish(3);
    await manager.setScriptsEnabled(false);
    finish(nativeResult({ viewState: { label: 'stale' } }));
    await second;
    expect(dispatch).toHaveBeenCalledTimes(3);
    expect(manager.getResourceStats().runtimes).toBe(0);
    expect(manager.getPluginViewState(pluginId)).toEqual({});
    manager.dispose();
  });

  it('Web 导入带同步死循环的脚本仍只提供声明式界面，调用返回 UNSUPPORTED', async () => {
    const { store, player } = createMockPlayerStore();
    const manager = new ExtensionManager();
    await manager.init(store, { invoke: null });
    const bytes = buildCustomScriptPlugin({ script: 'while (true) {}' });
    await manager.installPackage({
      bytes,
      grantedPermissions: ['ui.contribute', 'playback.read'],
    });
    await manager.setEnabled('org.example.script-test', true);
    await manager.selectSlot(
      'desktop',
      'theme.tokens',
      'org.example.script-test'
    );
    expect(manager.state.runtimeCapabilities.available).toBe(false);
    expect(manager.getSlotCandidates('desktop', 'policy.next')).toEqual([]);
    expect(manager.resolveSlot('desktop', 'policy.next')).toMatchObject({
      mode: 'builtin',
      reason: 'unsupported',
    });
    expect(manager.resolveSlot('desktop', 'theme.tokens').mode).toBe('plugin');
    expect(manager.canDispatchScript('org.example.script-test')).toBe(false);
    expect(
      await manager.dispatchPluginAction('org.example.script-test', 'go')
    ).toMatchObject({
      ok: false,
      error: 'UNSUPPORTED',
      effects: [],
    });
    await expect(manager.setScriptsEnabled(true)).rejects.toThrow(
      'UNSUPPORTED'
    );
    expect(player.getNextPolicyResolver()).toBeNull();
    expect(manager.getResourceStats().runtimes).toBe(0);
    manager.dispose();
  });

  it('替换最后一个脚本槽才释放原生实例，重新选择等待旧实例停止', async () => {
    let finishStop;
    const stopped = new Promise<void>(resolve => {
      finishStop = resolve;
    });
    const { manager, pluginId, invoke, player } = await createNativeFixture(
      () =>
        nativeResult({
          effects: [
            {
              kind: 'playback.setRangeLoop',
              payload: {
                expectedEntryId: 'e-1',
                expectedPlayId: 'play-1',
                startMs: 1000,
                endMs: 5000,
              },
            },
          ],
        }),
      true,
      {
        ext_select_slot: (args, { pkg, snapshot }) => {
          pkg.permissions = ['ui.player.replace', 'playback.read', 'playback.rangeLoop', 'policy.next'];
          pkg.grantedPermissions = pkg.permissions;
          pkg.contributes = [
            { slot: 'policy.next' },
            { slot: 'player.page', view: 'views/page.json' },
          ];
          pkg.views = { 'views/page.json': { type: 'Stack' } };
          snapshot.selections.desktop[args.slot] = args.pluginId;
          return JSON.parse(JSON.stringify(snapshot));
        },
        ext_runtime_stop: () => stopped,
      }
    );
    await manager.selectSlot('desktop', 'player.page', pluginId);
    await manager.dispatchPluginAction(pluginId, 'setB');
    await manager.selectSlot('desktop', 'player.page', 'builtin');
    expect(manager.getResourceStats().runtimes).toBe(1);
    expect(player.rangeLoop.ownerId).toBe(pluginId);
    const reset = manager.selectSlot('desktop', 'policy.next', 'builtin');
    const reselect = manager.selectSlot('desktop', 'player.page', pluginId);
    await vi.waitFor(() =>
      expect(invoke).toHaveBeenCalledWith('ext_runtime_stop', { pluginId })
    );
    expect(manager.getResourceStats().runtimes).toBe(0);
    expect(player.rangeLoop).toBeNull();
    expect(manager.hasCustomPlayerPage()).toBe(false);
    finishStop();
    await Promise.all([reset, reselect]);
    expect(manager.hasCustomPlayerPage()).toBe(true);
    manager.dispose();
  });

  it('原生能力未提供时禁止派发脚本和安装选曲回调', async () => {
    const { manager, invoke, player, pluginId } = await createNativeFixture(
      () => {
        throw new Error('不可触达的脚本执行器');
      },
      false
    );
    expect(manager.canDispatchScript(pluginId)).toBe(false);
    expect((await manager.dispatchPluginAction(pluginId, 'go')).error).toBe(
      'UNSUPPORTED'
    );
    expect(
      invoke.mock.calls.some(([cmd]) => cmd === 'ext_runtime_dispatch')
    ).toBe(false);
    expect(player.getNextPolicyResolver()).toBeNull();
    manager.dispose();
  });

  it('原生结果仍接受前端权限检查与策略递归检查', async () => {
    const { manager, player, pluginId } = await createNativeFixture(() =>
      nativeResult({
        effects: [
          { kind: 'playback.setPlaying', payload: { playing: false } },
          { kind: 'playback.next', payload: {} },
        ],
      })
    );
    const result = await manager._runtimeProxy.dispatch(
      pluginId,
      'policy.next'
    );
    expect(result.effects).toEqual([]);
    expect(result.deniedEffects).toEqual([
      'PLUGIN_DENIED: playback.control',
      'POLICY_REENTRANT: playback.next',
    ]);
    expect(player._commands).toEqual([]);
    manager.dispose();
  });

  it('禁用并重新启用后迟到结果不能提交视图或区间循环，脚本总开关清理全部实例', async () => {
    let finish;
    const { manager, player, pluginId } = await createNativeFixture(
      () =>
        new Promise(resolve => {
          finish = resolve;
        })
    );
    const pending = manager.dispatchPluginAction(pluginId, 'late');
    await manager.setEnabled(pluginId, false);
    await manager.setEnabled(pluginId, true);
    finish(
      nativeResult({
        viewState: { stale: true },
        effects: [
          {
            kind: 'playback.setRangeLoop',
            payload: {
              expectedEntryId: 'e-1',
              expectedPlayId: 'play-1',
              startMs: 5000,
              endMs: 25000,
            },
          },
        ],
      })
    );
    expect(await pending).toMatchObject({ ok: false, stale: true });
    expect(player.rangeLoop).toBeNull();
    expect(manager.getPluginViewState(pluginId)).toEqual({});
    await manager.setScriptsEnabled(false);
    expect(manager.getResourceStats().runtimes).toBe(0);
    expect((await manager.dispatchPluginAction(pluginId, 'go')).error).toBe(
      'SCRIPTS_DISABLED'
    );
    manager.dispose();
  });

  it('更新插件时释放旧运行实例，成功或失败后旧回执均不能提交', async () => {
    for (const shouldFail of [false, true]) {
      let finishDispatch;
      const { manager, invoke, pluginId, pkg, snapshot } =
        await createNativeFixture(
          () =>
            new Promise(resolve => {
              finishDispatch = resolve;
            }),
          true,
          {
            ext_install_package: async (args) => {
              expect(args.pluginId).toBe(pluginId);
              if (shouldFail) throw new Error('MIGRATION_FAILED');
              pkg.version = '2.0.0';
              pkg.generation++;
              return JSON.parse(JSON.stringify(snapshot));
            },
          }
        );

      const pending = manager.dispatchPluginAction(pluginId, 'late-update');
      expect(manager.getResourceStats().runtimes).toBe(1);

      const update = manager.installPackage({
        path: 'fixture.ypmplugin',
        pluginId,
        grantedPermissions: [],
      });
      expect(manager.getPlugin(pluginId).enabled).toBe(false);
      expect(manager.getResourceStats().runtimes).toBe(0);
      await update.then(
        () => expect(shouldFail).toBe(false),
        () => expect(shouldFail).toBe(true)
      );

      finishDispatch(
        nativeResult({
          viewState: { fromOldVersion: true },
          effects: [
            {
              kind: 'playback.setRangeLoop',
              payload: {
                expectedEntryId: 'e-1',
                expectedPlayId: 'play-1',
                startMs: 5000,
                endMs: 25000,
              },
            },
          ],
        })
      );
      expect(await pending).toMatchObject({ ok: false, stale: true });
      expect(manager.getPluginViewState(pluginId)).toEqual({});
      expect(manager.getResourceStats().runtimes).toBe(0);
      if (shouldFail) {
        expect(manager.getPlugin(pluginId)).toMatchObject({
          version: '1.0.0',
          enabled: true,
        });
      } else {
        expect(manager.getPlugin(pluginId)).toMatchObject({
          version: '2.0.0',
          enabled: true,
        });
      }
      expect(invoke.mock.calls.some(([command]) => command === 'ext_install_package')).toBe(true);
      manager.dispose();
    }
  });

  it('真实队列的重复条目标识经过 RPC 保持一致，兼容旧序号并在撤权后解除策略', async () => {
    const { manager, player, pluginId } = await createNativeFixture(
      ({ payload }) =>
        nativeResult({
          policyDecision: {
            selectedEntryId: payload.reason === 'legacy' ? 3 : 'e-3',
            reason: 'second-copy',
          },
        })
    );
    const queue = new PlaybackQueue();
    const first = queue.replace(
      playbackQueue.queue.entries.map(([, trackId]) => trackId),
      'local:a'
    );
    queue.commit({ entry: first }, null);
    const request = {
      planId: 1,
      queueRevision: queue.revision,
      currentEntryId: queue.anchor.entryId,
      candidates: queue.order.filter(entry => entry !== first),
      reason: 'auto',
      deadlineMs: Date.now() + 120,
    };
    const resolver = player.getNextPolicyResolver();
    expect((await resolver(request)).selectedEntryId).toBe('e-3');
    expect(
      (await resolver({ ...request, reason: 'legacy' })).selectedEntryId
    ).toBe('e-3');
    await manager.updatePermissions(pluginId, [], ['policy.next']);
    expect(player.getNextPolicyResolver()).toBeNull();
    expect(await resolver(request)).toBeNull();
    manager.dispose();
  });

  it('区间生效前撤权，等待播放端清除后再提交权限并丢弃旧视图', async () => {
    const { manager, player, pluginId, invoke } = await createNativeFixture(
      () =>
        nativeResult({
          viewState: { active: true },
          effects: [{ kind: 'playback.setRangeLoop' }],
        })
    );
    let finishSet, finishClear, started;
    const applying = new Promise((resolve) => {
      started = resolve;
    });
    vi.spyOn(player, 'setRangeLoop').mockImplementation(() => {
      started();
      return {
        ok: true,
        completion: new Promise((resolve) => {
          finishSet = resolve;
        }),
      };
    });
    const clear = vi.spyOn(player, 'clearRangeLoop').mockReturnValueOnce({
      ok: true,
      completion: new Promise((resolve) => {
        finishClear = resolve;
      }),
    });
    const action = manager.dispatchPluginAction(pluginId, 'loop');
    await applying;
    expect(manager.getPluginViewState(pluginId)).toEqual({});
    const revoke = manager.updatePermissions(
      pluginId,
      [],
      ['playback.rangeLoop']
    );
    expect(clear).toHaveBeenCalledWith(pluginId);
    finishSet({ ok: true });
    expect(await action).toMatchObject({ stale: true, effects: [] });
    expect(invoke).not.toHaveBeenCalledWith(
      'ext_update_permissions',
      expect.anything()
    );
    finishClear({ ok: true, cleared: true });
    await revoke;
    expect(manager.getPlugin(pluginId).revokedPermissions).toContain(
      'playback.rangeLoop'
    );
    expect(manager.getPluginViewState(pluginId)).toEqual({});
    expect(manager.getResourceStats().runtimes).toBe(0);
    manager.dispose();
  });

  it('宿主收到原生区间规则后在 50 轮禁用中回收，故障隔离同样清理资源', async () => {
    let fail = false;
    const { manager, player, pluginId } = await createNativeFixture(() =>
      fail
        ? nativeResult({
            ok: false,
            quarantined: true,
            faults: 3,
            error: 'SCRIPT_TIMEOUT',
          })
        : nativeResult({
            effects: [
              {
                kind: 'playback.setRangeLoop',
                payload: {
                  expectedEntryId: 'e-1',
                  expectedPlayId: 'play-1',
                  startMs: 5000,
                  endMs: 25000,
                },
              },
            ],
          })
    );
    for (let i = 0; i < 50; i++) {
      await manager.dispatchPluginAction(pluginId, 'loop');
      expect(player.rangeLoop.ownerId).toBe(pluginId);
      await manager.setEnabled(pluginId, false);
      expect(player.rangeLoop).toBeNull();
      expect(manager.getResourceStats().runtimes).toBe(0);
      await manager.setEnabled(pluginId, true);
    }
    await manager.dispatchPluginAction(pluginId, 'loop');
    fail = true;
    expect(
      (await manager.dispatchPluginAction(pluginId, 'fault')).quarantined
    ).toBe(true);
    expect(manager.getPlugin(pluginId).quarantined).toBe(true);
    expect(player.rangeLoop).toBeNull();
    expect(manager.getResourceStats().runtimes).toBe(0);
    manager.dispose();
  });

  it('万首队列向策略提供 64 个候选，超时后拦截迟到提交并回收计时器', async () => {
    vi.useFakeTimers();
    try {
      const queue = new PlaybackQueue();
      const current = queue.replace(
        Array.from({ length: 10000 }, (_, i) => i + 1),
        9999
      );
      queue.commit({ entry: current }, null);
      const job = { entry: queue.plan().entry };
      const resolver = vi.fn(() => new Promise(() => {}));
      const result = proposeNext(job, resolver, queue.order, {
        planId: 1,
        currentEntryId: current.entryId,
        queueRevision: queue.revision,
        reason: 'manual',
      });
      const [{ candidates }, currentPlan] = resolver.mock.calls[0];
      expect(candidates).toHaveLength(64);
      expect(candidates[0]).toBe(job.entry);
      await vi.advanceTimersByTimeAsync(120);
      expect(await result).toBeNull();
      expect(currentPlan()).toBe(false);
      expect(vi.getTimerCount()).toBe(0);
    } finally {
      vi.useRealTimers();
    }
  });
});
vi.mock('@/utils/auth', () => ({
  isLoggedIn: () => false,
}));

vi.mock('@/utils/mobile', () => ({
  mobileState: { isMobile: false },
}));

function createMemoryStorage() {
  const map = new Map();
  return {
    get length() {
      return map.size;
    },
    key(i) {
      return Array.from(map.keys())[i] ?? null;
    },
    getItem(k) {
      return map.has(k) ? map.get(k) : null;
    },
    setItem(k, v) {
      map.set(k, String(v));
    },
    removeItem(k) {
      map.delete(k);
    },
    clear() {
      map.clear();
    },
  };
}

function createMockPlayerStore() {
  let rangeLoop = null;
  let positionMs = 15000;
  let playing = true;
  let currentEntryId = 'e-1';
  let playId = 'play-1';
  let durationMs = 240000;
  let activeBackend = 'html';
  let nextPolicyResolver = null;
  const commands = [];

  const player = {
    get rangeLoop() {
      return rangeLoop;
    },
    get currentEntryId() {
      return currentEntryId;
    },
    get playId() {
      return playId;
    },
    get duration() {
      return durationMs / 1000;
    },
    get activeBackend() {
      return activeBackend;
    },
    seek(pos) {
      if (pos !== undefined) positionMs = Math.round(pos * 1000);
      return positionMs / 1000;
    },
    setNextPolicyResolver(fn) {
      nextPolicyResolver = fn;
    },
    getNextPolicyResolver() {
      return nextPolicyResolver;
    },
    setRangeLoop(opts) {
      if (
        opts.expectedEntryId !== currentEntryId ||
        opts.expectedPlayId !== playId
      ) {
        return { ok: false, error: 'STALE_SNAPSHOT' };
      }
      if (
        opts.startMs < 0 ||
        opts.endMs > durationMs ||
        opts.endMs - opts.startMs < 1000
      ) {
        return { ok: false, error: 'INVALID_ARGUMENT' };
      }
      rangeLoop = Object.freeze({
        ownerId: opts.ownerId,
        ownerGeneration: opts.ownerGeneration,
        entryId: currentEntryId,
        playId,
        startMs: opts.startMs,
        endMs: opts.endMs,
        accuracy: activeBackend === 'native' ? 'native-clock' : 'approx-html',
      });
      return { ok: true, rangeLoop };
    },
    clearRangeLoop(ownerId = null) {
      if (!rangeLoop) return { ok: true, cleared: false };
      if (ownerId && rangeLoop.ownerId !== ownerId) {
        return { ok: false, error: 'NOT_OWNER' };
      }
      rangeLoop = null;
      return { ok: true, cleared: true };
    },
    simulateTrackSwitch(nextEntry, nextPlayId) {
      currentEntryId = nextEntry;
      playId = nextPlayId;
      positionMs = 0;
      rangeLoop = null;
    },
    simulateStop() {
      playing = false;
      rangeLoop = null;
    },
    simulateBackendSwitch(target) {
      activeBackend = target;
      if (rangeLoop) {
        rangeLoop = Object.freeze({
          ...rangeLoop,
          accuracy: target === 'native' ? 'native-clock' : 'approx-html',
        });
      }
    },
    session: {
      getSnapshot() {
        return {
          currentEntryId,
          playId,
          playing,
          playWhenReady: playing,
          positionMs,
          durationMs,
          volume: 0.8,
          muted: false,
          repeatMode: 'off',
          shuffle: false,
          activeBackend,
          rangeLoop,
        };
      },
      send(type, payload) {
        commands.push({ type, payload });
        if (type === 'seekTo') positionMs = payload.positionMs;
        if (type === 'setPlaying') playing = Boolean(payload.playing);
        return { status: 'completed' };
      },
    },
    _commands: commands,
  };

  const store = {
    state: reactive({
      data: {
        loginMode: 'guest',
        user: {},
      },
      player,
    }),
  };

  return { store, player };
}

function buildCustomScriptPlugin({
  id = 'org.example.script-test',
  name = '脚本测试',
  permissions = ['ui.contribute', 'playback.read'],
  contributes = [
    { slot: 'theme.tokens', scope: 'global', tokens: 'themes/t.json' },
  ],
  script = '__ypmRegister({ onAction: function () {} });',
}) {
  return buildStoredPluginZip({
    'manifest.json': {
      manifestVersion: 1,
      id,
      name,
      version: '1.0.0',
      publisher: 'QA Lab',
      sdk: { min: 1, max: 1 },
      targets: ['windows', 'android', 'web'],
      entry: { worker: 'scripts/worker.js' },
      contributes,
      permissions,
    },
    'scripts/worker.js': script,
    'themes/t.json': { '--ypm-plugin-radius': '12px' },
  });
}
