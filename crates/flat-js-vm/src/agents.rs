//! What the VMs of one instance share: the memory of `SharedArrayBuffer`, and who waits for a change in it.
//! Cooperative VMs run in turns. Parallel VMs share only arena offsets.

use core::cell::{RefCell, UnsafeCell};
use core::ops::{Deref, DerefMut};
use std::rc::Rc;

/// The memory of a buffer. That of a shared one belongs to all buffer objects for it, in any VM.
pub enum Bytes {
    Own(Vec<u8>),
    Shared(Rc<UnsafeCell<Vec<u8>>>),
    #[cfg(feature = "parallel")]
    Parallel(Rc<crate::parallel::Owner>),
}

impl Bytes {
    pub fn shared(len: usize, max: Option<usize>) -> Option<Self> {
        #[cfg(feature = "parallel")]
        if crate::parallel::active() {
            if !crate::limits::has_memory(max.unwrap_or(len)) {
                return None;
            }
            let Some(block) = crate::arena::alloc(len, max) else {
                crate::limits::request_collection();
                return None;
            };
            return crate::parallel::own(block);
        }
        let _ = max;
        Some(Self::new(vec![0; len], true))
    }
    pub fn is_parallel(&self) -> bool {
        #[cfg(feature = "parallel")]
        if let Self::Parallel(_) = self {
            return true;
        }
        false
    }
    pub fn len(&self) -> usize {
        #[cfg(feature = "parallel")]
        if let Self::Parallel(b) = self {
            return b.len();
        }
        self.deref().len()
    }
    pub fn grow(&mut self, n: usize) -> bool {
        #[cfg(feature = "parallel")]
        if let Self::Parallel(b) = self {
            return b.grow(n);
        }
        if n < self.len() {
            return false;
        }
        self.resize(n, 0);
        true
    }
    pub fn read(&self, at: usize, width: usize) -> u64 {
        #[cfg(feature = "parallel")]
        if let Self::Parallel(b) = self {
            assert!(at.checked_add(width).is_some_and(|end| end <= b.len()));
            return crate::mem1::load(b.base + at, width);
        }
        let mut out = [0; 8];
        out[..width].copy_from_slice(&self[at..at + width]);
        u64::from_le_bytes(out)
    }
    pub fn write(&mut self, at: usize, width: usize, value: u64) {
        #[cfg(feature = "parallel")]
        if let Self::Parallel(b) = self {
            assert!(at.checked_add(width).is_some_and(|end| end <= b.len()));
            return crate::mem1::store(b.base + at, width, value);
        }
        self[at..at + width].copy_from_slice(&value.to_le_bytes()[..width])
    }
    pub fn matches(&self, at: usize, width: usize, expected: u64) -> bool {
        #[cfg(feature = "parallel")]
        if let Self::Parallel(b) = self {
            return b.matches(at, width, expected);
        }
        self.read(at, width) == expected
    }
    pub fn compare_exchange(&mut self, at: usize, width: usize, old: u64, new: u64) -> u64 {
        #[cfg(feature = "parallel")]
        if let Self::Parallel(b) = self {
            assert!(at.checked_add(width).is_some_and(|end| end <= b.len()));
            return crate::mem1::cas(b.base + at, width, old, new);
        }
        let v = self.read(at, width);
        if v == old & (u64::MAX >> (64 - width * 8)) {
            self.write(at, width, new)
        }
        v
    }
    pub fn copy_out(&self, start: usize, dst: &mut [u8]) {
        if self.is_parallel() {
            for (i, x) in dst.iter_mut().enumerate() {
                *x = self.read(start + i, 1) as u8;
            }
        } else {
            dst.copy_from_slice(&self[start..start + dst.len()])
        }
    }
    pub fn copy_in(&mut self, start: usize, src: &[u8]) {
        if self.is_parallel() {
            for (i, x) in src.iter().enumerate() {
                self.write(start + i, 1, *x as u64);
            }
        } else {
            self[start..start + src.len()].copy_from_slice(src)
        }
    }
    pub fn new(data: Vec<u8>, is_shared: bool) -> Bytes {
        if is_shared {
            Bytes::Shared(Rc::new(UnsafeCell::new(data)))
        } else {
            Bytes::Own(data)
        }
    }

