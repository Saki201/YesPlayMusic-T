// 插件脚本权限代理。仅通过原生 QuickJS 沙箱执行脚本。
//
// 职责：
// 1. 每次调用前与异步结果提交前均二次核验实例世代、档案、安全模式、脚本总开关与授权集合；
// 2. 拦截越权调用（PLUGIN_DENIED）、超频调用（RATE_LIMITED）、策略递归 next（POLICY_REENTRANT）；
// 3. 连续故障达到上限（3 次）自动停用隔离插件并即时回收其注册的区间循环等后台规则；
// 4. 宿主完全不感知任何具体插件 ID，纯按声明权限与能力契约调度。

import { entryIdFromSerial, validEntryId } from '@/playback/contract';
import { SCRIPT_SLOTS } from '@/extensions/contract';

const POLICY_TIMEOUT_MS = 120;
const DEFAULT_TIMEOUT_MS = 250;

const READ_PERMISSIONS = Object.freeze({
  'queue.getPage': 'queue.read',
  'lyrics.getDocument': 'lyrics.read',
});

const EFFECT_PERMISSIONS = Object.freeze({
  'playback.setRangeLoop': 'playback.rangeLoop',
  'playback.clearRangeLoop': 'playback.rangeLoop',
  'playback.seekTo': 'playback.seek',
  'playback.setPlaying': 'playback.control',
  'playback.next': 'playback.control',
  'playback.previous': 'playback.control',
  'playback.setVolume': 'playback.control',
});

function staleInstance() {
  return {
    ok: false,
    effects: [],
    deniedEffects: [],
    stale: true,
    error: 'STALE_INSTANCE',
  };
}

export class ExtensionRuntimeProxy {
  constructor(manager) {
    this._manager = manager;
    this._instances = new Map();
  }

  getActiveRuntimeCount() {
    return this._instances.size;
  }

  hasPermission(pkg, perm) {
    if (!pkg) return false;
    const granted = pkg.grantedPermissions || [];
    const revoked = pkg.revokedPermissions || [];
    return granted.includes(perm) && !revoked.includes(perm);
  }

  canDispatch(pluginId) {
    const st = this._manager.state;
    if (
      !st.ready ||
      !st.runtimeCapabilities.available ||
      st.safeMode ||
      !st.scriptsEnabled
    )
      return false;
    const pkg = this._manager.getPlugin(pluginId);
    if (!pkg || !pkg.enabled || pkg.quarantined) return false;
    if (!this._manager._supportsTarget(pkg, this._manager.currentPlatform))
      return false;
    return Boolean(pkg.entry?.worker);
  }

  _sanitizeSnapshot(pkg, rawSnap) {
    if (!this.hasPermission(pkg, 'playback.read')) {
      return {};
    }
    const snap =
      rawSnap ||
      this._manager._store?.state?.player?.session?.getSnapshot?.() ||
      {};
    return {
      queueRevision: snap.queueRevision ?? 0,
      currentEntryId: snap.currentEntryId ?? null,
      playId: snap.playId ?? null,
      playing: Boolean(snap.playing),
      playWhenReady: Boolean(snap.playWhenReady),
      positionMs: Math.max(0, Math.round(Number(snap.positionMs) || 0)),
      durationMs: Math.max(0, Math.round(Number(snap.durationMs) || 0)),
      volume: Number.isFinite(snap.volume) ? snap.volume : 1,
      muted: Boolean(snap.muted),
      repeatMode: snap.repeatMode || 'off',
      shuffle: Boolean(snap.shuffle),
      reversed: Boolean(snap.reversed),
      activeBackend: snap.activeBackend || 'html',
      rangeLoopCapability: this.hasPermission(pkg, 'playback.rangeLoop')
        ? snap.rangeLoopCapability
        : undefined,
      rangeLoop: snap.rangeLoop
        ? {
            ownerId: snap.rangeLoop.ownerId,
            entryId: snap.rangeLoop.entryId,
            playId: snap.rangeLoop.playId,
            startMs: snap.rangeLoop.startMs,
            endMs: snap.rangeLoop.endMs,
            accuracy: snap.rangeLoop.accuracy,
          }
        : null,
    };
  }

  _instance(pluginId) {
    let inst = this._instances.get(pluginId);
    if (!inst) {
      inst = { sequence: 0, appliedSequence: 0 };
      this._instances.set(pluginId, inst);
    }
    return inst;
  }

