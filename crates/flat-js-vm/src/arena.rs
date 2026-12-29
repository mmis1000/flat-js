//! The shared arena contains only integers and payload bytes. All links are byte
//! offsets in memory 1. Each imported memory belongs to one worker group.
//! ALLOC protects descriptors and parcels. QUEUE protects waiter transitions.
//! Neither lock is acquired while holding the other.

use crate::mem1::{self, cas, load, store, wake};

const MAGIC: usize = 0;
const ABI: u32 = 0x464a5302;
const GROUP: usize = 4;
const SIZE: usize = 8;
const ALLOC: usize = 12;
const QUEUE: usize = 16;
const FIRST: usize = 20;
const HIGH_WATER: usize = 24;
const FREE_BLOCKS: usize = 28;
const FREE_PARCELS: usize = 32;
const FREE_WAITS: usize = 36;
const HEAD: usize = 40;
const TAIL: usize = 44;
pub const BARRIER: usize = 48;
const SEND_SEQUENCE: usize = 52;
const PAUSE: u32 = 8;

const AGENTS: usize = 64;
const N_AGENTS: usize = 4096;
const ACTIVE: u32 = 1;
const STOPPED: u32 = 2;
const LEFT: u32 = 3;

const BLOCKS: usize = AGENTS + 4 * N_AGENTS;
const N_BLOCKS: usize = 1024;
const BLOCK_SIZE: usize = 32;
const NEXT: usize = 0;
const GEN: usize = 4;
const PREV: usize = 8;
const PINS: usize = 12;
const BASE: usize = 16;
const CAP: usize = 20;
const LEN: usize = 24;
const GROWABLE: usize = 28;

const PARCELS: usize = BLOCKS + N_BLOCKS * BLOCK_SIZE;
const PARCEL_BITS: u32 = 10;
const N_PARCELS: usize = 1 << PARCEL_BITS;
const PARCEL_SIZE: usize = 16;
const LAST_PARCEL_GEN: u32 = i32::MAX as u32 >> PARCEL_BITS;
const RECIPIENT: usize = 8;
const PAYLOAD: usize = 12;

const WAITS: usize = PARCELS + N_PARCELS * PARCEL_SIZE;
const N_WAITS: usize = 2048;
const WAIT_SIZE: usize = 24;
const STATE: usize = 8;
const AGENT: usize = 12;
const BUFFER: usize = 16;
const OFFSET: usize = 20;
pub const PENDING: u32 = 1;
pub const NOTIFIED: u32 = 2;
pub const TIMED_OUT: u32 = 3;
pub const CANCELLED: u32 = 4;
pub const NOTIFIED_LOCAL: u32 = 5;

const DATA: usize = 2 * 65536;
const _: () = assert!(WAITS + N_WAITS * WAIT_SIZE <= DATA);

#[inline]
fn get(at: usize) -> u32 {
    load(at, 4) as u32
}

#[inline]
fn ptr(at: usize) -> usize {
    get(at) as usize
}

#[inline]
fn set(at: usize, value: usize) {
    store(at, 4, value as u64);
}

struct Guard(usize);

fn try_lock(at: usize) -> Option<Guard> {
    if cas(at, 4, 0, 1) == 0 {
        Some(Guard(at))
    } else {
        None
    }
}

fn lock(at: usize) -> Guard {
    while cas(at, 4, 0, 1) != 0 {
        mem1::park(at);
    }
    Guard(at)
}

impl Drop for Guard {
    fn drop(&mut self) {
        set(self.0, 0);
        wake(self.0);
    }
}

// Free slots use their first word as a link, the next word as a generation.
// Retiring rather than wrapping prevents an old handle from naming a new slot.
fn seed(list: usize, start: usize, size: usize, count: usize) {
    for i in (0..count).rev() {
        let slot = start + size * i;
        set(slot + NEXT, ptr(list));
        set(list, slot);
    }
}

fn take(list: usize) -> Option<usize> {
    let slot = ptr(list);
    if slot == 0 {
        return None;
    }
    set(list, ptr(slot + NEXT));
    set(slot + GEN, ptr(slot + GEN) + 1);
    Some(slot)
}

fn recycle(list: usize, slot: usize, last: u32) {
    if get(slot + GEN) != last {
        set(slot + NEXT, ptr(list));
        set(list, slot);
    }
}

