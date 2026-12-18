// 此文件作为原始脚本装入插件包，QuickJS 回归也直接执行它。
function formatTime(ms) {
  const seconds = Math.floor(ms / 1000);
  return Math.floor(seconds / 60) + ':' + String(seconds % 60).padStart(2, '0');
}

function points(snapshot, startMs, endMs, loopStatus) {
  return {
    trackEntryId: snapshot.currentEntryId,
    playId: snapshot.playId,
    pointAMs: startMs,
    pointBMs: endMs,
    pointALabel: 'A ' + (startMs === null ? '--:--' : formatTime(startMs)),
    pointBLabel: 'B ' + (endMs === null ? '--:--' : formatTime(endMs)),
    loopStatus,
  };
}

function samePlay(state, snapshot) {
  return (
    state.trackEntryId === snapshot.currentEntryId &&
    state.playId === snapshot.playId
  );
}

globalThis.__ypmRegister({
  onAction({ command, snapshot }, sdk) {
    const state = sdk.state.get();
    const { positionMs, durationMs, currentEntryId, playId } = snapshot;
    const start = samePlay(state, snapshot) ? (state.pointAMs ?? 0) : 0;
    if (command === 'setA') {
      const point = durationMs
        ? Math.min(positionMs, Math.max(0, durationMs - 1000))
        : positionMs;
      if (snapshot.rangeLoop?.ownerId === 'org.example.practice-mode')
        sdk.playback.clearRangeLoop();
      sdk.state.set(
        points(
          snapshot,
          point,
          null,
          '已设 A 点（' + formatTime(point) + '），请设置 B 点'
        )
      );
      sdk.storage.set('lastPointAMs', point);
    } else if (command === 'setB') {
      const target = positionMs >= start + 1000 ? positionMs : start + 15000;
      const end = durationMs ? Math.min(target, durationMs) : target;
      if (end - start < 1000) {
        sdk.state.set({ loopStatus: '区间需至少 1 秒' });
        return;
      }
      sdk.playback.setRangeLoop({
        expectedEntryId: currentEntryId,
        expectedPlayId: playId,
        startMs: start,
        endMs: end,
      });
      sdk.storage.set('lastRange', { startMs: start, endMs: end });
    } else if (command === 'jumpA') {
      sdk.playback.seekTo(start);
    } else if (command === 'clearLoop') {
      sdk.state.set(points(snapshot, null, null, '未启用区间循环'));
      sdk.playback.clearRangeLoop();
      sdk.storage.remove('lastRange');
    }
  },

  onSnapshot(snapshot, sdk) {
    const state = sdk.state.get();
    const loop = snapshot.rangeLoop;
    if (loop?.ownerId === 'org.example.practice-mode') {
      const { startMs, endMs } = loop;
      const label =
        'A–B 循环中 · ' + formatTime(startMs) + ' → ' + formatTime(endMs);
      sdk.state.set(points(snapshot, startMs, endMs, label));
    } else if (!samePlay(state, snapshot) || state.pointBMs != null) {
      sdk.state.set(points(snapshot, null, null, '未启用区间循环'));
    }
  },
});
