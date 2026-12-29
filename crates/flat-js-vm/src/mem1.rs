//! No shared address is ever interpreted as a pointer into Rust memory.
#[cfg(target_arch = "wasm32")]
mod backend {
    // The glue replaces these exported, opaque bodies without changing any function indices.
    macro_rules! intrinsic {
        ($name:ident($($arg:ident:$ty:ty),*) -> $ret:ty, $tag:expr) => {
            #[no_mangle]
            #[inline(never)]
            pub extern "C" fn $name($($arg:$ty),*) -> $ret {
                std::hint::black_box(($tag, $($arg,)*));
                std::hint::black_box(Default::default())
            }
        }
    }
    intrinsic!(m1_load1(at: usize) -> u64, 1);
    intrinsic!(m1_store1(at: usize, value: u64) -> (), 11);
    intrinsic!(m1_cas1(at: usize, old: u64, new: u64) -> u64, 21);
    intrinsic!(m1_load2(at: usize) -> u64, 2);
    intrinsic!(m1_store2(at: usize, value: u64) -> (), 12);
    intrinsic!(m1_cas2(at: usize, old: u64, new: u64) -> u64, 22);
    intrinsic!(m1_load4(at: usize) -> u64, 4);
    intrinsic!(m1_store4(at: usize, value: u64) -> (), 14);
    intrinsic!(m1_cas4(at: usize, old: u64, new: u64) -> u64, 24);
    intrinsic!(m1_load8(at: usize) -> u64, 8);
    intrinsic!(m1_store8(at: usize, value: u64) -> (), 18);
    intrinsic!(m1_cas8(at: usize, old: u64, new: u64) -> u64, 28);
    intrinsic!(m1_size() -> usize, 31);
    intrinsic!(m1_park(at: usize) -> (), 32);
    intrinsic!(m1_wake(at: usize) -> (), 33);

    // Select the instruction in Rust. The glue emits a single width-specific
    // atomic operation in each stub, even under contention.
    macro_rules! operation {
        ($op:ident, $tag:expr, $byte:ident, $short:ident, $word:ident, $long:ident) => {
            intrinsic!($byte(at: usize, value: u64) -> u64, $tag);
            intrinsic!($short(at: usize, value: u64) -> u64, $tag + 1);
            intrinsic!($word(at: usize, value: u64) -> u64, $tag + 2);
            intrinsic!($long(at: usize, value: u64) -> u64, $tag + 3);
            pub fn $op(at: usize, width: usize, value: u64) -> u64 {
                match width {
                    1 => $byte(at, value),
                    2 => $short(at, value),
                    4 => $word(at, value),
                    8 => $long(at, value),
                    _ => unreachable!(),
                }
            }
        };
    }
    operation!(add, 40, m1_add1, m1_add2, m1_add4, m1_add8);
    operation!(sub, 44, m1_sub1, m1_sub2, m1_sub4, m1_sub8);
    operation!(and, 48, m1_and1, m1_and2, m1_and4, m1_and8);
    operation!(or, 52, m1_or1, m1_or2, m1_or4, m1_or8);
    operation!(xor, 56, m1_xor1, m1_xor2, m1_xor4, m1_xor8);
    operation!(xchg, 60, m1_exchange1, m1_exchange2, m1_exchange4, m1_exchange8);
    pub fn size() -> usize {
        m1_size()
    }
    pub fn park(at: usize) {
        m1_park(at)
    }
    pub fn wake(at: usize) {
        m1_wake(at)
    }
    pub fn load(at: usize, width: usize) -> u64 {
        match width {
            1 => m1_load1(at),
            2 => m1_load2(at),
            4 => m1_load4(at),
            8 => m1_load8(at),
            _ => unreachable!(),
        }
    }
    pub fn store(at: usize, width: usize, value: u64) {
        match width {
            1 => m1_store1(at, value),
            2 => m1_store2(at, value),
            4 => m1_store4(at, value),
            8 => m1_store8(at, value),
            _ => unreachable!(),
        }
    }
    pub fn cas(at: usize, width: usize, old: u64, new: u64) -> u64 {
        match width {
            1 => m1_cas1(at, old, new),
            2 => m1_cas2(at, old, new),
            4 => m1_cas4(at, old, new),
            8 => m1_cas8(at, old, new),
            _ => unreachable!(),
        }
    }
}
#[cfg(not(target_arch = "wasm32"))]
mod backend {
    use std::sync::{
        atomic::{AtomicU64, Ordering::SeqCst},
        RwLock,
    };
    static MEMORY: RwLock<Vec<AtomicU64>> = RwLock::new(Vec::new());
    #[cfg(test)]
    pub fn reset(n: usize) {
        *MEMORY.write().unwrap() = (0..n / 8).map(|_| AtomicU64::new(0)).collect();
    }
    pub fn size() -> usize {
        MEMORY.read().unwrap().len() * 8
    }
    fn mask(at: usize, width: usize) -> u64 {
        assert_eq!(at % width, 0);
        u64::MAX >> (64 - width * 8)
    }
    pub fn load(at: usize, width: usize) -> u64 {
        MEMORY.read().unwrap()[at / 8].load(SeqCst) >> (at % 8 * 8) & mask(at, width)
    }
    pub fn cas(at: usize, width: usize, old: u64, new: u64) -> u64 {
        let memory = MEMORY.read().unwrap();
        let word = &memory[at / 8];
        let shift = at % 8 * 8;
        let mask = mask(at, width);
        let result = word.try_update(SeqCst, SeqCst, |v| {
            ((v >> shift) & mask == old & mask).then_some((v & !(mask << shift)) | ((new & mask) << shift))
        });
        result.unwrap_or_else(|v| v) >> shift & mask
    }
    pub fn store(at: usize, width: usize, value: u64) {
        loop {
            let old = load(at, width);
            if cas(at, width, old, value) == old {
                break;
            }
        }
    }
    pub fn park(_: usize) {
        std::thread::yield_now()
    }
    pub fn wake(_: usize) {}
}
pub use backend::*;