/// Called once, on a freshly created, fixed-sized memory. Publish ABI last.
pub fn init(group: u32) -> bool {
    let size = mem1::size();
    if size < DATA || size > u32::MAX as usize || cas(MAGIC, 4, 0, 1) != 0 {
        return false;
    }
    set(GROUP, group as usize);
    set(SIZE, size);
    set(HIGH_WATER, DATA);
    seed(FREE_BLOCKS, BLOCKS, BLOCK_SIZE, N_BLOCKS);
    seed(FREE_PARCELS, PARCELS, PARCEL_SIZE, N_PARCELS);
    seed(FREE_WAITS, WAITS, WAIT_SIZE, N_WAITS);
    set(MAGIC, ABI as usize);
    true
}

fn ready() -> bool {
    mem1::size() >= DATA && get(MAGIC) == ABI && ptr(SIZE) == mem1::size()
}

/// A paused waiter stays in the same FIFO position. Change its physical wait
/// word under QUEUE so parking after the coordinator's signal cannot miss it.
pub fn try_barrier(phase: u32) -> bool {
    let Some(_guard) = try_lock(QUEUE) else {
        return false;
    };
    // Publish a pause before waking waiters and clear it only after all
    // pending wait words can be used for parking again.
    if phase != 0 {
        set(BARRIER, phase as usize);
    }
    let mut at = ptr(HEAD);
    while at != 0 {
        set(
            at + STATE,
            (PENDING | if phase == 0 { 0 } else { PAUSE }) as usize,
        );
        if phase != 0 {
            wake(at + STATE);
        }
        at = ptr(at + NEXT);
    }
    if phase == 0 {
        set(BARRIER, 0);
    }
    wake(BARRIER);
    true
}

/// These reads are only valid with every group member outside the VM.
pub fn image_len() -> usize {
    if !ready() || get(ALLOC) != 0 || get(QUEUE) != 0 || get(BARRIER) == 0 {
        return 0;
    }
    ptr(HIGH_WATER)
}

pub fn restore_group(group: u32, len: usize) -> bool {
    if len < DATA || len != image_len() || len > mem1::size() {
        return false;
    }
    set(GROUP, group as usize);
    // Each restored agent must claim its slot exactly once. Preserve retired IDs.
    for i in 0..N_AGENTS {
        let addr = AGENTS + 4 * i;
        if get(addr) & 3 == ACTIVE {
            set(addr, 0);
        }
    }
    true
}

pub fn parcel(index: usize) -> u64 {
    if index >= N_PARCELS {
        return u64::MAX;
    }
    let slot = PARCELS + index * PARCEL_SIZE;
    let recipient = get(slot + RECIPIENT);
    if recipient == 0 {
        return 0;
    }
    (recipient as u64) << 32 | ((get(slot + GEN) << PARCEL_BITS) as u64 | index as u64)
}

/// The free-list link holds the send order while this parcel is live.
pub fn parcel_order(id: u32) -> u32 {
    parcel_slot(id).map_or(0, |slot| get(slot + NEXT))
}

// Agent IDs are issued monotonically by the coordinator. Never recycle them.
fn agent_slot(id: u32) -> Option<usize> {
    if id == 0 || id as usize > N_AGENTS {
        return None;
    }
    Some(AGENTS + (id as usize - 1) * 4)
}

pub fn attach(group: u32, agent: u32) -> bool {
    ready()
        && get(GROUP) == group
        && agent_slot(agent).is_some_and(|slot| cas(slot, 4, 0, ACTIVE as u64) == 0)
}

pub fn cancelled(agent: u32) -> bool {
    heartbeat(agent) & 3 != ACTIVE
}

/// Bits 0..1 encode the lifecycle. Progress wraps without changing them.
pub fn heartbeat(agent: u32) -> u32 {
    if !ready() {
        return 0;
    }
    agent_slot(agent).map_or(0, get)
}

pub fn beat(agent: u32) {
    let Some(slot) = agent_slot(agent) else {
        return;
    };
    let mut old = heartbeat(agent);
    while old & 3 == ACTIVE {
        let observed = cas(slot, 4, old as u64, old.wrapping_add(4) as u64) as u32;
        if observed == old {
            break;
        }
        old = observed;
    }
}

/// One transferable pin. Its lifetime guarantees the descriptor and its
/// extent cannot be reused. The payload and length need no metadata lock.
#[derive(Debug)]
pub struct Block {
    slot: usize,
    pub base: usize,
    pub max: Option<usize>,
}