    pub fn clone_shared(&self) -> Option<Bytes> {
        match self {
            Bytes::Shared(data) => Some(Bytes::Shared(data.clone())),
            #[cfg(feature = "parallel")]
            Bytes::Parallel(owner) => Some(Bytes::Parallel(owner.clone())),
            Bytes::Own(_) => None,
        }
    }

    /// Whether another VM has it as well, or something waits for a change
    pub fn is_used_elsewhere(&self) -> bool {
        self.is_parallel() || matches!(self, Bytes::Shared(data) if Rc::strong_count(data) > 1)
    }

    /// Whether these are the same bytes, not only equal ones
    pub fn is_same(&self, other: &Bytes) -> bool {
        match (self, other) {
            #[cfg(feature = "parallel")]
            (Bytes::Parallel(a), Bytes::Parallel(b)) => Rc::ptr_eq(a, b),
            (Bytes::Shared(a), Bytes::Shared(b)) => Rc::ptr_eq(a, b),
            _ => core::ptr::eq(self, other),
        }
    }

    pub fn take(&mut self) -> Vec<u8> {
        core::mem::take(&mut **self)
    }
}

impl Deref for Bytes {
    type Target = Vec<u8>;
    #[inline(always)]
    fn deref(&self) -> &Vec<u8> {
        match self {
            Bytes::Own(data) => data,
            // SAFETY: there is one thread, and nobody keeps a reference while other code of a VM runs
            Bytes::Shared(data) => unsafe { &*data.get() },
            #[cfg(feature = "parallel")]
            Bytes::Parallel(_) => panic!("shared memory requires an explicit read"),
        }
    }
}

impl DerefMut for Bytes {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut Vec<u8> {
        match self {
            Bytes::Own(data) => data,
            // SAFETY: as above
            Bytes::Shared(data) => unsafe { &mut *data.get() },
            #[cfg(feature = "parallel")]
            Bytes::Parallel(_) => panic!("shared memory requires an explicit write"),
        }
    }
}

struct Waiter {
    memory: Rc<UnsafeCell<Vec<u8>>>,
    at: usize,
    agent: u32,
    /// The number of a `waitAsync` call. 0 is for `wait`, which stops its agent.
    id: u32,
    /// In milliseconds of the clock of the host
    deadline: f64,
}

#[derive(Default)]
struct Agents {
    /// The oldest first
    waiters: Vec<Waiter>,
    /// The waits that ended, whose agents don't know yet: the agent, the number of the call, and whether time ran out
    ended: Vec<(u32, u32, bool)>,
    /// Buffers that the host moves between VMs
    parcels: Vec<Option<(Rc<UnsafeCell<Vec<u8>>>, Option<usize>)>>,
}

thread_local! {
    static AGENTS: RefCell<Agents> = RefCell::new(Agents::default());
}

fn with<T>(f: impl FnOnce(&mut Agents) -> T) -> T {
    AGENTS.with(|a| f(&mut a.borrow_mut()))
}

pub fn wait(memory: &Bytes, at: usize, agent: u32, id: u32, deadline: f64) {
    if let Bytes::Shared(memory) = memory {
        let deadline = if deadline.is_nan() { f64::INFINITY } else { deadline };
        with(|a| {
            a.waiters.push(Waiter {
                memory: memory.clone(),
                at,
                agent,
                id,
                deadline,
            })
        });
    }
}

/// Wakes up to `max` waiters. Returns how many, and the calls of `waitAsync` of this agent, which it finishes itself.
pub fn notify(memory: &Bytes, at: usize, agent: u32, max: f64) -> (u32, Vec<u32>) {
    #[cfg(feature = "parallel")]
    if let Bytes::Parallel(b) = memory {
        return crate::parallel::notify(b, at, max as u32);
    }
    let Bytes::Shared(memory) = memory else {
        return (0, Vec::new());
    };
    let (mut count, mut own) = (0, Vec::new());
    with(|a| {
        let Agents { waiters, ended, .. } = a;
        waiters.retain(|w| {
            if count as f64 >= max || w.at != at || !Rc::ptr_eq(&w.memory, memory) {
                return true;
            }
            count += 1;
            if w.agent == agent {
                own.push(w.id)
            } else {
                ended.push((w.agent, w.id, false))
            }
            false
        });
    });
    (count, own)
}