  async dispatch(pluginId, eventType, payload = {}, options = {}) {
    if (!this._manager.state.runtimeCapabilities.available)
      return {
        ok: false,
        effects: [],
        deniedEffects: [],
        error: 'UNSUPPORTED',
      };
    if (!this.canDispatch(pluginId)) {
      return {
        ok: false,
        effects: [],
        deniedEffects: [],
        error: this._manager.state.safeMode
          ? 'SAFE_MODE_ACTIVE'
          : !this._manager.state.scriptsEnabled
            ? 'SCRIPTS_DISABLED'
            : 'PLUGIN_DISABLED',
      };
    }
    const pkg = this._manager.getPlugin(pluginId);
    const launchGen = pkg.generation;
    const launchProfile = this._manager.state.profile;
    const inst = this._instance(pluginId);
    const sequence = ++inst.sequence;
    const player = this._manager._store?.state?.player;
    const sessionId = player?.session?.sessionId;
    const playId = player?.playId;
    const ownsInstance = () =>
      this._instances.get(pluginId) === inst &&
      this._manager.state.profile === launchProfile &&
      this._manager.getPlugin(pluginId)?.generation === launchGen;
    const isCurrent = () =>
      ownsInstance() &&
      player?.session?.sessionId === sessionId &&
      player?.playId === playId &&
      (!options.isCurrent || options.isCurrent());
    const timeoutMs =
      options.timeoutMs ??
      (eventType === 'policy.next' ? POLICY_TIMEOUT_MS : DEFAULT_TIMEOUT_MS);

    const invoke = async (type, data) => {
      let response;
      try {
        response = await this._manager._invoke('ext_runtime_dispatch', {
          profile: launchProfile,
          pluginId,
          generation: launchGen,
          eventType: type,
          payload: data,
          timeoutMs,
        });
      } catch (err) {
        response = {
          ok: false,
          effects: [],
          deniedEffects: [],
          viewState: this._manager.getPluginViewState(pluginId),
          policyDecision: null,
          logs: [],
          faults: 1,
          quarantined: false,
          error: String(err?.message || err),
        };
      }
      // 播放意图过期不影响同一实例的故障隔离和原生规则回收。
      if (response.quarantined && ownsInstance()) {
        this._recordDiagnostics(pluginId, response, response.deniedEffects);
        await this._manager.quarantinePlugin(
          pluginId,
          response.error || 'RUNTIME_FAULT'
        );
        return response;
      }
      return isCurrent() ? response : staleInstance();
    };
    let result = await invoke(eventType, payload);
    if (result.stale || result.quarantined) return result;

    const latestPkg = this._manager.getPlugin(pluginId);
    const appliedEffects = [];
    const deniedEffects = [...(result?.deniedEffects || [])];
    let reads;
    if (result?.ok && Array.isArray(result.effects)) {
      for (const eff of result.effects) {
        const read = READ_PERMISSIONS[eff.kind];
        if (eventType === 'snapshot' && !read) {
          deniedEffects.push(`SNAPSHOT_REENTRANT: ${eff.kind}`);
          continue;
        }
        if (
          eventType === 'policy.next' &&
          (read ||
            eff.kind === 'playback.next' ||
            eff.kind === 'playback.previous')
        ) {
          deniedEffects.push(`POLICY_REENTRANT: ${eff.kind}`);
          continue;
        }
        const reqPerm = read || EFFECT_PERMISSIONS[eff.kind];
        if (!reqPerm || !this.hasPermission(latestPkg, reqPerm)) {
          deniedEffects.push(`PLUGIN_DENIED: ${reqPerm || eff.kind}`);
          continue;
        }
        if (read) {
          reads ??= new Map();
          if (reads.has(eff.kind))
            deniedEffects.push(`DUPLICATE_READ: ${eff.kind}`);
          else reads.set(eff.kind, eff);
          continue;
        }
        let applied = this._applyEffect(latestPkg, eff);
        if (applied.completion) {
          applied = await applied.completion;
          if (!isCurrent()) return staleInstance();
        }
        if (applied.ok) appliedEffects.push(eff);
        else deniedEffects.push(applied.error || 'EFFECT_REJECTED');
      }
    }

    if (reads) {
      const currentRead = () => sequence === inst.sequence && isCurrent();
      if (!currentRead()) return staleInstance();
      const data = await this._readData(player, reads, currentRead);
      if (!data || !currentRead()) return staleInstance();
      const currentPkg = this._manager.getPlugin(pluginId);
      for (const kind of reads.keys()) {
        if (!this.hasPermission(currentPkg, READ_PERMISSIONS[kind]))
          return staleInstance();
      }
      const reply = await invoke('data', data);
      if (reply.stale || reply.quarantined) return reply;
      deniedEffects.push(...reply.deniedEffects);
      for (const eff of reply.effects)
        deniedEffects.push(`DATA_REENTRANT: ${eff.kind}`);
      if (reply.ok) appliedEffects.push(...reads.values());
      result = { ...reply, logs: [...result.logs, ...reply.logs] };
    }

    if (
      result?.ok &&
      result.viewState &&
      sequence > inst.appliedSequence &&
      !(eventType === 'snapshot' && inst.pendingSnapshot)
    ) {
      inst.appliedSequence = sequence;
      this._manager.setPluginViewState(pluginId, result.viewState);
    }
    this._recordDiagnostics(pluginId, result, deniedEffects);
    return {
      ...result,
      effects: appliedEffects,
      deniedEffects,
    };
  }

