<template>
  <div class="comment-page-end" aria-hidden="true"></div>
</template>

<script>
export default {
  name: 'CommentPageEnd',
  emits: ['load'],
  mounted() {
    this.observer = new IntersectionObserver(
      entries => {
        if (
          this.$el.isConnected &&
          entries.some(entry => entry.isIntersecting)
        ) {
          this.$emit('load');
        }
      },
      { root: this.$el.parentElement, rootMargin: '0px 0px 160px' }
    );
    this.observer.observe(this.$el);
  },
  beforeUnmount() {
    this.observer.disconnect();
  },
};
</script>

<style scoped>
.comment-page-end {
  height: 1px;
}
</style>
