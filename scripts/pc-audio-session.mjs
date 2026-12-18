// 仅由隔离的基准客户端加载，使用正式 Vuex、插件管理器、播放会话和原生 IPC。
import '@/utils/tauriBridge';
import store from '@/store';
import { extensionManager as manager } from '@/extensions/manager';
import { PRACTICE_MANIFEST as manifest } from '@/extensions/practicePlugin';
import { startPlatformProjection } from '@/playback/client/platform';
import { policy } from './pc-audio-policy.mjs';

const { mediaDir, reportUrl, pluginPath, probePath } = window.benchmark;
const { invoke } = window.__TAURI__.core;
const report = data =>
  fetch(reportUrl, { method: 'POST', body: JSON.stringify(data) });
const command = channel => invoke('ipc_send', { channel, args: [] });
const player = store.state.player;
const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));

async function waitFor(predicate, reason, timeout = 10000) {
  const deadline = Date.now() + timeout;
  while (!predicate()) {
    if (Date.now() > deadline) throw new Error(reason);
    await sleep(50);
  }
}

async function run() {
  const { tracks } = await invoke('scan_local_music', { dirs: [mediaDir] });
  if (tracks.length !== 2) throw new Error('双曲素材不完整');
  store.state.localMusic.tracks = tracks;
  store.state.settings.preloadNextTrack = true;
  store.state.settings.enableGaplessPlayback = true;
  await manager.init(store);
  await manager.setScriptsEnabled(true);
  const grants = [...manifest.permissions, ...manifest.optionalPermissions];
  await manager.installPackage({
    pluginId: manifest.id,
    path: pluginPath,
    grantedPermissions: grants,
  });
  await manager.setEnabled(manifest.id, true, grants);
  await manager.selectSlot('desktop', 'player.page', manifest.id);
  const switched = await player.switchAudioBackend('native');
  if (!switched.ok) throw new Error(switched.error);
  const stopProjection = startPlatformProjection(player);
  const resumed = [];
  const unlisten = await window.__TAURI__.event.listen(
    'native-audio-event',
    ({ payload }) => {
      if (payload.type === 'resumed') resumed.push(Date.now());
    }
  );
  try {
    await report({ phase: 'practice' });
    const ids = tracks.map(track => track.id);
    player.replacePlaylist([...ids, ids[0]], 'local', 'local');
    await waitFor(() => player.playing && player.backgroundSlotId, '首曲预约失败');
    const action = async name => {
      const result = await manager.dispatchPluginAction(manifest.id, name);
      if (!result.ok || result.deniedEffects.length)
        throw new Error(result.error || result.deniedEffects.join(','));
    };
    await action('setA');
    await sleep(1500);
    await action('setB');
    const loop = player.rangeLoop;
    if (loop?.accuracy !== 'native-clock') throw new Error('练习规则未生效');
    await sleep(2000);
    const clock = await invoke('audio_read_clock', { slotId: player.backgroundSlotId });
    if (!clock.playing || clock.positionMs < loop.startMs || clock.positionMs >= loop.endMs)
      throw new Error('原生时钟超出循环区间');
    await manager.updatePermissions(manifest.id, [], ['playback.rangeLoop']);
    const stats = await invoke('ext_runtime_stats');
    if (player.rangeLoop || stats.activeInstances || manager.canDispatchScript(manifest.id))
      throw new Error('撤权未回收脚本或区间');
    await report({ phase: 'policy' });
    await manager.installPackage({
      pluginId: policy.id,
      path: probePath,
      grantedPermissions: policy.permissions,
    });
    await manager.setEnabled(policy.id, true, policy.permissions);
    const slots = policy.contributes.map(c => c.slot);
    for (const slot of slots) {
      if (slot === 'policy.next') continue;
      await manager.selectSlot('desktop', slot, policy.id);
      if (manager.resolveSlot('desktop', slot).plugin?.id !== policy.id)
        throw new Error('组件槽位未生效 ' + slot);
    }
    const probe = await manager.dispatchPluginAction(policy.id, 'read');
    const { target, line } = manager.getPluginViewState(policy.id);
    if (!probe.ok || target !== player.entries[2].entryId || line !== '测试行')
      throw new Error('插件数据读取失败 ' + JSON.stringify(probe));
    await manager.selectSlot('desktop', 'policy.next', policy.id);
    await waitFor(() => player.backgroundSlotId, '撤权后未恢复衔接');
    const before = player.session.getSnapshot();
    await report({ phase: 'tray' });
    const hiddenAt = Date.now();
    await command('close');
    await waitFor(() => player.currentEntryId !== before.currentEntryId, '托盘切歌超时', 40000);
    const after = player.session.getSnapshot();
    const output = await invoke('audio_read_clock', { slotId: player._slot.slotId });
    if (after.currentEntryId !== target || !resumed.length || !output.transitionStarted || !output.playing ||
        after.queueRevision !== before.queueRevision + 1)
      throw new Error('未确认挂起恢复及单次原生交接 ' + JSON.stringify({ resumed, output }));
    await manager.setEnabled(policy.id, false);
    if (slots.some(slot => manager.resolveSlot('desktop', slot).mode !== 'builtin'))
      throw new Error('禁用后未恢复内置槽位');
    if ((await invoke('ext_runtime_stats')).activeInstances !== 0)
      throw new Error('禁用后脚本未停止');
    return {
      policy: { slots, target, line, disabled: true },
      runtime: stats.backend,
      loop: { startMs: loop.startMs, endMs: loop.endMs, sampledMs: clock.positionMs },
      activeInstancesAfterRevocation: stats.activeInstances,
      resumeAfterMs: resumed.map(time => time - hiddenAt),
      queueRevisions: [before.queueRevision, after.queueRevision],
      entryIds: [before.currentEntryId, after.currentEntryId],
      output,
    };
  } finally {
    unlisten();
    stopProjection();
    player.stop();
    manager.dispose();
  }
}

run()
  .then(result => report({ result }))
  .catch(error => report({ error: String(error) }))
  .finally(() => command('exitApp'));