  async _readData(player, reads, isCurrent) {
    const data = {};
    const queue = reads.get('queue.getPage');
    const queueRevision =
      queue?.payload?.queueRevision ?? player?.queueRevision;
    const lyrics = reads.get('lyrics.getDocument');
    if (lyrics) {
      const track = player?.currentTrack;
      const currentTrack = () =>
        isCurrent() && player?.currentTrack?.id === track?.id;
      try {
        const { getLyricsPage } = await import('@/playback/client/lyrics');
        if (!currentTrack()) return null;
        data.lyricsDocument = await getLyricsPage(
          track,
          lyrics.payload || {},
          currentTrack
        );
      } catch {
        data.lyricsDocument = { error: 'LYRICS_UNAVAILABLE' };
      }
      if (!currentTrack()) return null;
    }
    // 先等歌词，再按请求的版本取队列，避免等待期间旧条目混入回包。
    if (queue) {
      const options = queue.payload || {};
      data.queuePage = player?.session.getQueuePage({
        queueRevision,
        offset: options.offset,
        limit: options.limit,
        upNext: options.upNext === true,
      }) ?? { error: 'PLAYER_UNAVAILABLE' };
    }
    return data;
  }

  _recordDiagnostics(pluginId, result, deniedEffects) {
    const prevDiag = this._manager.state.runtimeDiagnostics[pluginId] || {
      faults: 0,
      deniedCount: 0,
      lastError: null,
      logs: [],
    };
    this._manager.state.runtimeDiagnostics[pluginId] = {
      faults: result?.faults ?? (result?.ok ? 0 : prevDiag.faults + 1),
      deniedCount: prevDiag.deniedCount + deniedEffects.length,
      lastError: result?.error || deniedEffects[0] || null,
      logs: Array.isArray(result?.logs) ? result.logs : prevDiag.logs,
    };
  }

  _applyEffect(pkg, eff) {
    const player = this._manager._store?.state?.player;
    if (!player) return { ok: false, error: 'PLAYER_UNAVAILABLE' };
    const p = eff.payload || {};
    switch (eff.kind) {
      case 'playback.setRangeLoop':
        return player.setRangeLoop({
          ownerId: pkg.id,
          ownerGeneration: pkg.generation,
          expectedEntryId: p.expectedEntryId,
          expectedPlayId: p.expectedPlayId,
          startMs: p.startMs,
          endMs: p.endMs,
        });
      case 'playback.clearRangeLoop':
        return player.clearRangeLoop(pkg.id);
      case 'playback.seekTo': {
        const ms = Math.round(Number(p.positionMs));
        if (!Number.isFinite(ms) || ms < 0) {
          return { ok: false, error: 'INVALID_ARGUMENT' };
        }
        const res = player.session.send('seekTo', { positionMs: ms });
        return { ok: res?.status !== 'failed', error: res?.error };
      }
      case 'playback.setPlaying': {
        const res = player.session.send('setPlaying', {
          playing: Boolean(p.playing),
        });
        return { ok: res?.status !== 'failed', error: res?.error };
      }
      case 'playback.next': {
        const res = player.session.send('next');
        return { ok: res?.status !== 'failed', error: res?.error };
      }
      case 'playback.previous': {
        const res = player.session.send('previous');
        return { ok: res?.status !== 'failed', error: res?.error };
      }
      case 'playback.setVolume': {
        const vol = Number(p.volume);
        if (!Number.isFinite(vol))
          return { ok: false, error: 'INVALID_ARGUMENT' };
        const res = player.session.send('setVolume', {
          volume: Math.max(0, Math.min(1, vol)),
        });
        return { ok: res?.status !== 'failed', error: res?.error };
      }
      default:
        return { ok: false, error: 'UNKNOWN_EFFECT' };
    }
  }

