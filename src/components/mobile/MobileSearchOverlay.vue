<template>
  <transition name="mobile-search-fade">
    <div v-if="isOpen" class="mobile-search-overlay" @click.self="close">
      <div class="search-head">
        <div class="search-pill">
          <svg
            class="search-ico"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="2.1"
            stroke-linecap="round"
          >
            <circle cx="11" cy="11" r="7" />
            <path d="m20 20-3.8-3.8" />
          </svg>
          <input
            ref="inputEl"
            v-model="keywords"
            type="search"
            enterkeyhint="search"
            placeholder="搜索歌曲、艺人、专辑、歌单"
            @input="onInput"
            @keydown.enter.prevent="submitSearch()"
          />
          <button
            v-if="keywords"
            class="clear-btn"
            aria-label="清空"
            @click="clearInput"
          >
            ✕
          </button>
        </div>
        <button class="cancel-btn" @click="close">取消</button>
      </div>

      <div class="search-body">
        <template v-if="trimmedKeywords">
          <div class="suggest-all-row" @click="submitSearch()">
            <svg
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="2"
              stroke-linecap="round"
            >
              <circle cx="11" cy="11" r="7" />
              <path d="m20 20-3.8-3.8" />
            </svg>
            <span>
              搜索「<strong>{{ trimmedKeywords }}</strong
              >」全部结果
            </span>
          </div>

          <div v-if="loading && !suggestGroups.length" class="hint-row">
            正在联想搜索…
          </div>

          <div
            v-for="group in suggestGroups"
            :key="group.key"
            class="suggest-section"
          >
            <div class="section-label">{{ group.label }}</div>
            <div
              v-for="item in group.items"
              :key="`${group.key}-${item.id}`"
              class="suggest-row"
              @click="selectItem(item)"
            >
              <img
                v-if="item.cover"
                decoding="async"
                :src="item.cover"
                class="thumb"
                :class="{ round: item.kind === 'artist' }"
                loading="lazy"
              />
              <div v-else class="thumb placeholder">♪</div>
              <div class="meta">
                <div class="name">{{ item.title }}</div>
                <div v-if="item.subtitle" class="sub">{{ item.subtitle }}</div>
              </div>
              <span v-if="item.kind === 'song'" class="play-chip">播放</span>
            </div>
          </div>
        </template>

        <template v-else>
          <div v-if="history.length" class="block">
            <div class="block-head">
              <span>最近搜索</span>
              <button class="clear-history" @click="clearHistory">清空</button>
            </div>
            <div class="history-chips">
              <button
                v-for="kw in history"
                :key="kw"
                class="chip"
                @click="submitSearch(kw)"
              >
                {{ kw }}
              </button>
            </div>
          </div>

          <div class="block">
            <div class="block-head">
              <span>快捷浏览</span>
            </div>
            <div class="quick-grid">
              <button class="quick-card" @click="goQuick('/daily/songs')">
                <span class="q-kicker">DAILY</span>
                <span class="q-title">每日推荐</span>
                <span class="q-sub">按口味精选</span>
              </button>
              <button
                class="quick-card"
                @click="goQuick('/explore?category=排行榜')"
              >
                <span class="q-kicker">CHARTS</span>
                <span class="q-title">热门榜单</span>
                <span class="q-sub">飙升 / 热歌榜</span>
              </button>
              <button class="quick-card" @click="goQuick('/new-album')">
                <span class="q-kicker">NEW</span>
                <span class="q-title">新专速递</span>
                <span class="q-sub">最新发行专辑</span>
              </button>
              <button
                class="quick-card"
                @click="goQuick('/explore?category=精品歌单')"
              >
                <span class="q-kicker">CURATED</span>
                <span class="q-title">精品歌单</span>
                <span class="q-sub">高质量精选集</span>
              </button>
            </div>
          </div>
        </template>
      </div>
    </div>
  </transition>
</template>

<script>
import { mapState } from 'vuex';
import { searchSuggest } from '@/api/others';
import { getTrackDetail } from '@/api/track';
import { getAlbum } from '@/api/album';
import { mobileState, closeMobileSearch, triggerHaptic } from '@/utils/mobile';

