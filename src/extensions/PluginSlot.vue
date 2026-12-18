<template>
  <DeclarativeView
    v-if="resolution.mode === 'plugin'"
    v-show="visible"
    :key="resolution.instanceKey"
    :plugin="resolution.plugin"
    :view="resolution.view"
    :local-tokens="resolution.localTokens"
    :slot-name="name"
    :platform="platform"
    :visible="visible"
    :manager="manager"
  />
  <slot v-else />
</template>

<script>
import { extensionManager } from '@/extensions/manager';
import DeclarativeView from '@/extensions/DeclarativeView.vue';

export default {
  name: 'PluginSlot',
  components: { DeclarativeView },
  props: {
    name: { type: String, required: true },
    platform: { type: String, required: true },
    visible: { type: Boolean, default: true },
    manager: { type: Object, default: () => extensionManager },
  },
  computed: {
    resolution() {
      return this.manager.resolveSlot(this.platform, this.name);
    },
  },
  errorCaptured(err) {
    const active = this.resolution;
    if (active.mode === 'plugin') {
      this.manager.reportSlotFailure(
        this.platform,
        this.name,
        active.plugin.id,
        err
      );
      return false;
    }
    return true;
  },
};
</script>
