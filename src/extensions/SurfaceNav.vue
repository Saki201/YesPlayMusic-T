<template>
  <aside ref="nav" class="surface-nav" aria-label="主导航">
    <GlassLens v-if="lens" :material="lens" vertical />
    <div
      v-for="group in surface.groups"
      :key="group.id"
      :class="group.id"
      :data-tauri-drag-region="group.drag ? '' : undefined"
      :tabindex="
        group.items.some(i => i.action === 'playlists') ? 0 : undefined
      "
    >
      <div
        v-if="group.indicator && engine.motion?.selectionLens"
        class="surface-indicator"
        aria-hidden="true"
      ></div>
      <template v-for="(item, index) in group.items" :key="index">
        <b
          v-if="item.action === 'title'"
          :data-tauri-drag-region="group.drag ? '' : undefined"
          >{{ item.label }}</b
        >
        <template v-else-if="item.action === 'playlists'">
          <section v-for="collection in groups" :key="collection.key">
            <button
              :aria-expanded="!folded[collection.key]"
              :title="collection.title"
              @click="folded[collection.key] = !folded[collection.key]"
            >
              <span
                >{{ collection.title }}
                <small>({{ collection.items.length }})</small></span
              >
              <svg
                viewBox="0 0 24 24"
                :style="{
                  transform: folded[collection.key] ? 'rotate(-90deg)' : '',
                }"
              >
                <path :d="item.icon" />
              </svg>
            </button>
            <template v-if="!folded[collection.key]">
              <router-link
                v-for="list in collection.items"
                :key="list.id"
                :title="list.name"
                :to="'/playlist/' + list.id"
              >
                <img
                  loading="lazy"
                  :src="
                    $filters.resizeImage(list.coverImgUrl || list.picUrl, 80)
                  "
                  alt=""
                />
                <div
                  ><span>{{ list.name }}</span
                  ><small v-if="list.trackCount != null"
                    >{{ list.trackCount }} 首</small
                  ></div
                >
              </router-link>
            </template>
          </section>
          <router-link
            v-if="!groups.length"
            class="collection-empty"
            to="/library"
            :title="item.label"
            ><svg-icon icon-class="list" /><span>{{
              item.label
            }}</span></router-link
          >
        </template>
        <button
          v-else-if="item.action === 'profile'"
          :class="item.id"
          :title="item.label"
          @click="$emit('profile', $event)"
        >
          <img
            v-if="user.avatarUrl"
            :src="$filters.resizeImage(user.avatarUrl, 80)"
            alt=""
          />
          <svg-icon v-else icon-class="login" />
          <span v-if="!item.hideLabel"
            >{{ user.nickname || '未登录'
            }}<small>{{
              user.nickname ? item.secondary : '登录账号'
            }}</small></span
          >
        </button>
        <component
          :is="paths[item.action] ? 'router-link' : 'button'"
          v-else
          :class="item.id"
          :to="paths[item.action]"
          :title="
            item.action === 'toggle' && !collapsed
              ? item.label
              : item.hint || item.label
          "
          :aria-expanded="item.action === 'toggle' ? !collapsed : undefined"
          :exact-active-class="
            item.action === 'cloud' && $route.query.tab !== 'cloudDisk'
              ? 'library-active'
              : undefined
          "
          @click="run(item.action)"
        >
          <svg v-if="item.icon" viewBox="0 0 24 24">
            <path :d="item.icon" />
          </svg>
          <svg-icon
            v-else-if="item.action === 'search' || item.action === 'library'"
            :icon-class="item.action === 'search' ? 'search' : 'list'"
          />
          <span v-if="!item.hideLabel">{{ item.label }}</span>
        </component>
      </template>
    </div>
  </aside>
  <SurfacePreferences
    ref="preferences"
    :surface="surface"
    :plugin-id="pluginId"
    :brand="brand"
    @options="$emit('options', $event)"
  />
</template>
<script>
import { compileSurface } from './surface';
import { extensionManager } from './manager';
import { glassQuality } from './glassMaterial';
import { createSelectionLens } from './themeSpring';
import GlassLens from './GlassLens.vue';
import SurfacePreferences from './SurfacePreferences.vue';

export default {
  name: 'SurfaceNav',
  components: { GlassLens, SurfacePreferences },
  props: {
    pluginId: { type: String, required: true },
    layout: { type: Object, required: true },
    engine: { type: Object, required: true },
    collapsed: Boolean,
  },
  emits: ['profile', 'search', 'toggle', 'options'],
  data: () => ({
    folded: {},
    paths: {
      home: '/',
      daily: '/daily/songs',
      explore: '/explore',
      library: '/library',
      cloud: '/library?tab=cloudDisk',
      settings: '/settings',
    },
  }),
  computed: {
    surface() {
      return this.layout.surface;
    },
    brand() {
      return typeof this.layout.title === 'string'
        ? this.layout.title.slice(0, 24)
        : 'YesPlayMusic';
    },
    user() {
      return this.$store.state.data.user || {};
    },
    groups() {
      const groups = [
        { key: 'created', title: '创建的歌单', items: [] },
        { key: 'saved', title: '收藏的歌单', items: [] },
      ];
      for (const item of this.$store.state.liked.playlists) {
        groups[
          Number(
            Boolean(
              item.subscribed ||
              (item.creator?.userId && item.creator.userId !== this.user.userId)
            )
          )
        ].items.push(item);
      }
      return groups.filter(group => group.items.length);
    },
    lens() {
      if (this.$store.state.showLyrics) return null;
      const material = this.engine.material;
      return glassQuality(
        material,
        extensionManager.state.glassQuality,
        'desktop'
      ) === 'high'
        ? { ...material, radius: this.surface.navRadius ?? material.radius }
        : null;
    },
  },

  mounted() {
    const style = document.createElement('style');
    style.dataset.ypmSurface = this.pluginId;
    document.head.appendChild(style);
    this.sheet = style;
    this.$watch(
      () => this.surface,
      surface => {
        style.textContent = compileSurface(surface);
      },
      { immediate: true }
    );
    this.$watch(
      () => [this.surface, this.engine.motion?.selectionLens],
      () => {
        this.indicators?.forEach(i => i.dispose());
        this.indicators = Array.from(
          this.$refs.nav.querySelectorAll('.surface-indicator'),
          el =>
            createSelectionLens(
              el.parentElement,
              el,
              () => this.engine.motion?.spring
            )
        );
      },
      { immediate: true, flush: 'post' }
    );
    this.$watch(
      () => this.$route.fullPath,
      () => this.indicators.forEach(i => i.sync()),
      { flush: 'post' }
    );
  },
  beforeUnmount() {
    this.sheet?.remove();
    this.indicators?.forEach(i => i.dispose());
  },
  methods: {
    run(action) {
      if (action === 'back') this.$router.back();
      if (action === 'toggle' || action === 'search') this.$emit(action);
      if (action === 'preferences') this.openPreferences();
      if (action === 'fm') this.$store.state.player.playPersonalFM();
    },
    openPreferences() {
      this.$refs.preferences.open();
    },
  },
};
</script>
