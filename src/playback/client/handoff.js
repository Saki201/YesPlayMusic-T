// ARCHITECTURE.md 第 6.4 节 & PB-06 事务型后端交接协调器
//
// 不变量：
// 1. 任一时刻仅有一个后端拥有输出权（activeBackend + ownerToken）；
// 2. 交接期间冻结常规队列写入（SWITCH_IN_PROGRESS），但 pause/stop/mute/authRevoked/deviceLost
//    立即写入交接意图并作用于当前输出者，stop/authRevoked 取消接管；
// 3. 候选后端静默预备，旧后端确认释放并静默后才授予输出权；
// 4. 接管失败最多自动回切一次，中断重启按持久化交接日志恢复安全暂停状态。

const JOURNAL_KEY = 'ypm.playback.handoff.v1';

// 每一阶段拥有独立期限。取消时唤醒正在等桥接回执的事务，清理仍需独立确认。
function waitForStage(operation, intent) {
  let timer;
  const interrupted = new Promise((_, reject) => {
    timer = setTimeout(() => reject(new Error('HANDOFF_TIMEOUT')), 10000);
    if (intent) {
      intent.onCancel = () => reject(new Error(intent.cancelReason));
      if (intent.cancelled) intent.onCancel();
    }
  });
  return Promise.race([operation, interrupted]).finally(() => {
    clearTimeout(timer);
    if (intent) intent.onCancel = null;
  });
}

function readJournal() {
  try {
    const raw = localStorage.getItem(JOURNAL_KEY);
    return raw ? JSON.parse(raw) : null;
  } catch {
    return null;
  }
}

function writeJournal(record) {
  try {
    if (!record) localStorage.removeItem(JOURNAL_KEY);
    else localStorage.setItem(JOURNAL_KEY, JSON.stringify(record));
  } catch {
    /* 存储不可用时仍保留内存事务状态 */
  }
}

export class BackendHandoffCoordinator {
  constructor(initialBackend = 'html') {
    this.activeBackend = initialBackend;
    this.phase = 'active'; // 'active' | 'switching' | 'recovering'
    this.ownerToken = 1;
    this._intent = null;
    this._autoFallbackCount = 0;
  }

  get isSwitching() {
    return this.phase !== 'active';
  }

  /** 启动时恢复未完成的交接日志，作废旧令牌并返回最后可信进度（安全暂停）。 */
  recoverInterruptedHandoff(scope, trackId) {
    const journal = readJournal();
    if (!journal) return null;
    writeJournal(null);
    if (scope && (scope !== journal.scope || trackId !== journal.trackId))
      return null;
    this.ownerToken += 1;
    this.phase = 'active';
    if (journal.stage !== 'committed') {
      this.activeBackend = journal.from || 'html';
      return {
        recoveredFromInterruption: true,
        backend: this.activeBackend,
        positionMs: Math.max(0, Number(journal.positionMs) || 0),
        playWhenReady: false,
        entryId: journal.entryId || null,
        playId: journal.playId || null,
        lastScrobbled: journal.lastScrobbled || null,
      };
    }
    return null;
  }

  cancel(reason) {
    const intent = this._intent;
    if (!intent || intent.cancelled) return;
    intent.playWhenReady = false;
    intent.cancelled = true;
    intent.cancelReason = reason;
    this.ownerToken++;
    intent.onChange?.();
    intent.onCancel?.();
  }

  recordControlIntent(kind, payload = {}) {
    const intent = this._intent;
    if (!intent || intent.cancelled) return false;
    switch (kind) {
      case 'pause':
      case 'deviceLost':
        intent.playWhenReady = false;
        break;
      case 'play':
        intent.playWhenReady = true;
        break;
      case 'stop':
      case 'authRevoked':
        this.cancel(kind === 'stop' ? 'CANCELLED' : 'AUTH_REQUIRED');
        return true;
      case 'mute':
      case 'unmute':
        intent.muted = kind === 'mute';
        if (Number.isFinite(payload.volume)) intent.volume = payload.volume;
        break;
      default:
        return false;
    }
    intent.onChange?.();
    return true;
  }

