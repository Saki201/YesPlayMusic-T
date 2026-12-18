import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { NativeTransition } from '@/playback/client/nativeTransition';
import { NativeAudioSlot } from '@/playback/native/nativeAudioSlot';

const settings = vi.hoisted(() => ({
  crossfadeSeconds: 3,
  enableGaplessPlayback: false,
}));
vi.mock('@/store', () => ({ default: { state: { settings } } }));

const slots: NativeAudioSlot[] = [];
const flush = () => vi.advanceTimersByTimeAsync(0);

async function setup() {
  let sequence = 0;
  let holdGain = false;
  const clocks = new Map<string, Record<string, unknown>>();
  const invoke = vi.fn(async (command: string, args: Record<string, any>) => {
    if (command === 'audio_prepare') {
      const slotId = 'native-' + ++sequence;
      clocks.set(slotId, { slotId, positionMs: 0, playing: false });
      return { slotId, durationMs: 120000 };
    }
    if (command === 'audio_set_gain' && holdGain)
      await new Promise(resolve => setTimeout(resolve, 100));
    if (command === 'audio_schedule_transition') {
      const clock = clocks.get(args.toSlotId)!;
      Object.assign(clock, {
        fromSlotId: args.fromSlotId,
        transitionStarted: false,
        transitionCompleted: false,
      });
      return { ...clock };
    }
    if (command === 'audio_read_clock' || command === 'audio_cancel_transition')
      return { ...clocks.get(args.slotId) };
  });
  const from = new NativeAudioSlot({ src: 'old.wav', invoke });
  const next = new NativeAudioSlot({ src: 'next.wav', invoke });
  slots.push(from, next);
  await flush();
  const fromJob = { slot: from };
  const job = { slot: next, plan: { entry: { entryId: 'e-2' } } };
  const player = {
    _slot: from,
    _currentPlayContext: fromJob,
    _preload: job as typeof job | null,
    _pendingPlan: null as typeof job | null,
    _outgoingSlot: null as typeof fromJob | null,
    _effectiveVolume: 0.6,
    playWhenReady: true,
    sessionPhase: 'active',
    sleepTimer: { mode: 'off' },
    rangeLoop: null,
    repeatMode: 'all',
    isPersonalFM: false,
    duration: 120,
    loading: false,
    _usable: vi.fn(() => true),
    _commit: vi.fn((selected: typeof job) => {
      player._outgoingSlot = fromJob;
      player._slot = selected.slot;
      player._currentPlayContext = selected;
      player._pendingPlan = null;
    }),
    _finishFade: vi.fn(() => {
      void player._outgoingSlot?.slot.dispose();
      player._outgoingSlot = null;
    }),
    _prepareTransition: vi.fn(),
    _onEnd: vi.fn(),
    _dispose: vi.fn((selected: typeof job) => void selected.slot.dispose()),
  };
  const coordinator = new NativeTransition(player);
  return {
    coordinator,
    from,
    next,
    job,
    fromJob,
    player,
    invoke,
    clock: clocks.get(next.slotId!)!,
    holdGain() {
      holdGain = true;
    },
  };
}