fn aligned(n: usize) -> usize {
    (n + 7) & !7
}

pub fn alloc(len: usize, max: Option<usize>) -> Option<Block> {
    let cap = max.unwrap_or(len);
    if !ready() || cap < len || cap > ptr(SIZE) - DATA {
        return None;
    }
    let size = aligned(cap);
    let guard = lock(ALLOC);
    // The gaps in the address-ordered list of reserved extents form the
    // free list. Unlinking a block coalesces its two neighboring gaps.
    let mut base = DATA;
    let mut prev = 0;
    let mut next = ptr(FIRST);
    while next != 0 {
        let start = ptr(next + BASE);
        if size <= start - base {
            break;
        }
        base = start + aligned(ptr(next + CAP));
        prev = next;
        next = ptr(next + NEXT);
    }
    if size > ptr(SIZE) - base {
        return None;
    }
    let slot = take(FREE_BLOCKS)?;
    set(slot + PINS, 1);
    set(slot + PREV, prev);
    set(slot + NEXT, next);
    set(slot + BASE, base);
    set(slot + CAP, cap);
    set(slot + GROWABLE, max.is_some() as usize);
    set(slot + LEN, len);
    set(if prev == 0 { FIRST } else { prev + NEXT }, slot);
    if next != 0 {
        set(next + PREV, slot);
    }
    let end = base + size;
    let high = ptr(HIGH_WATER);
    if end > high {
        set(HIGH_WATER, end);
    }
    drop(guard);

    // The descriptor is reserved but nobody can obtain a pin until the
    // caller receives this Block. Fresh tail pages already contain zeroes.
    for at in (base..end.min(high)).step_by(8) {
        store(at, 8, 0);
    }
    Some(Block { slot, base, max })
}

// Called under ALLOC with an existing, live pin.
fn pin(slot: usize) -> Option<()> {
    let count = get(slot + PINS).checked_add(1)?;
    set(slot + PINS, count as usize);
    Some(())
}

fn release(slot: usize) {
    let count = ptr(slot + PINS) - 1;
    set(slot + PINS, count);
    if count == 0 {
        let prev = ptr(slot + PREV);
        let next = ptr(slot + NEXT);
        set(if prev == 0 { FIRST } else { prev + NEXT }, next);
        if next != 0 {
            set(next + PREV, prev);
        }
        recycle(FREE_BLOCKS, slot, u32::MAX);
    }
}

impl Drop for Block {
    fn drop(&mut self) {
        let _guard = lock(ALLOC);
        release(self.slot);
    }
}

fn totals() -> (usize, usize) {
    let mut slot = ptr(FIRST);
    let mut logical = 0;
    let mut capacity = 0;
    while slot != 0 {
        logical += ptr(slot + LEN);
        capacity += ptr(slot + CAP);
        slot = ptr(slot + NEXT);
    }
    (logical, capacity)
}

pub fn try_stats() -> Option<(usize, usize)> {
    if !ready() {
        return Some((0, 0));
    }
    let _guard = try_lock(ALLOC)?;
    Some(totals())
}

pub fn reserved() -> usize {
    if !ready() {
        return 0;
    }
    let _guard = lock(ALLOC);
    totals().1
}

pub fn live() -> usize {
    if !ready() {
        return 0;
    }
    let _guard = lock(ALLOC);
    totals().0
}

impl Block {
    /// The parent stays suspended with a live pin until the child acknowledges.
    pub fn inherit(&self) {
        let _guard = lock(ALLOC);
        pin(self.slot).expect("overflow of inherited pins");
    }
    pub fn key(&self) -> u64 {
        (get(self.slot + GEN) as u64) << 32 | self.slot as u64
    }

    pub fn len(&self) -> usize {
        ptr(self.slot + LEN)
    }

    pub fn capacity(&self) -> usize {
        ptr(self.slot + CAP)
    }

    pub fn grow(&self, new: usize) -> bool {
        if !self.max.is_some_and(|max| new <= max) {
            return false;
        }
        let mut old = self.len();
        while new > old {
            let observed = cas(self.slot + LEN, 4, old as u64, new as u64) as usize;
            if observed == old {
                return true;
            }
            old = observed;
        }
        new == old
    }