/// Ends the waits of an agent whose time is over
pub fn expire(agent: u32, now: f64) -> u32 {
    #[cfg(feature = "parallel")]
    if crate::parallel::active() {
        return crate::parallel::poll(now);
    }
    with(|a| {
        let Agents { waiters, ended, .. } = a;
        let before = ended.len();
        waiters.retain(|w| {
            let is_over = w.agent == agent && w.deadline <= now;
            if is_over {
                ended.push((agent, w.id, true));
            }
            !is_over
        });
        (ended.len() - before) as u32
    })
}

/// When the first wait of an agent ends at the latest, which can be never, or -1 if it does not wait
pub fn deadline(agent: u32) -> f64 {
    #[cfg(feature = "parallel")]
    if crate::parallel::active() {
        return crate::parallel::deadline();
    }
    with(|a| {
        a.waiters
            .iter()
            .filter(|w| w.agent == agent)
            .map(|w| w.deadline.max(0.0))
            .reduce(f64::min)
            .unwrap_or(-1.0)
    })
}

/// Takes the first wait of an agent that ended: its number, and whether time ran out
pub fn next_ended(agent: u32, is_async: bool) -> Option<(u32, bool)> {
    #[cfg(feature = "parallel")]
    if crate::parallel::active() {
        crate::parallel::poll(f64::NEG_INFINITY);
    }
    with(|a| {
        let at = a.ended.iter().position(|e| e.0 == agent && (e.1 != 0) == is_async)?;
        let (_, id, timed_out) = a.ended.remove(at);
        Some((id, timed_out))
    })
}

pub fn has_ended(agent: u32) -> bool {
    #[cfg(feature = "parallel")]
    if crate::parallel::active() {
        crate::parallel::poll(f64::NEG_INFINITY);
    }
    with(|a| a.ended.iter().any(|e| e.0 == agent))
}

/// Forgets an agent
pub fn leave(agent: u32) {
    #[cfg(feature = "parallel")]
    if crate::parallel::active() {
        crate::parallel::leave();
    }
    with(|a| {
        a.waiters.retain(|w| w.agent != agent);
        a.ended.retain(|e| e.0 != agent);
    });
}

/// Keeps the memory of a buffer for another VM. Returns the number of the parcel.
pub fn send(memory: &Bytes, max_byte_length: Option<usize>) -> Option<u32> {
    let Bytes::Shared(memory) = memory else { return None };
    Some(with(|a| {
        let parcel = Some((memory.clone(), max_byte_length));
        if let Some(at) = a.parcels.iter().position(Option::is_none) {
            a.parcels[at] = parcel;
            return at as u32;
        }
        a.parcels.push(parcel);
        a.parcels.len() as u32 - 1
    }))
}

pub fn receive(parcel: u32) -> Option<(Bytes, Option<usize>)> {
    #[cfg(feature = "parallel")]
    if crate::parallel::active() {
        return crate::parallel::receive(parcel);
    }
    with(|a| {
        a.parcels
            .get(parcel as usize)?
            .as_ref()
            .map(|(memory, max)| (Bytes::Shared(memory.clone()), *max))
    })
}

pub fn drop_parcel(parcel: u32) {
    #[cfg(feature = "parallel")]
    if crate::parallel::active() {
        crate::arena::drop_parcel(parcel);
        return;
    }
    with(|a| {
        if let Some(p) = a.parcels.get_mut(parcel as usize) {
            *p = None
        }
    });
}

#[cfg(feature = "parallel")]
pub(crate) fn finish(id: u32, timeout: bool) {
    with(|a| a.ended.push((0, id, timeout)))
}

#[cfg(feature = "parallel")]
pub(crate) fn clear_fork_completions() {
    with(|a| a.ended.clear());
}

pub fn wait_async(memory: &Bytes, at: usize, agent: u32, id: u32, deadline: f64, expected: u64, width: usize) -> bool {
    #[cfg(feature = "parallel")]
    if let Bytes::Parallel(b) = memory {
        return crate::parallel::enqueue(b, id, at, deadline, expected, width);
    }
    if !memory.matches(at, width, expected) {
        return false;
    }
    wait(memory, at, agent, id, deadline);
    true
}
