import { saveProgress as defaultSaveProgress } from '@/playback/html/storage';

/**
 * 播放持久化领域控制器：
 * 管理进度保存钩子、写入权认领句柄与恢复点协调。
 */
export class PlaybackPersistenceController {
  constructor(initialSaveProgress = defaultSaveProgress) {
    this._saveProgress = initialSaveProgress;
    this._claimPlaybackWriter = null;
  }

  get saveProgress() {
    return this._saveProgress;
  }

  set saveProgress(fn) {
    this._saveProgress = fn ?? null;
  }

  get claimPlaybackWriter() {
    return this._claimPlaybackWriter;
  }

  set claimPlaybackWriter(fn) {
    this._claimPlaybackWriter = fn ?? null;
  }

  saveCurrentProgress(seconds) {
    if (typeof this._saveProgress === 'function') {
      return this._saveProgress(seconds);
    }
  }

  restoreWith(player, restoreFn) {
    restoreFn?.(player);
  }
}