    pub fn send(&self, recipient: u32) -> Option<u32> {
        let destination = agent_slot(recipient)?;
        let _guard = lock(ALLOC);
        // A worker can receive a parcel while still starting up.
        if get(destination) & 3 >= STOPPED || ptr(FREE_PARCELS) == 0 {
            return None;
        }
        pin(self.slot)?;
        let parcel = take(FREE_PARCELS).unwrap();
        // Retiring every slot at LAST_PARCEL_GEN bounds all sends below 2^31.
        let sequence = ptr(SEND_SEQUENCE) + 1;
        set(SEND_SEQUENCE, sequence);
        set(parcel + NEXT, sequence);
        set(parcel + RECIPIENT, recipient as usize);
        set(parcel + PAYLOAD, self.slot);
        let index = (parcel - PARCELS) / PARCEL_SIZE;
        Some(get(parcel + GEN) << PARCEL_BITS | index as u32)
    }
}

fn parcel_slot(id: u32) -> Option<usize> {
    let index = id as usize & (N_PARCELS - 1);
    let slot = PARCELS + index * PARCEL_SIZE;
    (get(slot + GEN) == id >> PARCEL_BITS && get(slot + RECIPIENT) != 0).then_some(slot)
}

fn consume(parcel: usize) -> usize {
    let slot = ptr(parcel + PAYLOAD);
    set(parcel + RECIPIENT, 0);
    recycle(FREE_PARCELS, parcel, LAST_PARCEL_GEN);
    slot
}

/// Transfer the parcel's pin directly to the receiver.
pub fn receive(id: u32, agent: u32) -> Option<Block> {
    if !ready() {
        return None;
    }
    let _guard = lock(ALLOC);
    let parcel = parcel_slot(id)?;
    if get(parcel + RECIPIENT) != agent || cancelled(agent) {
        return None;
    }
    let slot = consume(parcel);
    Some(Block {
        slot,
        base: ptr(slot + BASE),
        max: (get(slot + GROWABLE) != 0).then(|| ptr(slot + CAP)),
    })
}

pub fn drop_parcel(id: u32) {
    if ready() {
        let _guard = lock(ALLOC);
        if let Some(slot) = parcel_slot(id) {
            release(consume(slot));
        }
    }
}

pub fn try_drop_parcel(id: u32) -> bool {
    if !ready() {
        return true;
    }
    let Some(_guard) = try_lock(ALLOC) else {
        return false;
    };
    if let Some(slot) = parcel_slot(id) {
        release(consume(slot));
    }
    true
}

// One list preserves FIFO at every location. A pending wait owns a pin, so
// (descriptor, byte offset) is stable even across collection and SAB.grow.
// Int32 and BigInt64 waiters at the same byte offset deliberately match.
#[derive(Debug)]
pub struct Wait {
    slot: usize,
    // Drops after Wait::drop has released the queue lock.
    _pin: Block,
}

fn finish(slot: usize, prev: usize, next: usize, state: u32) {
    set(if prev == 0 { HEAD } else { prev + NEXT }, next);
    if next == 0 {
        set(TAIL, prev);
    }
    set(slot + STATE, state as usize);
    wake(slot + STATE);
}

// Caller holds QUEUE. The predicate only reads waiter metadata.
fn complete(state: u32, max: u32, local: u32, matches: impl Fn(usize) -> bool) -> u32 {
    let mut count = 0;
    let mut prev = 0;
    let mut slot = ptr(HEAD);
    while slot != 0 && count < max {
        let next = ptr(slot + NEXT);
        if matches(slot) {
            let terminal = if local != 0 && get(slot + AGENT) == local {
                NOTIFIED_LOCAL
            } else {
                state
            };
            finish(slot, prev, next, terminal);
            count += 1;
        } else {
            prev = slot;
        }
        slot = next;
    }
    count
}

impl Block {
    fn witness(&self, at: usize, width: usize, expected: u64) -> bool {
        matches!(width, 4 | 8)
            && at % width == 0
            && at.checked_add(width).is_some_and(|end| end <= self.len())
            && load(self.base + at, width) == expected
    }

    /// The immediate asynchronous timeout still observes the value under
    /// the same critical section as notify.
    pub fn matches(&self, at: usize, width: usize, expected: u64) -> bool {
        let _guard = lock(QUEUE);
        self.witness(at, width, expected)
    }

