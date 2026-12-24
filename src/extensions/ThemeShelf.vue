<template>
  <section v-if="items.length" class="theme-shelf" :class="{ strip }">
    <header>
      <h2>{{ region.title || feed.title }}</h2>
      <button
        v-if="feed.refreshable"
        type="button"
        class="feed-refresh"
        @click="$emit('refresh')"
        >↻ 换一批</button
      >
      <template v-if="strip">
        <button type="button" aria-label="向前翻页" @click="scroll(-1)"
          ><svg-icon icon-class="arrow-left"
        /></button>
        <button type="button" aria-label="向后翻页" @click="scroll(1)"
          ><svg-icon icon-class="arrow-right"
        /></button>
      </template>
    </header>
    <CoverRow
      ref="covers"
      :items="items"
      :show-play-count="counts && feed.type === 'playlist'"
      :type="feed.type"
      :sub-text="feed.subtitle || 'none'"
      :column-number="columns"
      sub-text-font-size="14px"
      gap="22px 18px"
    />
  </section>
</template>

<script>
import CoverRow from '@/components/CoverRow.vue';
export default {
  name: 'ThemeShelf',
  components: { CoverRow },
  props: {
    counts: Boolean,
    region: { type: Object, required: true },
    feed: { type: Object, required: true },
  },
  emits: ['refresh'],
  computed: {
    items() {
      const items = this.feed.items || [];
      const { offset, limit } = this.region;
      const start = Number.isInteger(offset) && offset > 0 ? offset : 0;
      const size = Number.isInteger(limit) && limit > 0 ? limit : items.length;
      return items.slice(start, start + size);
    },
    strip() {
      return this.region.display === 'strip';
    },
    columns() {
      const columns = this.region.columns;
      return Number.isInteger(columns) ? Math.min(8, Math.max(2, columns)) : 5;
    },
  },
  methods: {
    scroll(direction) {
      const row = this.$refs.covers.$el;
      row.scrollBy({
        left: direction * row.clientWidth * 0.85,
        behavior: window.matchMedia('(prefers-reduced-motion: reduce)').matches
          ? 'auto'
          : 'smooth',
      });
    },
  },
};
</script>

<style lang="scss" scoped>
header {
  display: flex;
  gap: 8px;
  align-items: center;
  margin-bottom: 12px;
}
h2 {
  margin: 0 auto 0 0;
  font-size: 20px;
  overflow-wrap: anywhere;
}
button {
  display: grid;
  place-items: center;
  background: var(--color-secondary-bg);
  color: inherit;
  border-radius: 50%;
  width: 32px;
  height: 32px;
}
.svg-icon {
  height: 16px;
  width: 16px;
}
.strip .cover-row {
  display: grid;
  grid-template-columns: none !important;
  grid-auto-flow: column;
  grid-auto-columns: clamp(136px, 13vw, 208px);
  scroll-snap-type: x proximity;
  overflow-x: auto;
  scrollbar-width: none;
  padding-block: 6px 12px;
  :deep(> .item) {
    scroll-snap-align: start;
    min-width: 0;
  }
}
</style>
