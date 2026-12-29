//! Private, per-instance state. Only the arena contains cross-worker metadata.
use crate::{
    agents::{self, Bytes},
    arena::{self, Block, Wait},
    limits,
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    ops::Deref,
    rc::{Rc, Weak},
};

thread_local! {
    static AGENT: Cell<u32> = const { Cell::new(0) };
    static USED: Cell<usize> = const { Cell::new(0) };
    static OWNERS: RefCell<HashMap<u64, Weak<Owner>>> = RefCell::new(HashMap::new());
    static WAITS: RefCell<Vec<Pending>> = const { RefCell::new(Vec::new()) };
}

pub fn active() -> bool {
    AGENT.get() != 0
}
#[cfg(any(test, target_arch = "wasm32"))]
pub fn charged() -> usize {
    USED.get()
}

/// One quota charge and arena pin per allocation in this VM, shared by all its wrappers.
pub struct Owner(Block);
impl Deref for Owner {
    type Target = Block;
    fn deref(&self) -> &Block {
        &self.0
    }
}
impl Drop for Owner {
    fn drop(&mut self) {
        USED.set(USED.get() - self.capacity());
        OWNERS.with_borrow_mut(|owners| owners.remove(&self.key()));
    }
}

fn try_own(block: Block) -> Result<Bytes, Block> {
    OWNERS.with_borrow_mut(|owners| {
        let key = block.key();
        if let Some(old) = owners.get(&key).and_then(Weak::upgrade) {
            return Ok(Bytes::Parallel(old));
        }
        if !limits::has_memory(block.capacity()) {
            return Err(block);
        }
        USED.set(USED.get() + block.capacity());
        let owner = Rc::new(Owner(block));
        owners.insert(key, Rc::downgrade(&owner));
        Ok(Bytes::Parallel(owner))
    })
}
pub fn own(block: Block) -> Option<Bytes> {
    try_own(block).ok()
}
pub fn receive(id: u32) -> Option<(Bytes, Option<usize>)> {
    let block = arena::receive(id, AGENT.get())?;
    let max = block.max;
    Some((own(block)?, max))
}
pub fn receive_with_gc(id: u32, gc: impl FnOnce()) -> Option<(Bytes, Option<usize>)> {
    let block = arena::receive(id, AGENT.get())?;
    let max = block.max;
    let bytes = match try_own(block) {
        Ok(bytes) => bytes,
        Err(block) => {
            gc();
            try_own(block).ok()?
        }
    };
    Some((bytes, max))
}

// Keep the local owner charged even after the guest drops its last reference.
struct Pending {
    wait: Wait,
    id: u32,
    deadline: f64,
    _owner: Rc<Owner>,
}
pub fn enqueue(owner: &Rc<Owner>, id: u32, at: usize, deadline: f64, expected: u64, width: usize) -> bool {
    let wait = match owner.wait(at, width, expected, AGENT.get()) {
        Ok(Some(w)) => w,
        Ok(None) => return false,
        Err(()) => {
            if !arena::cancelled(AGENT.get()) {
                limits::exceed(limits::Exceeded::Memory);
            }
            return false;
        }
    };
    WAITS.with_borrow_mut(|q| {
        q.push(Pending {
            wait,
            id,
            deadline,
            _owner: owner.clone(),
        })
    });
    true
}

/// Only the owning VM may remove a terminal waiter and resolve its guest promise.
pub fn poll(now: f64) -> u32 {
    WAITS.with_borrow_mut(|q| {
        let before = q.len();
        q.retain(|p| {
            if p.deadline <= now {
                p.wait.timeout()
            }
            match p.wait.state() {
                arena::PENDING => return true,
                state => agents::finish(p.id, state != arena::NOTIFIED),
            }
            false
        });
        (before - q.len()) as u32
    })
}
/// Check and expire only the synchronous `Atomics.wait` (id == 0) so pending
/// `waitAsync` timeouts cannot fire while a script job is still executing.
pub fn poll_sync(now: f64) -> u32 {
    WAITS.with_borrow_mut(|q| {
        let before = q.len();
        q.retain(|p| {
            if p.id != 0 {
                return true;
            }
            if p.deadline <= now {
                p.wait.timeout()
            }
            match p.wait.state() {
                arena::PENDING => return true,
                state => agents::finish(p.id, state != arena::NOTIFIED),
            }
            false
        });
        (before - q.len()) as u32
    })
}
pub fn deadline() -> f64 {
    WAITS.with_borrow(|q| q.iter().map(|p| p.deadline).reduce(f64::min).unwrap_or(-1.))
}
pub fn sync_deadline() -> f64 {
    WAITS.with_borrow(|q| q.iter().find(|p| p.id == 0).map_or(-1., |p| p.deadline))
}

