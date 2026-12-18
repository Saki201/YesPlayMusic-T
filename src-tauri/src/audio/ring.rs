//! 实时音频无锁单生产者单消费者（SPSC）环形缓冲区。
//!
//! 生产者（解码线程）只写 `head`，消费者（WASAPI 渲染回调线程）只写 `tail`；
//! 两者均不持有互斥锁，也不触发任何堆内存分配，满足 ARCHITECTURE.md 6.2 节实时边界要求。

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicUsize, Ordering};

pub struct SpscRing {
    buf: Box<[UnsafeCell<f32>]>,
    head: AtomicUsize,
    tail: AtomicUsize,
}

// SAFETY: SPSC 协议严格保证仅由唯一解码线程写 [tail..head) 之外的槽位，
// 仅由唯一渲染线程读 [tail..head) 之内的槽位，并通过 Acquire/Release 建立 happens-before。
unsafe impl Send for SpscRing {}
unsafe impl Sync for SpscRing {}

impl SpscRing {
    /// 创建容量为 `min_samples` 向上取 2 的幂（至少 1024）的环形缓冲。
    pub fn new(min_samples: usize) -> Self {
        let cap = min_samples.max(1024).next_power_of_two();
        let samples = vec![0.0f32; cap].into_boxed_slice();
        // UnsafeCell<f32> 与 f32 布局一致，保留切片长度并一次性移交所有权。
        let buf = unsafe { Box::from_raw(Box::into_raw(samples) as *mut [UnsafeCell<f32>]) };
        Self {
            buf,
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
        }
    }

    pub fn capacity(&self) -> usize {
        self.buf.len()
    }

    pub fn available_read(&self) -> usize {
        let head = self.head.load(Ordering::Acquire);
        let tail = self.tail.load(Ordering::Acquire);
        head.wrapping_sub(tail)
    }

    /// 仅在消费者暂停或停止期间清空缓冲（例如 Seek / Dispose）。
    pub fn clear(&self) {
        let head = self.head.load(Ordering::Acquire);
        self.tail.store(head, Ordering::Release);
    }

    /// 生产者写入样本切片，返回实际写入样本数。
    pub fn push_slice(&self, src: &[f32]) -> usize {
        let head = self.head.load(Ordering::Relaxed);
        let tail = self.tail.load(Ordering::Acquire);
        let free = self.capacity() - head.wrapping_sub(tail);
        let count = src.len().min(free);
        if count == 0 {
            return 0;
        }
        let offset = head & (self.capacity() - 1);
        let first = count.min(self.capacity() - offset);
        // 仅写空闲区，跨尾部时分两段。发布 head 前消费者不可见。
        let dst = self.buf.as_ptr().cast::<f32>().cast_mut();
        unsafe {
            std::ptr::copy_nonoverlapping(src.as_ptr(), dst.add(offset), first);
            if first < count {
                std::ptr::copy_nonoverlapping(src.as_ptr().add(first), dst, count - first);
            }
        }
        self.head.store(head.wrapping_add(count), Ordering::Release);
        count
    }

    /// 消费者读取样本切片，返回实际读取样本数（无锁、零分配）。
    pub fn pop_slice(&self, dst: &mut [f32]) -> usize {
        let tail = self.tail.load(Ordering::Relaxed);
        let head = self.head.load(Ordering::Acquire);
        let avail = head.wrapping_sub(tail);
        let count = dst.len().min(avail);
        if count == 0 {
            return 0;
        }
        let offset = tail & (self.capacity() - 1);
        let first = count.min(self.capacity() - offset);
        // 仅复制已发布的样本，发布 tail 前生产者不会重用这两段。
        let src = self.buf.as_ptr().cast::<f32>();
        unsafe {
            std::ptr::copy_nonoverlapping(src.add(offset), dst.as_mut_ptr(), first);
            if first < count {
                std::ptr::copy_nonoverlapping(src, dst.as_mut_ptr().add(first), count - first);
            }
        }
        self.tail.store(tail.wrapping_add(count), Ordering::Release);
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spsc_wraparound_preserves_exact_sample_order() {
        let ring = SpscRing::new(1024);
        assert_eq!(ring.capacity(), 1024);
        let input: Vec<_> = (0..1700).map(|i| i as f32).collect();
        let mut dst = [-1.0; 1025];
        assert_eq!(ring.push_slice(&input[..900]), 900);
        assert_eq!(ring.pop_slice(&mut dst[..500]), 500);
        assert_eq!(ring.push_slice(&input[900..]), 624);
        assert_eq!(ring.push_slice(&[0.0]), 0);
        assert_eq!(ring.pop_slice(&mut dst), 1024);
        assert_eq!(&dst[..1024], &input[500..1524]);
        assert_eq!(dst[1024], -1.0);
        assert_eq!(ring.pop_slice(&mut dst), 0);
    }

    #[test]
    fn concurrent_batches_preserve_order() {
        let ring = SpscRing::new(1024);
        let input: Vec<_> = (0..65537).map(|i| i as f32).collect();
        let mut output = vec![0.0; input.len()];
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                for mut chunk in input.chunks(257) {
                    while !chunk.is_empty() {
                        assert!(std::time::Instant::now() < deadline);
                        chunk = &chunk[ring.push_slice(chunk)..];
                    }
                }
            });
            for mut chunk in output.chunks_mut(173) {
                while !chunk.is_empty() {
                    assert!(std::time::Instant::now() < deadline);
                    let n = ring.pop_slice(chunk);
                    chunk = &mut chunk[n..];
                }
            }
        });
        assert_eq!(output, input);
    }
}
