<template>
  <transition name="fade">
    <div v-show="toast.show" class="toast">{{ toast.text }}</div>
  </transition>
</template>

<script>
import { mapState } from 'vuex';

export default {
  name: 'Toast',
  computed: {
    ...mapState(['toast']),
  },
};
</script>

<style lang="scss" scoped>
.toast {
  position: fixed;
  bottom: 64px;
  left: 50%;
  transform: translate(-50%, -50%);
  font-size: 14px;
  color: var(--color-text);
  background: var(--color-popup-bg, rgba(255, 255, 255, 0.88));
  box-shadow:
    inset 0 1px 0 var(--color-popup-highlight, rgba(255, 255, 255, 0.45)),
    var(--color-popup-shadow, 0 6px 12px -4px rgba(0, 0, 0, 0.08));
  border: 1px solid var(--color-popup-border, rgba(0, 0, 0, 0.06));
  backdrop-filter: var(--popup-backdrop-filter, blur(12px));
  border-radius: 8px;
  box-sizing: border-box;
  padding: 6px 12px;
  z-index: 1010;
}

.fade-enter-active,
.fade-leave-active {
  transition: opacity 0.2s;
}
.fade-enter-from, .fade-leave-to /* .fade-leave-active below version 2.1.8 */ {
  opacity: 0;
}
</style>
