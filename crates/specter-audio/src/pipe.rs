//! Single producer and single consumer. Keep allocation, freeing, logging,
//! scene work and locks out of the endpoint callback.
use std::{
    cell::UnsafeCell,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::*},
    },
};
struct Ring<T> {
    slots: Box<[UnsafeCell<Option<T>>]>,
    write: AtomicUsize,
    read: AtomicUsize,
}
// SAFETY: exactly one non-cloneable endpoint can advance each index. A slot
// is handed to the other thread only by a release followed by an acquire.
unsafe impl<T: Send> Sync for Ring<T> {}
pub struct Writer<T>(Arc<Ring<T>>);
pub struct Reader<T>(Arc<Ring<T>>);
pub fn ring<T>(capacity: usize) -> (Writer<T>, Reader<T>) {
    let r = Arc::new(Ring {
        slots: (0..=capacity).map(|_| UnsafeCell::new(None)).collect(),
        write: 0.into(),
        read: 0.into(),
    });
    (Writer(r.clone()), Reader(r))
}
impl<T> Writer<T> {
    pub fn push(&mut self, value: T) -> Result<(), T> {
        let r = &self.0;
        let head = r.write.load(Relaxed);
        let next = (head + 1) % r.slots.len();
        if next == r.read.load(Acquire) {
            return Err(value);
        }
        // SAFETY: this empty slot belongs only to the producer.
        unsafe { *r.slots[head].get() = Some(value) }
        r.write.store(next, Release);
        Ok(())
    }
}
impl<T> Reader<T> {
    pub fn connected(&self) -> bool {
        Arc::strong_count(&self.0) > 1
    }
    pub fn pop(&mut self) -> Option<T> {
        let r = &self.0;
        let tail = r.read.load(Relaxed);
        if tail == r.write.load(Acquire) {
            return None;
        }
        // SAFETY: the published slot belongs only to the consumer.
        let v = unsafe { (*r.slots[tail].get()).take() };
        r.read.store((tail + 1) % r.slots.len(), Release);
        v
    }
}