    /// Ok(None) is a mismatching value. Err means cancellation or exhaustion.
    pub fn wait(
        &self,
        at: usize,
        width: usize,
        expected: u64,
        agent: u32,
    ) -> Result<Option<Wait>, ()> {
        let pin = {
            let _guard = lock(ALLOC);
            pin(self.slot).ok_or(())?;
            Block {
                slot: self.slot,
                base: self.base,
                max: self.max,
            }
        };
        let _guard = lock(QUEUE);
        if cancelled(agent) {
            return Err(());
        }
        if !self.witness(at, width, expected) {
            return Ok(None);
        }
        let slot = take(FREE_WAITS).ok_or(())?;
        set(slot + NEXT, 0);
        set(slot + AGENT, agent as usize);
        set(slot + BUFFER, self.slot);
        set(slot + OFFSET, at);
        set(
            slot + STATE,
            (PENDING | if get(BARRIER) != 0 { PAUSE } else { 0 }) as usize,
        );
        let tail = ptr(TAIL);
        set(if tail == 0 { HEAD } else { tail + NEXT }, slot);
        set(TAIL, slot);
        Ok(Some(Wait { slot, _pin: pin }))
    }

    #[cfg(test)]
    pub fn notify(&self, at: usize, max: u32) -> u32 {
        self.notify_from(at, max, 0)
    }

    pub fn notify_from(&self, at: usize, max: u32, agent: u32) -> u32 {
        let _guard = lock(QUEUE);
        complete(NOTIFIED, max, agent, |w| {
            ptr(w + BUFFER) == self.slot && ptr(w + OFFSET) == at
        })
    }
}

impl Wait {
    /// Pass this byte address to the host only while it owns this Wait.
    pub fn address(&self) -> usize {
        self.slot + STATE
    }

    pub fn key(&self) -> u64 {
        (get(self.slot + GEN) as u64) << 32 | self.slot as u64
    }

    pub fn state(&self) -> u32 {
        get(self.address()) & !PAUSE
    }

    pub fn timeout(&self) {
        let _guard = lock(QUEUE);
        if self.state() == PENDING {
            complete(TIMED_OUT, 1, 0, |w| w == self.slot);
        }
    }
}

impl Drop for Wait {
    fn drop(&mut self) {
        let _guard = lock(QUEUE);
        if self.state() == PENDING {
            complete(CANCELLED, 1, 0, |w| w == self.slot);
        }
        recycle(FREE_WAITS, self.slot, u32::MAX);
    }
}

fn stop(agent: u32, slot: usize) {
    let mut old = get(slot);
    while old & 3 < STOPPED {
        let observed = cas(slot, 4, old as u64, STOPPED as u64) as u32;
        if observed == old {
            break;
        }
        old = observed;
    }
    if old == LEFT {
        return;
    }
    complete(CANCELLED, u32::MAX, 0, |w| get(w + AGENT) == agent);
}

/// Coordinator entry point, including on a browser UI thread. A false
/// result asks the host to schedule another attempt instead of parking.
pub fn try_cancel(agent: u32) -> bool {
    let Some(slot) = agent_slot(agent) else {
        return true;
    };
    if !ready() {
        return true;
    }
    let Some(_guard) = try_lock(QUEUE) else {
        return false;
    };
    stop(agent, slot);
    true
}

/// Atomically cancel an agent that has not attached yet (0 -> LEFT) and release
/// any parcels addressed to it. Returns 1 if cancelled as unattached, 0 if it
/// already attached or left, and -1 if the allocator lock is busy.
pub fn try_cancel_unattached(agent: u32) -> i32 {
    let Some(slot) = agent_slot(agent) else {
        return 1;
    };
    if !ready() {
        return 1;
    }
    let Some(_guard) = try_lock(ALLOC) else {
        return -1;
    };
    if cas(slot, 4, 0, LEFT as u64) != 0 {
        return 0;
    }
    for i in 0..N_PARCELS {
        let parcel = PARCELS + i * PARCEL_SIZE;
        if get(parcel + RECIPIENT) == agent {
            release(consume(parcel));
        }
    }
    1
}

pub fn cancel(agent: u32) {
    let Some(slot) = agent_slot(agent) else {
        return;
    };
    if ready() {
        let _guard = lock(QUEUE);
        stop(agent, slot);
    }
}