/// Locally notified promises must be resolved by Atomics.notify before it returns.
pub fn notify(owner: &Owner, at: usize, max: u32) -> (u32, Vec<u32>) {
    let n = owner.notify_from(at, max, AGENT.get());
    let mut own = vec![];
    WAITS.with_borrow_mut(|q| {
        q.retain(|p| {
            if p.wait.state() != arena::NOTIFIED_LOCAL {
                return true;
            }
            own.push(p.id);
            false
        })
    });
    (n, own)
}
pub fn leave() {
    WAITS.with_borrow_mut(Vec::clear);
    arena::leave(AGENT.replace(0));
}
// Coordinator entry points never block on a shared lock.
#[no_mangle]
pub extern "C" fn vm_arena_init(group: u32) -> u32 {
    arena::init(group) as u32
}
#[no_mangle]
pub extern "C" fn vm_arena_attach(group: u32, agent: u32) -> u32 {
    if active() || !arena::attach(group, agent) {
        return 0;
    }
    AGENT.set(agent);
    1
}
#[no_mangle]
pub extern "C" fn vm_arena_cancel(agent: u32) -> u32 {
    arena::try_cancel(agent) as u32
}
#[no_mangle]
pub extern "C" fn vm_arena_cancel_unattached(agent: u32) -> i32 {
    arena::try_cancel_unattached(agent)
}
#[no_mangle]
pub extern "C" fn vm_arena_cancelled() -> u32 {
    arena::cancelled(AGENT.get()) as u32
}
#[no_mangle]
pub extern "C" fn vm_beat() {
    arena::beat(AGENT.get())
}
#[no_mangle]
pub extern "C" fn vm_heartbeat(agent: u32) -> u32 {
    arena::heartbeat(agent)
}
#[no_mangle]
pub extern "C" fn vm_try_release_shared(id: u32) -> u32 {
    arena::try_drop_parcel(id) as u32
}
#[no_mangle]
pub extern "C" fn vm_arena_stats() -> u64 {
    arena::try_stats().map_or(u64::MAX, |(live, reserved)| (live as u64) << 32 | reserved as u64)
}
#[no_mangle]
pub extern "C" fn vm_arena_live() -> usize {
    arena::live()
}
#[no_mangle]
pub extern "C" fn vm_arena_reserved() -> usize {
    arena::reserved()
}
#[no_mangle]
pub extern "C" fn vm_send_shared(handle: u32, index: u32, recipient: u32) -> i32 {
    let Some(slot) = (unsafe { super::get_slot_mut(handle) }) else {
        return -1;
    };
    let vm = &slot.vm;
    let Some(obj) = vm
        .pending_host_call()
        .and_then(|p| p.args.get(index as usize))
        .and_then(|v| v.as_obj())
    else {
        return -1;
    };
    if let crate::heap::HeapObj::ArrayBuffer(b) = vm.heap.get(obj) {
        if let Bytes::Parallel(owner) = &b.data {
            return owner.send(recipient).map_or(-1, |id| id as i32);
        }
    }
    -1
}
#[no_mangle]
pub extern "C" fn vm_wait_address(_: u32, index: usize) -> i32 {
    WAITS.with_borrow(|q| q.get(index).map_or(-1, |p| p.wait.address() as i32))
}
#[no_mangle]
pub extern "C" fn vm_wait_time(_: u32, index: usize) -> f64 {
    WAITS.with_borrow(|q| q.get(index).map_or(-1., |p| p.deadline))
}
#[no_mangle]
pub extern "C" fn vm_wait_key(index: usize) -> u64 {
    WAITS.with_borrow(|q| q.get(index).map_or(0, |p| p.wait.key()))
}
#[no_mangle]
pub extern "C" fn vm_sync_address() -> i32 {
    WAITS.with_borrow(|q| q.iter().find(|p| p.id == 0).map_or(-1, |p| p.wait.address() as i32))
}
#[no_mangle]
pub extern "C" fn vm_sync_deadline() -> f64 {
    sync_deadline()
}
#[no_mangle]
pub extern "C" fn vm_expire_sync_wait(now: f64) -> u32 {
    poll_sync(now)
}

#[no_mangle]
pub extern "C" fn vm_barrier_address() -> usize {
    arena::BARRIER
}

#[no_mangle]
pub extern "C" fn vm_try_barrier(phase: u32) -> u32 {
    arena::try_barrier(phase) as u32
}

#[no_mangle]
pub extern "C" fn vm_arena_image_len() -> usize {
    arena::image_len()
}

#[no_mangle]
pub extern "C" fn vm_arena_restore(group: u32, len: usize) -> u32 {
    arena::restore_group(group, len) as u32
}

#[no_mangle]
pub extern "C" fn vm_arena_parcel(index: usize) -> u64 {
    arena::parcel(index)
}

#[no_mangle]
pub extern "C" fn vm_arena_parcel_order(id: u32) -> u32 {
    arena::parcel_order(id)
}

#[no_mangle]
pub extern "C" fn vm_resume_agent(group: u32, agent: u32) -> u32 {
    (AGENT.get() == agent && arena::image_len() != 0 && arena::attach(group, agent)) as u32
}

/// Rebind a private image copied at a suspended host call. The group generation
/// and a never-reused agent ID together identify a new child.
#[no_mangle]
pub extern "C" fn vm_post_fork(agent: u32, generation: u32) -> u32 {
    let Some(slot) = (unsafe { super::get_slot_mut(0) }) else {
        return 0;
    };
    if !active() || slot.vm.pending_host_call().is_none() || !arena::attach(generation, agent) {
        return 0;
    }
    AGENT.set(agent);
    // USED and the local Rc counts were copied with memory 0. Each unique
    // owner needs exactly one additional physical pin in memory 1.
    OWNERS.with_borrow(|owners| {
        for owner in owners.values() {
            if let Some(owner) = owner.upgrade() {
                owner.inherit();
            }
        }
    });
    WAITS.with_borrow_mut(|q| {
        for pending in q.drain(..) {
            // This is a duplicate handle to the parent's queue slot and pin.
            // Dropping it would unlink the original. Release only the local Rc.
            std::mem::forget(pending.wait);
        }
    });
    agents::clear_fork_completions();
    slot.vm.heap.wait_resolvers.clear();
    1
}