const HISTORY_KEY = 'ypm_mobile_search_history';

function loadHistory() {
  try {
    const raw = JSON.parse(localStorage.getItem(HISTORY_KEY) || '[]');
    return Array.isArray(raw) ? raw.slice(0, 12) : [];
  } catch {
    return [];
  }
}

export default {
  name: 'MobileSearchOverlay',
  data() {
    return {
      keywords: '',
      loading: false,
      result: null,
      hydratedSongCovers: {},
      hydratedAlbumCovers: {},
      timer: null,
      seq: 0,
      history: loadHistory(),
    };
  },
  computed: {
    ...mapState(['player']),
    isOpen() {
      return mobileState.searchOpen;
    },
    trimmedKeywords() {
      return String(this.keywords || '').trim();
    },
    suggestGroups() {
      const res = this.result;
      if (!res) return [];
      const groups = [];
      const push = (key, label, items) => {
        if (items.length) groups.push({ key, label, items });
      };
      const normCover = raw => {
        if (!raw) return '';
        const str = String(raw);
        if (str.startsWith('/')) return str;
        const clean = str.split('?')[0].replace(/^http:/, 'https:');
        return `${clean}?param=96y96`;
      };
      push(
        'songs',
        '单曲',
        (res.songs || []).slice(0, 5).map(s => ({
          kind: 'song',
          id: s.id,
          title: s.name || '',
          subtitle: (s.artists || s.ar || []).map(a => a.name).join(' / '),
          cover: normCover(
            this.hydratedSongCovers[s.id] ||
              s.al?.picUrl ||
              s.album?.picUrl ||
              s.album?.blurPicUrl ||
              ''
          ),
        }))
      );
      push(
        'artists',
        '艺人',
        (res.artists || []).slice(0, 3).map(a => ({
          kind: 'artist',
          id: a.id,
          title: a.name || '',
          subtitle: a.alias?.[0] || '',
          cover: normCover(a.img1v1Url || a.picUrl || ''),
        }))
      );
      push(
        'albums',
        '专辑',
        (res.albums || []).slice(0, 3).map(al => ({
          kind: 'album',
          id: al.id,
          title: al.name || '',
          subtitle: al.artist?.name || '',
          cover: normCover(
            this.hydratedAlbumCovers[al.id] || al.picUrl || al.blurPicUrl || ''
          ),
        }))
      );
      push(
        'playlists',
        '歌单',
        (res.playlists || []).slice(0, 3).map(p => ({
          kind: 'playlist',
          id: p.id,
          title: p.name || '',
          subtitle: p.trackCount ? `${p.trackCount} 首歌曲` : '',
          cover: normCover(p.coverImgUrl || p.picUrl || ''),
        }))
      );
      return groups;
    },
  },
  watch: {
    isOpen(open) {
      if (open) {
        this.history = loadHistory();
        this.$nextTick(() => {
          this.$refs.inputEl?.focus();
        });
      }
    },
  },
  beforeUnmount() {
    if (this.timer) clearTimeout(this.timer);
  },
  methods: {
    close() {
      closeMobileSearch();
    },
    clearInput() {
      this.keywords = '';
      this.result = null;
      this.loading = false;
      this.$refs.inputEl?.focus();
    },
    hydrateSuggestCovers(data, curSeq) {
      if (!data) return;
      // 网易云 /search/suggest 默认不返回单曲与专辑的 picUrl，异步批量补齐真实封面
      const songsMissing = (data.songs || [])
        .slice(0, 5)
        .filter(
          s =>
            s?.id &&
            !this.hydratedSongCovers[s.id] &&
            !(s.al?.picUrl || s.album?.picUrl || s.album?.blurPicUrl)
        );
      if (songsMissing.length) {
        const ids = songsMissing.map(s => s.id).join(',');
        getTrackDetail(ids)
          .then(res => {
            if (curSeq !== this.seq) return;
            const nextMap = { ...this.hydratedSongCovers };
            for (const song of res?.songs || []) {
              const pic = song?.al?.picUrl || '';
              if (song?.id && pic) nextMap[song.id] = pic;
            }
            this.hydratedSongCovers = nextMap;
          })
          .catch(() => {});
      }

      const albumsMissing = (data.albums || [])
        .slice(0, 3)
        .filter(
          al =>
            al?.id &&
            !this.hydratedAlbumCovers[al.id] &&
            !(al.picUrl || al.blurPicUrl)
        );
      for (const al of albumsMissing) {
        getAlbum(al.id)
          .then(res => {
            if (curSeq !== this.seq) return;
            const pic = res?.album?.picUrl || res?.album?.blurPicUrl || '';
            if (pic) {
              this.hydratedAlbumCovers = {
                ...this.hydratedAlbumCovers,
                [al.id]: pic,
              };
            }
          })
          .catch(() => {});
      }
    },
    saveHistory(kw) {
      const next = [kw, ...this.history.filter(x => x !== kw)].slice(0, 12);
      this.history = next;
      try {
        localStorage.setItem(HISTORY_KEY, JSON.stringify(next));
      } catch {
        /* ignore */
      }
    },
    clearHistory() {
      this.history = [];
      try {
        localStorage.removeItem(HISTORY_KEY);
      } catch {
        /* ignore */
      }
    },
    onInput() {
      const kw = this.trimmedKeywords;
      if (this.timer) {
        clearTimeout(this.timer);
        this.timer = null;
      }
      if (!kw) {
        this.result = null;
        this.loading = false;
        return;
      }
      this.loading = true;
      this.timer = setTimeout(() => {
        const curSeq = ++this.seq;
        searchSuggest(kw)
          .then(res => {
            if (curSeq !== this.seq) return;
            const data = res?.result || null;
            this.result = data;
            this.hydrateSuggestCovers(data, curSeq);
          })
          .catch(() => {})
          .finally(() => {
            if (curSeq === this.seq) this.loading = false;
          });
      }, 200);
    },
    submitSearch(forcedKw) {
      const kw = String(forcedKw ?? this.keywords ?? '').trim();
      if (!kw) return;
      triggerHaptic('light');
      this.keywords = kw;
      this.saveHistory(kw);
      this.close();
      this.$router.push({ name: 'search', params: { keywords: kw } });
    },
    selectItem(item) {
      if (!item) return;
      triggerHaptic('light');
      if (this.trimmedKeywords) this.saveHistory(this.trimmedKeywords);
      this.close();
      if (item.kind === 'song') {
        this.player?.addTrackToPlayNext(item.id, true);
      } else if (item.kind === 'artist') {
        this.$router.push(`/artist/${item.id}`);
      } else if (item.kind === 'album') {
        this.$router.push(`/album/${item.id}`);
      } else if (item.kind === 'playlist') {
        this.$router.push(`/playlist/${item.id}`);
      }
    },
    goQuick(path) {
      triggerHaptic('light');
      this.close();
      this.$router.push(path);
    },
  },
};
</script>

