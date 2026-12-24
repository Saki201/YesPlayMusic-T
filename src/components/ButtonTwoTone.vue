<template>
  <button
    :style="buttonStyle"
    :class="color"
    :data-theme-button="iconClass && !iconButton ? 'label' : undefined"
  >
    <InterfaceLayout
      name="button.twoTone"
      :values="{ iconOnly: iconButton, hasIcon: !!iconClass }"
    >
      <template #icon>
        <svg-icon
          v-if="iconClass !== null"
          :icon-class="iconClass"
          :style="{ marginRight: iconButton ? '0px' : '8px' }"
        />
      </template>
      <template #label>
        <slot></slot>
      </template>
    </InterfaceLayout>
  </button>
</template>

<script>
import InterfaceLayout from '@/extensions/interface/InterfaceLayout.vue';
export default {
  name: 'ButtonTwoTone',
  components: { InterfaceLayout },
  props: {
    iconClass: {
      type: String,
      default: null,
    },
    iconButton: {
      type: Boolean,
      default: false,
    },
    horizontalPadding: {
      type: Number,
      default: 16,
    },
    color: {
      type: String,
      default: 'blue',
    },
    backgroundColor: {
      type: String,
      default: '',
    },
    textColor: {
      type: String,
      default: '',
    },
    shape: {
      type: String,
      default: 'square',
    },
  },
  computed: {
    buttonStyle() {
      let styles = {
        borderRadius: this.shape === 'round' ? '50%' : '8px',
        padding: `8px ${this.horizontalPadding}px`,
        // height: "38px",
        width: this.shape === 'round' ? '38px' : 'auto',
      };
      if (this.backgroundColor !== '')
        styles.backgroundColor = this.backgroundColor;
      if (this.textColor !== '') styles.color = this.textColor;
      return styles;
    },
  },
};
</script>

<style lang="scss" scoped>
button {
  height: 40px;
  min-width: 40px;
  display: flex;
  align-items: center;
  justify-content: center;
  font-size: 18px;
  line-height: 18px;
  font-weight: 600;
  background-color: var(--color-primary-bg);
  color: var(--color-primary);
  margin-right: 12px;
  transition:
    transform 0.18s ease,
    background-color 0.18s ease,
    opacity 0.18s ease;
  user-select: none;
  .svg-icon {
    width: 16px;
    height: 16px;
  }
  &:hover {
    transform: scale(1.06);
  }
  &:active {
    transform: scale(0.94);
  }
}
button.grey {
  background-color: var(--color-secondary-bg);
  color: var(--color-text);
  opacity: 0.78;
}
button.transparent {
  background-color: transparent;
}
</style>
