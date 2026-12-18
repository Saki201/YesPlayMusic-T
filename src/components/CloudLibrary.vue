<template>
  <section class="cloud-library">
    <div class="cloud-toolbar">
      <label class="cloud-search">
        <svg-icon icon-class="search" />
        <input
          v-model.trim="query"
          type="search"
          aria-label="搜索云盘"
          placeholder="搜索歌曲、歌手、专辑或文件名"
        />
      </label>
      <span role="status">{{ status }}</span>
    </div>
    <TrackList
      v-if="results.length"
      :id="-8"
      :tracks="results"
      type="cloudDisk"
      dbclick-track-func="playCloudDisk"
      :extra-context-menu-item="['removeTrackFromCloudDisk']"
      @remove-cloud="remove"
    />
    <button
      v-if="!pages.complete && !pages.loading && account"
      class="load-more"
      @click="pages.load(Boolean(term))"
    >
      {{ pages.error ? '加载失败，重试' : $t('explore.loadMore') }}
    </button>
  </section>
</template>

<script>
import TrackList from '@/components/TrackList.vue';
import { cloudDiskTrackDelete } from '@/api/user';
import { CloudPages, filterTracks } from '@/collections/tracks';
import { isAccountLoggedIn } from '@/utils/auth';

export default {
  name: 'CloudLibrary',
  components: { TrackList },
  props: { active: Boolean },
  data() {
    return {
      query: '',
      term: '',
      pages: new CloudPages(),
    };
  },
  computed: {
    account() {
      const data = this.$store.state.data;
      return (
        data.loginMode === 'account' && isAccountLoggedIn() && data.user?.userId
      );
    },
    results() {
      return filterTracks(this.pages.items, this.term);
    },
    status() {
      if (!this.account) return this.$t('toast.needToLogin');
      if (this.query !== this.term) return '正在检索…';
      if (!this.pages.complete) {
        return this.pages.progress(this.term ? this.results.length : null);
      }
      if (!this.pages.items.length) return '云盘暂无歌曲';
      return this.pages.progress(this.results.length);
    },
  },
  watch: {
    account() {
      this.query = '';
      this.term = '';
      this.refresh();
    },
    active: {
      immediate: true,
      handler(active) {
        if (!active) this.pages.pause();
        else this.resume();
      },
    },
    query(value) {
      clearTimeout(this.timer);
      if (!value) {
        this.term = '';
        this.pages.exhaustive = false;
        this.resume();
        return;
      }
      this.timer = setTimeout(() => {
        this.term = value;
        this.resume();
      }, 160);
    },
  },
  beforeUnmount() {
    clearTimeout(this.timer);
    this.pages.pause();
  },
  methods: {
    resume() {
      if (this.active && this.account && (this.term || !this.pages.cursor)) {
        this.pages.load(Boolean(this.term));
      }
    },
    refresh() {
      this.pages.pause();
      this.pages = new CloudPages();
      this.resume();
    },
    async remove(id) {
      const account = this.account;
      try {
        const result = await cloudDiskTrackDelete(id);
        if (result.code !== 200) throw new Error(result.message || '删除失败');
        if (account !== this.account) return;
        this.refresh();
        this.$store.dispatch('showToast', '已将此歌曲从云盘删除');
      } catch (err) {
        if (account === this.account)
          this.$store.dispatch('showToast', err.message);
      }
    },
  },
};
</script>

<style lang="scss" scoped>
.cloud-toolbar {
  display: flex;
  align-items: center;
  gap: 16px;
  margin-bottom: 16px;
  color: var(--color-text);
  font-size: 13px;
  span {
    opacity: 0.68;
  }
}
.cloud-search {
  display: flex;
  align-items: center;
  gap: 9px;
  width: 300px;
  max-width: 100%;
  padding: 0 12px;
  height: 36px;
  border-radius: 9px;
  box-sizing: border-box;
  background: var(--color-secondary-bg-for-transparent);
  &:focus-within {
    background: var(--color-primary-bg-for-transparent);
    color: var(--color-primary);
  }
  .svg-icon {
    width: 15px;
    height: 15px;
    opacity: 0.6;
  }
  input {
    flex: 1;
    min-width: 0;
    font-size: 14px;
    color: var(--color-text);
    background: transparent;
    border: none;
    user-select: text;
  }
}
.load-more {
  display: block;
  margin: 20px auto;
  border-radius: 9px;
  padding: 9px 18px;
  color: var(--color-text);
  background: var(--color-secondary-bg-for-transparent);
  font-size: 14px;
  font-weight: 600;
}
html[data-mobile='true'] .cloud-library {
  .cloud-toolbar {
    flex-direction: column;
    align-items: stretch;
    gap: 10px;
    margin-bottom: 8px;
  }
  .cloud-search {
    width: 100%;
    height: 40px;
    background: var(--m-surface-muted);
    border-radius: 12px;
  }
  .load-more {
    width: 100%;
    background: var(--m-surface);
    border: 0.5px solid var(--m-hairline);
  }
}
</style>