<style lang="scss" scoped>
.mobile-search-overlay {
  position: fixed;
  inset: 0;
  z-index: 320;
  display: flex;
  flex-direction: column;
  background: var(--m-canvas);
  color: var(--color-text);
  user-select: none;
  -webkit-tap-highlight-color: transparent;
}

.search-head {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: calc(var(--safe-top, 0px) + 10px) 14px 10px;
  border-bottom: 0.5px solid var(--m-hairline);
}

.search-pill {
  flex: 1;
  min-width: 0;
  height: 38px;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 0 12px;
  border-radius: 10px;
  background: var(--m-surface);
  border: 0.5px solid var(--m-hairline);

  .search-ico {
    width: 17px;
    height: 17px;
    opacity: 0.5;
    flex-shrink: 0;
  }

  input {
    flex: 1;
    min-width: 0;
    border: none;
    background: transparent;
    font-size: 15px;
    font-weight: 500;
    color: var(--color-text);
    outline: none;
    user-select: text;
    &::placeholder {
      color: var(--color-text);
      opacity: 0.42;
    }
  }

  .clear-btn {
    width: 22px;
    height: 22px;
    border-radius: 50%;
    border: none;
    background: rgba(128, 128, 128, 0.22);
    color: var(--color-text);
    font-size: 11px;
    display: flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
  }
}