  async switchBackend({
    targetBackend,
    checkpoint,
    adapters,
    isAutoFallback = false,
  }) {
    const activeBackend = this.activeBackend;
    const fail = (error, details) => ({
      ok: false,
      error,
      activeBackend,
      ...details,
    });
    if (this.isSwitching) return fail('SWITCH_IN_PROGRESS');
    if (targetBackend === activeBackend)
      return { ok: true, activeBackend, noop: true };
    if (isAutoFallback && this._autoFallbackCount)
      return fail('HANDOFF_FAILED', { fallbackExhausted: true });
    const old = adapters[activeBackend];
    const next = adapters[targetBackend];
    if (!old || !next) return fail('UNSUPPORTED');

    this.phase = 'switching';
    const intent = {
      playWhenReady: Boolean(checkpoint.playWhenReady),
      muted: Boolean(checkpoint.muted),
      volume: checkpoint.volume ?? 1,
      cancelled: false,
    };
    this._intent = intent;
    const identity = {
      playId: checkpoint.playId ?? null,
      lastScrobbled: checkpoint.lastScrobbled ?? null,
    };
    let positionMs = checkpoint.positionMs ?? 0;
    const journal = stage =>
      writeJournal({
        ...identity,
        from: activeBackend,
        to: targetBackend,
        entryId: checkpoint.entryId,
        trackId: checkpoint.trackId,
        scope: checkpoint.scope,
        positionMs,
        stage,
      });
    const checkCancelled = () => {
      if (intent.cancelled) throw new Error(intent.cancelReason);
    };
    let released = false;
    let releasing = false;
    try {
      journal('preparing');
      const prepared = await waitForStage(
        next.prepare({ ...checkpoint, intent }),
        intent
      );
      checkCancelled();
      journal('releasing');
      releasing = true;
      const result = await waitForStage(old.release(), intent);
      if (result?.silent !== true) throw new Error('HANDOFF_FAILED');
      released = true;
      if (Number.isFinite(result.positionMs)) positionMs = result.positionMs;
      checkCancelled();
      const token = ++this.ownerToken;
      journal('taking_over');
      const output = await waitForStage(
        next.takeover(token, {
          ...checkpoint,
          ...intent,
          prepared,
          positionMs,
          intent,
        }),
        intent
      );
      checkCancelled();
      this.activeBackend = targetBackend;
      this._autoFallbackCount = isAutoFallback ? 1 : 0;
      journal('committed');
      return {
        ok: true,
        activeBackend: targetBackend,
        ownerToken: token,
        positionMs: output?.positionMs ?? positionMs,
        playing: Boolean(output?.playing),
        playWhenReady: intent.playWhenReady,
        muted: intent.muted,
        ...identity,
      };
    } catch (error) {
      this.ownerToken++;
      let disposed = true;
      try {
        await waitForStage(next.dispose());
      } catch {
        disposed = false;
      }
      if (intent.cancelled)
        return fail(intent.cancelReason, { cancelled: true });
      if (!released) {
        if (releasing)
          return fail('HANDOFF_FAILED', { reason: 'old-backend-not-silent' });
        return fail(error?.code || error?.message || 'HANDOFF_FAILED', {
          retained: true,
        });
      }
      this.phase = 'recovering';
      intent.playWhenReady = false;
      let recovered = false;
      if (disposed && old.rebuild && !this._autoFallbackCount) {
        this._autoFallbackCount++;
        try {
          await waitForStage(
            old.rebuild({ ...checkpoint, ...intent, positionMs, intent }),
            intent
          );
          recovered = !intent.cancelled;
        } catch {
          this.ownerToken++;
          await waitForStage(old.dispose()).catch(() => {});
        }
      }
      if (intent.cancelled)
        return fail(intent.cancelReason, { cancelled: true });
      return fail(error?.message || 'HANDOFF_FAILED', {
        recovered,
        positionMs,
        playWhenReady: recovered && intent.playWhenReady,
        ...identity,
      });
    } finally {
      writeJournal(null);
      this.phase = 'active';
      this._intent = null;
    }
  }
}