describe('Windows 原生后继预约', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    settings.enableGaplessPlayback = false;
  });
  afterEach(async () => {
    await Promise.all(slots.splice(0).map(slot => slot.dispose()));
    vi.useRealTimers();
  });

  it('手动切歌收到回收确认后，只清理旧槽的前端资源', async () => {
    const { from, next, invoke } = await setup();
    const oldId = from.slotId;
    const nextId = next.slotId;
    invoke.mockResolvedValueOnce({
      slotId: nextId, playing: true, positionMs: 0, retiredSlotId: oldId,
    });
    await next.play();
    expect(from.state()).toBe('unloaded');
    expect(from.slotId).toBeNull();
    expect(next.playing()).toBe(true);
    await from.dispose();
    expect(invoke).not.toHaveBeenCalledWith('audio_dispose', { slotId: oldId });
    await next.dispose();
    expect(invoke).toHaveBeenCalledWith('audio_dispose', { slotId: nextId });
  });

  it('未确认回收时保留旧槽并正常发送释放命令', async () => {
    const { from, next, invoke } = await setup();
    const oldId = from.slotId;
    invoke.mockResolvedValueOnce({ slotId: next.slotId, playing: true, positionMs: 0 });
    await next.play();
    expect(from.state()).toBe('loaded');
    await from.dispose();
    expect(invoke).toHaveBeenCalledWith('audio_dispose', { slotId: oldId });
  });

  it('就绪候选立即预约，开始只提交一次，完成后才回收旧槽', async () => {
    const { coordinator, player, job, from, next, invoke, clock } = await setup();
    coordinator.schedule(job);
    await flush();
    expect(invoke).toHaveBeenCalledWith('audio_schedule_transition', {
      fromSlotId: from.slotId,
      toSlotId: next.slotId,
      fadeMs: 3000,
    });
    expect(player._commit).not.toHaveBeenCalled();
    Object.assign(clock, { transitionStarted: true, positionMs: 70, playing: true });
    await next.reconcile();
    await next.reconcile();
    expect(player._commit).toHaveBeenCalledExactlyOnceWith(job);
    expect(from.state()).toBe('loaded');
    expect(player._prepareTransition).not.toHaveBeenCalled();
    Object.assign(clock, { transitionCompleted: true, positionMs: 3000 });
    await next.reconcile();
    expect(from.state()).toBe('unloaded');
    expect(player._finishFade).toHaveBeenCalledOnce();
    expect(player._prepareTransition).toHaveBeenCalledOnce();
  });

  it('旧结束先到时以目标时钟对账，不再次请求下一首', async () => {
    const { coordinator, player, job, fromJob, clock } = await setup();
    coordinator.schedule(job);
    await flush();
    Object.assign(clock, { transitionStarted: true, transitionCompleted: true });
    expect(coordinator.handleEnd(fromJob)).toBe(true);
    await flush();
    expect(player._commit).toHaveBeenCalledExactlyOnceWith(job);
    expect(player._onEnd).not.toHaveBeenCalled();
  });

  it('暂停或定位撤销预约后，迟到状态不能推进队列', async () => {
    const { coordinator, player, job, from, next, invoke, clock } = await setup();
    coordinator.schedule(job);
    await flush();
    await coordinator.cancel();
    expect(invoke).toHaveBeenCalledWith('audio_cancel_transition', {
      slotId: from.slotId,
    });
    Object.assign(clock, { transitionStarted: true, transitionCompleted: true });
    await next.reconcile();
    expect(player._commit).not.toHaveBeenCalled();
    expect(next.playing()).toBe(false);
  });

  it('等待定位时取消，迟到的定位确认不能重新预约', async () => {
    const { coordinator, from, job, invoke } = await setup();
    invoke.mockImplementationOnce(async () => {
      await new Promise(resolve => setTimeout(resolve, 100));
      return 1500;
    });
    const seeking = from.seekConfirmed(1500);
    coordinator.schedule(job);
    await flush();
    await coordinator.cancel();
    await vi.advanceTimersByTimeAsync(100);
    await seeking;
    expect(invoke.mock.calls.some(([name]) => name === 'audio_schedule_transition')).toBe(false);
    expect(coordinator.armedSlotId.value).toBeNull();
  });

  it('准备增益尚未确认时停止，不再发送预约', async () => {
    const { coordinator, job, invoke, holdGain } = await setup();
    holdGain();
    coordinator.schedule(job);
    await flush();
    await coordinator.cancel();
    await vi.advanceTimersByTimeAsync(100);
    expect(invoke.mock.calls.some(([command]) => command === 'audio_schedule_transition')).toBe(false);
  });

  it('队列版本变化使候选失效，原生迟到切换保留原输出并拒绝逻辑提交', async () => {
    const { coordinator, player, job, from, next, invoke, clock } = await setup();
    coordinator.schedule(job);
    await flush();
    player._usable.mockReturnValue(false);
    Object.assign(clock, { transitionStarted: true, playing: true });
    await next.reconcile();
    await flush();
    expect(player._commit).not.toHaveBeenCalled();
    expect(invoke).toHaveBeenCalledWith('audio_cancel_transition', { slotId: from.slotId });
    expect(next.playing()).toBe(false);
  });

  it('无原生后继事实时交还常规结束路径，取消仅执行一次', async () => {
    const { coordinator, player, job, fromJob, invoke } = await setup();
    coordinator.schedule(job);
    await flush();
    coordinator.handleEnd(fromJob);
    await flush();
    expect(player._onEnd).toHaveBeenCalledExactlyOnceWith(fromJob);
    expect(invoke.mock.calls.filter(([command]) => command === 'audio_cancel_transition')).toHaveLength(1);
  });
});