.cancel-btn {
  border: none;
  background: transparent;
  color: var(--color-primary);
  font-size: 15px;
  font-weight: 600;
  padding: 6px 4px;
  flex-shrink: 0;
}

.search-body {
  flex: 1;
  overflow-y: auto;
  padding: 12px 16px calc(24px + var(--safe-bottom, 0px));
}

.suggest-all-row {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 12px 12px;
  border-radius: 12px;
  background: var(--color-primary-bg-for-transparent);
  color: var(--color-primary);
  font-size: 14.5px;
  margin-bottom: 12px;

  svg {
    width: 17px;
    height: 17px;
    flex-shrink: 0;
  }
}

.hint-row {
  text-align: center;
  font-size: 13px;
  opacity: 0.55;
  padding: 20px 0;
}

.suggest-section {
  margin-bottom: 16px;
}

.section-label {
  font-size: 12px;
  font-weight: 700;
  opacity: 0.52;
  padding: 4px 4px 8px;
}

.suggest-row {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 8px 4px;
  border-radius: 10px;

  &:active {
    background: var(--color-secondary-bg);
  }

  .thumb {
    width: 42px;
    height: 42px;
    border-radius: 8px;
    object-fit: cover;
    flex-shrink: 0;
    &.round {
      border-radius: 50%;
    }
    &.placeholder {
      display: flex;
      align-items: center;
      justify-content: center;
      background: var(--color-secondary-bg);
      opacity: 0.6;
      font-size: 17px;
    }
  }

  .meta {
    flex: 1;
    min-width: 0;
    .name {
      font-size: 15px;
      font-weight: 600;
      white-space: nowrap;
      overflow: hidden;
      text-overflow: ellipsis;
    }
    .sub {
      font-size: 12.5px;
      opacity: 0.58;
      margin-top: 2px;
      white-space: nowrap;
      overflow: hidden;
      text-overflow: ellipsis;
    }
  }

  .play-chip {
    font-size: 12px;
    font-weight: 600;
    padding: 5px 11px;
    border-radius: 999px;
    background: var(--color-primary-bg-for-transparent);
    color: var(--color-primary);
    flex-shrink: 0;
  }
}

.block {
  margin-bottom: 24px;
}

.block-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 12px;
  font-size: 15px;
  font-weight: 700;

  .clear-history {
    border: none;
    background: transparent;
    color: var(--color-text);
    opacity: 0.5;
    font-size: 13px;
    font-weight: 500;
  }
}

.history-chips {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;

  .chip {
    border: none;
    background: var(--color-secondary-bg);
    color: var(--color-text);
    font-size: 13.5px;
    font-weight: 500;
    padding: 7px 14px;
    border-radius: 999px;

    &:active {
      opacity: 0.72;
      transform: scale(0.96);
    }
  }
}

.quick-grid {
  display: grid;
  grid-template-columns: repeat(2, 1fr);
  gap: 10px;
}

.quick-card {
  border: 0.5px solid var(--m-hairline);
  border-radius: 14px;
  padding: 14px;
  text-align: left;
  background: var(--m-surface);
  color: var(--color-text);
  display: flex;
  flex-direction: column;
  gap: 3px;
  transition: transform 0.14s ease;

  .q-kicker {
    font-size: 9.5px;
    font-weight: 700;
    letter-spacing: 0.12em;
    color: var(--m-accent);
    opacity: 0.85;
    margin-bottom: 2px;
  }

  .q-title {
    font-size: 15px;
    font-weight: 700;
    letter-spacing: -0.01em;
  }
  .q-sub {
    font-size: 12px;
    opacity: 0.52;
  }
  &:active {
    transform: scale(0.96);
  }
}

.mobile-search-fade-enter-active,
.mobile-search-fade-leave-active {
  transition:
    opacity 0.18s ease,
    transform 0.2s cubic-bezier(0.22, 1, 0.36, 1);
}
.mobile-search-fade-enter-from,
.mobile-search-fade-leave-to {
  opacity: 0;
  transform: translateY(10px);
}
</style>
