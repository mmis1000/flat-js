//! What the VMs of one instance share: the memory of `SharedArrayBuffer`, and who waits for a change in it.
//! Each VM is an agent. They run in turns, so nothing here needs a lock.

use core::cell::{RefCell, UnsafeCell};
use core::ops::{Deref, DerefMut};
use std::rc::Rc;

/// The memory of a buffer. That of a shared one belongs to all buffer objects for it, in any VM.
pub enum Bytes {
    Own(Vec<u8>),
    Shared(Rc<UnsafeCell<Vec<u8>>>),
}

impl Bytes {
    pub fn new(data: Vec<u8>, is_shared: bool) -> Bytes {
        if is_shared { Bytes::Shared(Rc::new(UnsafeCell::new(data))) } else { Bytes::Own(data) }
    }

    /// Whether another VM has it as well, or something waits for a change
    pub fn is_used_elsewhere(&self) -> bool {
        matches!(self, Bytes::Shared(data) if Rc::strong_count(data) > 1)
    }

    /// Whether these are the same bytes, not only equal ones
    pub fn is_same(&self, other: &Bytes) -> bool {
        match (self, other) {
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
        with(|a| a.waiters.push(Waiter { memory: memory.clone(), at, agent, id, deadline }));
    }
}

/// Wakes up to `max` waiters. Returns how many, and the calls of `waitAsync` of this agent, which it finishes itself.
pub fn notify(memory: &Bytes, at: usize, agent: u32, max: f64) -> (u32, Vec<u32>) {
    let Bytes::Shared(memory) = memory else { return (0, Vec::new()) };
    let (mut count, mut own) = (0, Vec::new());
    with(|a| {
        let Agents { waiters, ended, .. } = a;
        waiters.retain(|w| {
            if count as f64 >= max || w.at != at || !Rc::ptr_eq(&w.memory, memory) {
                return true;
            }
            count += 1;
            if w.agent == agent { own.push(w.id) } else { ended.push((w.agent, w.id, false)) }
            false
        });
    });
    (count, own)
}

/// Ends the waits of an agent whose time is over
pub fn expire(agent: u32, now: f64) -> u32 {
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
    with(|a| a.waiters.iter().filter(|w| w.agent == agent).map(|w| w.deadline.max(0.0)).reduce(f64::min).unwrap_or(-1.0))
}

/// Takes the first wait of an agent that ended: its number, and whether time ran out
pub fn next_ended(agent: u32, is_async: bool) -> Option<(u32, bool)> {
    with(|a| {
        let at = a.ended.iter().position(|e| e.0 == agent && (e.1 != 0) == is_async)?;
        let (_, id, timed_out) = a.ended.remove(at);
        Some((id, timed_out))
    })
}

pub fn has_ended(agent: u32) -> bool {
    with(|a| a.ended.iter().any(|e| e.0 == agent))
}

/// Forgets an agent
pub fn leave(agent: u32) {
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
    with(|a| a.parcels.get(parcel as usize)?.as_ref().map(|(memory, max)| (Bytes::Shared(memory.clone()), *max)))
}

pub fn drop_parcel(parcel: u32) {
    with(|a| if let Some(p) = a.parcels.get_mut(parcel as usize) { *p = None });
}
