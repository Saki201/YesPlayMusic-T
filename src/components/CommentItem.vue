<template>
  <div class="comment-item" :class="{ reply: isReply }">
    <img
      decoding="async"
      class="avatar"
      :src="$filters.resizeImage(comment.user.avatarUrl, 64)"
      loading="lazy"
    />
    <div class="comment-main">
      <div class="nickname">{{ comment.user.nickname }}</div>
      <div class="content">
        <span v-if="replyPrefix" class="reply-prefix"
          >回复 @{{ replyPrefix }}：</span
        ><template v-for="(seg, idx) in contentSegments" :key="idx"
          ><a
            v-if="seg.type === 'timestamp'"
            class="timestamp-link"
            :title="`点击跳转到 ${seg.text}`"
            @click.stop="$emit('seek', seg.seconds)"
            >{{ seg.text }}</a
          ><span v-else>{{ seg.text }}</span></template
        >
      </div>
      <div class="meta">
        <span class="time"
          >{{ $filters.formatDate(comment.time)
          }}<template v-if="location"> · {{ location }}</template></span
        >
        <div class="actions">
          <a
            class="like"
            :class="{ liked: comment.liked }"
            @click="$emit('like', comment)"
            >{{ comment.liked ? '♥' : '♡'
            }}<template v-if="comment.likedCount">
              {{ $filters.formatPlayCount(comment.likedCount) }}</template
            ></a
          >
          <a @click="$emit('reply', comment)">回复</a>
        </div>
      </div>
      <slot></slot>
    </div>
  </div>
</template>

<script>
export default {
  name: 'CommentItem',
  props: {
    comment: { type: Object, required: true },
    isReply: { type: Boolean, default: false },
  },
  emits: ['seek', 'like', 'reply'],
  computed: {
    replyPrefix() {
      // 楼层内回复他人时显示 @昵称
      if (!this.isReply) return '';
      const be = this.comment.beReplied?.[0];
      return be?.user?.nickname ?? '';
    },
    location() {
      return this.comment.ipLocation?.location ?? '';
    },
    contentSegments() {
      const text = String(this.comment?.content ?? '');
      if (!text) return [];
      // 匹配评论中的 MM:SS 或 H:MM:SS（兼容中文冒号 ：）
      const re = /(?<![\d:])(\d{1,2})[:：]([0-5]\d)(?:[:：]([0-5]\d))?(?!\d)/g;
      const segments = [];
      let lastIndex = 0;
      let m;
      while ((m = re.exec(text)) !== null) {
        if (m.index > lastIndex) {
          segments.push({
            type: 'text',
            text: text.slice(lastIndex, m.index),
          });
        }
        const a = parseInt(m[1], 10);
        const b = parseInt(m[2], 10);
        const c = m[3] != null ? parseInt(m[3], 10) : null;
        const seconds = c !== null ? a * 3600 + b * 60 + c : a * 60 + b;
        // 过滤明显超出合理歌曲时长的数字（如 23:59 时间点）
        if (seconds <= 3600) {
          segments.push({
            type: 'timestamp',
            text: m[0],
            seconds,
          });
        } else {
          segments.push({ type: 'text', text: m[0] });
        }
        lastIndex = m.index + m[0].length;
      }
      if (lastIndex < text.length) {
        segments.push({ type: 'text', text: text.slice(lastIndex) });
      }
      return segments;
    },
  },
};
</script>

<style lang="scss" scoped>
.comment-item {
  display: flex;
  padding: 10px 18px;
  border-radius: 12px;

  &:hover {
    background: var(--color-secondary-bg-for-transparent);
  }

  .avatar {
    height: 36px;
    width: 36px;
    border-radius: 50%;
    margin-right: 12px;
    flex-shrink: 0;
  }

  .comment-main {
    flex: 1;
    min-width: 0;

    .nickname {
      font-size: 13px;
      opacity: 0.58;
    }

    .content {
      font-size: 15px;
      font-weight: 500;
      margin: 4px 0;
      line-height: 1.5;
      word-break: break-word;
      user-select: text;

      .reply-prefix {
        opacity: 0.58;
      }

      .timestamp-link {
        color: var(--color-primary);
        background: var(--color-primary-bg-for-transparent);
        border-radius: 4px;
        padding: 0 5px;
        margin: 0 1px;
        font-weight: 600;
        font-variant-numeric: tabular-nums;
        cursor: pointer;
        text-decoration: none;

        &:hover {
          text-decoration: underline;
          filter: brightness(1.08);
        }
      }
    }

    .meta {
      display: flex;
      justify-content: space-between;
      align-items: center;
      font-size: 12px;
      opacity: 0.68;

      .actions {
        display: flex;

        a {
          margin-left: 14px;
          cursor: pointer;

          &:hover {
            opacity: 1;
          }

          &.like.liked {
            color: var(--color-primary);
          }
        }
      }
    }
  }

  &.reply {
    padding: 8px 0 0 0;

    &:hover {
      background: unset;
    }

    .avatar {
      height: 28px;
      width: 28px;
      margin-right: 10px;
    }

    .comment-main .content {
      font-size: 14px;
    }
  }
}
</style>