pub fn leave(agent: u32) {
    let Some(slot) = agent_slot(agent) else {
        return;
    };
    if !ready() {
        return;
    }
    cancel(agent);
    let guard = lock(ALLOC);
    for i in 0..N_PARCELS {
        let parcel = PARCELS + i * PARCEL_SIZE;
        if get(parcel + RECIPIENT) == agent {
            release(consume(parcel));
        }
    }
    drop(guard);
    // Visible to the supervisor only after our last shared lock is released.
    set(slot, LEFT as usize);
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use std::sync::{Barrier, Mutex, MutexGuard};
    use std::thread;

    static EXCLUSIVE: Mutex<()> = Mutex::new(());
    const SPACE: usize = 65536;

    fn fresh() -> MutexGuard<'static, ()> {
        let guard = EXCLUSIVE.lock().unwrap_or_else(|e| e.into_inner());
        mem1::reset(DATA + SPACE);
        assert!(init(7));
        assert!(!init(8));
        assert!(!attach(8, 1));
        assert!(attach(7, 1));
        assert!(!attach(7, 1));
        guard
    }

    #[test]
    fn checkpoint_wakeup_keeps_fifo_and_cannot_lose_a_late_wait() {
        let _scope = fresh();
        let b = alloc(16, None).unwrap();
        let first = b.wait(0, 4, 0, 1).unwrap().unwrap();
        assert!(try_barrier(1));
        assert_eq!(first.state(), PENDING);
        assert_eq!(get(first.address()), PENDING | PAUSE);
        let next = b.wait(0, 8, 0, 1).unwrap().unwrap();
        assert_eq!(get(next.address()), PENDING | PAUSE);
        assert_eq!(b.notify(0, 1), 1);
        assert_eq!(first.state(), NOTIFIED);
        assert!(try_barrier(2));
        assert_eq!(image_len(), DATA + 16);
        assert!(try_barrier(0));
        assert_eq!(get(next.address()), PENDING);
        assert_eq!(b.notify(0, 1), 1);
    }

    #[test]
    fn extent_coalescing_and_reuse() {
        let _scope = fresh();
        assert!(alloc(usize::MAX, None).is_none());
        assert!(alloc(4, Some(3)).is_none());
        let a = alloc(7, None).unwrap();
        let b = alloc(8, Some(11)).unwrap();
        let c = alloc(SPACE - 24, None).unwrap();
        assert_eq!(b.base, DATA + 8);
        assert_eq!(c.base, DATA + 24);
        assert!(alloc(1, None).is_none());
        assert_eq!(reserved(), SPACE - 6);
        assert_eq!(live(), SPACE - 9);
        assert!(!a.grow(7));
        assert!(!b.grow(12));
        assert!(b.grow(11));
        assert!(b.grow(11));
        assert!(!b.grow(10));
        store(b.base, 8, u64::MAX);
        store(b.base + 8, 1, 123);
        let key = b.key();
        drop(a);
        drop(b);
        let d = alloc(0, Some(24)).unwrap();
        assert_ne!(key, d.key());
        assert_eq!(d.base, DATA);
        assert!(d.grow(24));
        assert_eq!(load(d.base + 8, 8), 0);
        assert_eq!(load(d.base + 16, 8), 0);
        drop(c);
        drop(d);
        assert_eq!(live(), 0);
        assert_eq!(reserved(), 0);
        assert!(alloc(SPACE, None).is_some());
    }

    #[test]
    fn single_use_delivery_and_retirement() {
        let _scope = fresh();
        let b = alloc(40, Some(64)).unwrap();
        let key = b.key();
        let sent = b.send(2).unwrap();
        let cancelled_parcel = b.send(3).unwrap();
        drop(b);
        leave(1);
        assert!(attach(7, 3));
        assert!(receive(sent, 3).is_none());
        assert!(receive(sent, 2).is_none());
        assert!(attach(7, 2));
        let alias = receive(sent, 2).unwrap();
        assert_eq!(key, alias.key());
        assert_eq!(alias.max, Some(64));
        assert_eq!(alias.capacity(), 64);
        assert!(alias.send(1).is_none());
        assert!(receive(sent, 2).is_none());
        let second = alias.send(2).unwrap();
        assert_ne!(sent, second);
        drop_parcel(sent);
        assert!(receive(second, 2).is_some());
        drop(alias);
        assert_eq!(reserved(), 64);
        leave(3);
        assert!(receive(cancelled_parcel, 3).is_none());
        assert_eq!(reserved(), 0);
        let first = ptr(FREE_BLOCKS);
        set(first + GEN, u32::MAX as usize - 1);
        let last = alloc(0, Some(0)).unwrap();
        assert!(last.grow(0));
        let parcel = ptr(FREE_PARCELS);
        set(parcel + GEN, LAST_PARCEL_GEN as usize - 1);
        let id = last.send(2).unwrap();
        assert!(id <= i32::MAX as u32);
        drop_parcel(id);
        drop_parcel(id);
        drop(last);
        assert_ne!(ptr(FREE_PARCELS), parcel);
        assert_ne!(ptr(FREE_BLOCKS), first);
    }

    #[test]
    fn fifo_by_byte_offset_and_wait_lifetime() {
        let _scope = fresh();
        assert!(attach(7, 2));
        let b = alloc(16, None).unwrap();
        store(b.base, 8, 1 << 32);
        assert!(!b.matches(0, 8, 0));
        assert!(b.wait(0, 8, 0, 1).unwrap().is_none());
        let first = b.wait(0, 4, 0, 1).unwrap().unwrap();
        let other = b.wait(8, 4, 0, 2).unwrap().unwrap();
        let second = b.wait(0, 8, 1 << 32, 2).unwrap().unwrap();
        assert_eq!(b.notify(0, 0), 0);
        assert_eq!(b.notify(0, 1), 1);
        assert_eq!(first.state(), NOTIFIED);
        first.timeout();
        assert_eq!(first.state(), NOTIFIED);
        assert_eq!(second.state(), PENDING);
        let old = first.key();
        let address = first.address();
        drop(first);
        let replacement = b.wait(0, 4, 0, 1).unwrap().unwrap();
        assert_eq!(address, replacement.address());
        assert_ne!(replacement.key(), old);
        other.timeout();
        assert_eq!(other.state(), TIMED_OUT);
        assert_eq!(b.notify(8, 5), 0);
        {
            let _guard = lock(QUEUE);
            assert!(!try_cancel(1));
        }
        assert_eq!(replacement.state(), PENDING);
        assert!(try_cancel(1));
        assert_eq!(replacement.state(), CANCELLED);
        assert!(b.wait(0, 4, 0, 1).is_err());
        assert_eq!(b.notify(0, 10), 1);
        assert_eq!(second.state(), NOTIFIED);
        drop(b);
        assert_eq!(reserved(), 16);
        drop((other, second, replacement));
        assert_eq!(reserved(), 0);
    }

    #[test]
    fn table_exhaustion_releases_every_pin() {
        let _scope = fresh();
        let blocks: Vec<_> = (0..N_BLOCKS).map(|_| alloc(0, None).unwrap()).collect();
        assert!(alloc(0, None).is_none());
        drop(blocks);
        let b = alloc(8, None).unwrap();
        let parcels: Vec<_> = (0..N_PARCELS).map(|_| b.send(1).unwrap()).collect();
        assert!(b.send(1).is_none());
        for id in parcels {
            drop_parcel(id);
        }
        let waits: Vec<_> = (0..N_WAITS)
            .map(|_| b.wait(0, 4, 0, 1).unwrap().unwrap())
            .collect();
        assert!(b.wait(0, 4, 0, 1).is_err());
        assert_eq!(b.notify(0, u32::MAX), N_WAITS as u32);
        drop(waits);
        drop(b);
        assert_eq!(reserved(), 0);
    }

    #[test]
    fn concurrent_growth_allocations_and_parcels() {
        let _scope = fresh();
        let common = alloc(0, Some(128)).unwrap();
        let barrier = Barrier::new(4);
        thread::scope(|s| {
            for i in 0..4 {
                let common = &common;
                let barrier = &barrier;
                s.spawn(move || {
                    barrier.wait();
                    common.grow(32 * (i + 1));
                    for j in 0..160 {
                        let first = alloc(8 + (i + j) % 31, None).unwrap();
                        assert_eq!(load(first.base, 8), 0);
                        let marker = (1 + i * 160 + j) as u64;
                        store(first.base, 8, marker);
                        let id = first.send(1).unwrap();
                        drop(first);
                        let second = receive(id, 1).unwrap();
                        assert_eq!(load(second.base, 8), marker);
                    }
                });
            }
        });
        assert_eq!(common.len(), 128);
        assert_eq!(reserved(), 128);
        drop(common);
        assert_eq!(reserved(), 0);
    }

    #[test]
    fn timeout_and_notify_have_one_winner() {
        let _scope = fresh();
        let b = alloc(8, None).unwrap();
        for _ in 0..30 {
            let waiter = b.wait(0, 4, 0, 1).unwrap().unwrap();
            let barrier = Barrier::new(2);
            thread::scope(|s| {
                let t = s.spawn(|| {
                    barrier.wait();
                    waiter.timeout();
                });
                barrier.wait();
                let n = b.notify(0, 1);
                t.join().unwrap();
                assert_eq!(waiter.state(), if n == 0 { TIMED_OUT } else { NOTIFIED });
            });
        }
    }

    #[test]
    fn supervisor_never_parks_or_revives_a_departed_agent() {
        let _scope = fresh();
        assert_eq!(heartbeat(2), 0);
        beat(2);
        assert_eq!(heartbeat(2), 0);
        assert_eq!(heartbeat(1), ACTIVE);
        beat(1);
        assert_eq!(heartbeat(1), ACTIVE + 4);
        assert!(!cancelled(1));
        let b = alloc(8, Some(16)).unwrap();
        let parcel = b.send(1).unwrap();
        drop(b);
        {
            let _guard = lock(ALLOC);
            assert_eq!(try_stats(), None);
            assert!(!try_drop_parcel(parcel));
        }
        assert_eq!(try_stats(), Some((8, 16)));
        assert!(try_drop_parcel(parcel));
        assert_eq!(try_stats(), Some((0, 0)));
        assert!(try_cancel(1));
        beat(1);
        assert_eq!(heartbeat(1), STOPPED);
        leave(1);
        assert!(try_cancel(1));
        beat(1);
        assert_eq!(heartbeat(1), LEFT);
        assert!(!attach(7, 1));
    }

    #[test]
    fn local_and_remote_notifications_use_the_same_fifo() {
        let _scope = fresh();
        assert!(attach(7, 2));
        let b = alloc(8, None).unwrap();
        let remote = b.wait(0, 4, 0, 2).unwrap().unwrap();
        let local = b.wait(0, 4, 0, 1).unwrap().unwrap();
        assert_eq!(b.notify_from(0, 1, 1), 1);
        assert_eq!(remote.state(), NOTIFIED);
        assert_eq!(local.state(), PENDING);
        assert_eq!(b.notify_from(0, 1, 1), 1);
        assert_eq!(local.state(), NOTIFIED_LOCAL);
    }

    #[test]
    fn local_aliases_share_one_charge_and_wait_pins_outlive_wrappers() {
        use crate::{
            agents::{self, Bytes},
            parallel,
        };
        let _scope = fresh();
        assert_eq!(parallel::vm_arena_attach(7, 2), 1);
        let first = Bytes::shared(8, Some(32)).unwrap();
        let Bytes::Parallel(owner) = &first else {
            panic!("expected an arena owner")
        };
        let (mut second, max) = parallel::receive(owner.send(2).unwrap()).unwrap();
        assert_eq!(max, Some(32));
        assert!(first.is_same(&second));
        assert_eq!(parallel::charged(), 32);
        second.write(0, 8, 0x0123456789abcdef);
        assert_eq!(first.read(4, 4), 0x01234567);
        assert_eq!(second.compare_exchange(2, 2, 0x89ab, 0xffff), 0x89ab);
        second.write(1, 1, 0x21);
        assert_eq!(first.read(0, 8), 0x01234567ffff21ef);
        assert!(second.grow(16));
        assert_eq!(first.len(), 16);
        assert!(parallel::enqueue(owner, 1, 8, 10., 0, 4));
        assert!(parallel::enqueue(owner, 2, 8, 20., 0, 4));
        assert_eq!(parallel::notify(owner, 8, 1), (1, vec![1]));
        drop((first, second));
        assert_eq!(parallel::charged(), 32);
        assert_eq!(parallel::poll(19.), 0);
        assert_eq!(parallel::poll(20.), 1);
        assert_eq!(agents::next_ended(0, true), Some((2, true)));
        assert_eq!(parallel::charged(), 0);
        assert_eq!(reserved(), 0);
        parallel::leave();
        assert_eq!(heartbeat(2), LEFT);
    }
}
