import { describe, expect, it, vi } from 'vitest';
import {
  revokeAndroidAuthProfile,
  syncAndroidAuthProfile,
} from '@/playback/native/androidAudioSlot';

describe('Android 账号档案持久化结果', () => {
  it('无 Android bridge 时将档案同步视为不适用', () => {
    expect(syncAndroidAuthProfile('account-12', 'MUSIC_U=value', {})).toBe(
      true
    );
    expect(revokeAndroidAuthProfile({})).toBe(true);
  });

  it('保留原生保存与撤权失败结果供宿主阻止后续身份切换', () => {
    const bridge = {
      syncAuthProfile: vi.fn(() => false),
      revokeAuthProfile: vi.fn(() => false),
    };

    expect(
      syncAndroidAuthProfile('account-12', 'MUSIC_U=value', bridge)
    ).toBe(false);
    expect(revokeAndroidAuthProfile(bridge)).toBe(false);
    expect(bridge.syncAuthProfile).toHaveBeenCalledWith(
      'account-12',
      'MUSIC_U=value'
    );
    expect(bridge.revokeAuthProfile).toHaveBeenCalledTimes(1);
  });

  it('桥接异常按档案持久化失败返回', () => {
    const bridge = {
      syncAuthProfile: vi.fn(() => {
        throw new Error('keystore unavailable');
      }),
      revokeAuthProfile: vi.fn(() => {
        throw new Error('storage unavailable');
      }),
    };

    expect(
      syncAndroidAuthProfile('account-12', 'MUSIC_U=value', bridge)
    ).toBe(false);
    expect(revokeAndroidAuthProfile(bridge)).toBe(false);
  });
});