  async dispatchAction(pluginId, command, rawSnapshot = null) {
    const pkg = this._manager.getPlugin(pluginId);
    if (!pkg) return { ok: false, error: 'PLUGIN_NOT_FOUND' };
    return this.dispatch(pluginId, 'action', {
      command: String(command || ''),
      snapshot: this._sanitizeSnapshot(pkg, rawSnapshot),
    });
  }

  async notifySnapshot(pluginId, rawSnapshot) {
    const pkg = this._manager.getPlugin(pluginId);
    if (
      !this.hasPermission(pkg, 'playback.read') ||
      !this.canDispatch(pluginId)
    )
      return null;
    const snapshot =
      rawSnapshot ?? this._manager._store.state.player.session.getSnapshot();
    const inst = this._instance(pluginId);
    // 页面和底栏共用实例。只保留一个在途请求和最新的待发版本。
    if (
      inst.sessionId === snapshot.sessionId &&
      inst.revision >= snapshot.revision
    )
      return;
    inst.sessionId = snapshot.sessionId;
    inst.revision = snapshot.revision;
    inst.pendingSnapshot = snapshot;
    if (inst.sendingSnapshot) return;
    inst.sendingSnapshot = true;
    let result;
    try {
      while (inst.pendingSnapshot && this._instances.get(pluginId) === inst) {
        const next = inst.pendingSnapshot;
        inst.pendingSnapshot = null;
        result = await this.dispatch(
          pluginId,
          'snapshot',
          this._sanitizeSnapshot(pkg, next)
        );
      }
      return result;
    } finally {
      inst.sendingSnapshot = false;
    }
  }

  nextPolicyKey() {
    if (
      !this._manager.state.ready ||
      !this._manager.state.runtimeCapabilities.available ||
      !this._manager.state.scriptsEnabled
    )
      return null;
    const slot = this._manager.resolveSlot(
      this._manager.currentPlatform,
      'policy.next'
    );
    if (
      !slot.plugin?.entry?.worker ||
      !this.hasPermission(slot.plugin, 'policy.next')
    )
      return null;
    return this._manager.state.profile + ':' + slot.instanceKey;
  }

  async proposeNext(request, isCurrent) {
    const policy = this.nextPolicyKey();
    if (!policy) return null;
    const selectedId = this._manager.getSelectedPluginId(
      this._manager.currentPlatform,
      'policy.next'
    );
    const remaining = Math.min(
      POLICY_TIMEOUT_MS,
      Math.max(
        20,
        (request.deadlineMs || Date.now() + POLICY_TIMEOUT_MS) - Date.now()
      )
    );
    const res = await this.dispatch(selectedId, 'policy.next', request, {
      timeoutMs: remaining,
      isCurrent: () =>
        this.nextPolicyKey() === policy && (!isCurrent || isCurrent()),
    });
    if (!res?.ok || !res.policyDecision) return null;
    const { selectedEntryId, reason } = res.policyDecision;
    // 兼容早期脚本返回的数字序号，队列成员身份由播放协调器最终确认。
    if (validEntryId(selectedEntryId)) return res.policyDecision;
    const id = entryIdFromSerial(selectedEntryId);
    return id ? { selectedEntryId: id, reason } : null;
  }

  stopUnused() {
    if (!this._instances.size) return;
    const platform = this._manager.currentPlatform;
    const selected = SCRIPT_SLOTS.map(
      slot => this._manager.resolveSlot(platform, slot).plugin?.id
    );
    const stops = [];
    for (const id of this._instances.keys()) {
      if (!selected.includes(id)) stops.push(this.stopPlugin(id));
    }
    if (stops.length) return Promise.all(stops);
  }

  stopPlugin(pluginId, { notifyNative = true } = {}) {
    const inst = this._instances.get(pluginId);
    if (inst) {
      this._instances.delete(pluginId);
    }
    this._manager.clearPluginViewState(pluginId);
    const player = this._manager._store?.state?.player;
    const cleared = player?.clearRangeLoop?.(pluginId);
    if (inst && notifyNative && this._manager._invoke)
      return Promise.all([
        cleared?.completion,
        this._manager._invoke('ext_runtime_stop', { pluginId }),
      ]);
    return cleared?.completion;
  }

  stopAll(notifyNative = true) {
    if (!this._instances.size) return;
    const stops = [];
    for (const pluginId of this._instances.keys()) {
      const stopped = this.stopPlugin(pluginId, { notifyNative: false });
      if (stopped) stops.push(stopped);
    }
    if (notifyNative && this._manager._invoke)
      stops.push(this._manager._invoke('ext_runtime_stop', { pluginId: null }));
    if (stops.length) return Promise.all(stops);
  }
}
