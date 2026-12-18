import { watch } from 'vue';
import { isAndroidEnv, mobileState } from '@/utils/mobile';
import { getPlatformAdapter } from '@/utils/platformAdapter';

// Web 由 MediaSession 接收，Windows 交给 SMTC，Android 交给前台媒体服务。
function bindBrowser(player, actions) {
  const media = navigator.mediaSession;
  if (!media) {
    const keys = {
      MediaPlayPause: actions.toggle,
      MediaTrackPrevious: actions.previous,
      MediaTrackNext: actions.next,
    };
    const onKey = event => {
      if (!event.repeat && !event.defaultPrevented) keys[event.code]?.();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }
  const handlers = {
    play: actions.play,
    pause: actions.pause,
    stop: actions.pause,
    previoustrack: actions.previous,
    nexttrack: actions.next,
    seekto: event => actions.seek(event.seekTime),
    seekforward: event =>
      actions.seek(player.seek() + (event.seekOffset || 10)),
    seekbackward: event =>
      actions.seek(Math.max(0, player.seek() - (event.seekOffset || 10))),
  };
  const registered = [];
  for (const [name, handler] of Object.entries(handlers)) {
    try {
      media.setActionHandler(name, handler);
      registered.push(name);
    } catch {
      /* 部分浏览器仅支持基础操作。 */
    }
  }
  const update = ({ playing, playId, positionMs, durationMs }) => {
    media.playbackState = playId ? (playing ? 'playing' : 'paused') : 'none';
    if (!durationMs) {
      media.setPositionState?.();
      return;
    }
    media.setPositionState?.({
      duration: durationMs / 1000,
      playbackRate: 1,
      position: Math.min(positionMs, durationMs) / 1000,
    });
  };
  const unsubscribe = player.session.subscribe(event => update(event.payload));
  update(player.session.getSnapshot());
  const stop = watch(
    () => player.currentTrack,
    track => {
      if (!window.MediaMetadata) return;
      const pic = track.al?.picUrl || track.album?.picUrl;
      const artwork = pic
        ? [
            {
              src: pic.startsWith('/')
                ? window.location.origin + pic
                : pic + '?param=512y512',
            },
          ]
        : [];
      media.metadata = track.id
        ? new window.MediaMetadata({
            title: track.name,
            artist: (track.ar || track.artists || [])
              .map(a => a.name)
              .join(', '),
            album: track.al?.name || track.album?.name || '',
            artwork,
          })
        : null;
    },
    { immediate: true }
  );
  return () => {
    unsubscribe();
    stop();
    for (const name of registered) media.setActionHandler(name, null);
    media.metadata = null;
    media.playbackState = 'none';
    media.setPositionState?.();
  };
}

export function startMediaControls(store) {
  const player = store.state.player;
  const actions = {
    play: () => player.setPlaying(true),
    pause: () => player.setPlaying(false),
    toggle: () => player.playOrPause(),
    next: () => player.playNextTrack(),
    previous: () => player.playPrevTrack(),
    seek: seconds => {
      if (Number.isFinite(seconds) && seconds >= 0) player.seek(seconds);
    },
    like: () => {
      if (player.currentTrackID)
        store.dispatch('likeATrack', player.currentTrackID);
    },
  };
  if (!window.__TAURI__?.core) return bindBrowser(player, actions);
  if (isAndroidEnv() && mobileState.isMobile) {
    window.__YPM_ANDROID_CMD__ = (command, arg) => {
      if (command === 'duck' || command === 'unduck')
        player.setDucked(command === 'duck');
      else if (command === 'prev') actions.previous();
      else if (command === 'seek') actions.seek(Number(arg));
      else if (Object.hasOwn(actions, command)) actions[command]();
    };
    return () => {
      delete window.__YPM_ANDROID_CMD__;
    };
  }
  const { ipc } = getPlatformAdapter();
  const handlers = {
    'media-control': (_, payload) => {
      const action = typeof payload === 'string' ? payload : payload?.action;
      if (payload?.commandId !== undefined) {
        const { sessionId, clientId, commandId, protocolVersion, revision } =
          payload;
        if (!sessionId || !clientId || !commandId) return;
        const guards = {
          sessionId,
          clientId,
          commandId,
          protocolVersion,
          expectedRevision: revision,
        };
        if (action === 'next' || action === 'previous' || action === 'toggle')
          return player.session.send(action, {}, guards);
        if (action === 'play' || action === 'pause')
          return player.session.send(
            'setPlaying',
            { playing: action === 'play' },
            guards
          );
        if (
          action === 'seek' &&
          Number.isFinite(payload.position) &&
          revision !== undefined
        )
          return player.session.send(
            'seekTo',
            { positionMs: Math.round(payload.position * 1000) },
            guards
          );
        return;
      }
      if (
        payload?.sessionId !== undefined ||
        payload?.protocolVersion !== undefined
      )
        return;
      if (Object.hasOwn(actions, action)) actions[action](payload?.position);
    },
    play: actions.toggle,
    next: actions.next,
    previous: actions.previous,
    like: actions.like,
    setPosition: (_, position) => actions.seek(position),
    increaseVolume: () => {
      player.volume += 0.1;
    },
    decreaseVolume: () => {
      player.volume -= 0.1;
    },
    repeat: () => player.switchRepeatMode(),
    shuffle: () => player.switchShuffle(),
    nextUp: () => {
      if (player.enabled && !player.isPersonalFM)
        store.commit('toggleQueueDrawer');
    },
  };
  const stops = Object.entries(handlers).map(([name, handler]) =>
    ipc.on(name, handler)
  );
  stops.push(
    watch(
      () => player.isCurrentTrackLiked,
      liked => ipc.send('updateTrayLikeState', liked),
      { immediate: true }
    )
  );
  return () => {
    for (const stop of stops) stop();
  };
}
