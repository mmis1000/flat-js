//! Pack the runtime's built-in image for Wasm. Guest bytecode is unchanged.

#[allow(dead_code)]
#[path = "src/bytecode.rs"]
mod bytecode;

use std::{env, fs, path::PathBuf};

fn main() {
    const INPUT: &str = "src/precompiled_builtins.bin";
    println!("cargo:rerun-if-changed={INPUT}");
    println!("cargo:rerun-if-changed=src/bytecode.rs");
    let bytes = fs::read(INPUT).unwrap();
    let (words, tail) = bytes.as_chunks::<4>();
    assert!(tail.is_empty());
    // The first pool entry follows the instructions. References have bit 31 set.
    let mut pool = words.len();
    let mut pc = 0;
    while pc < pool {
        if i32::from_le_bytes(words[pc]) == bytecode::op::LITERAL {
            pc += 1;
            let operand = i32::from_le_bytes(words[pc]);
            if operand < 0 {
                pool = pool.min((operand & i32::MAX) as usize);
            }
        }
        pc += 1;
    }
    assert_eq!(pc, pool);
    let first = pool as u32 | 1 << 31;
    let mut out = Vec::with_capacity(words.len());
    out.extend_from_slice(&(words.len() as u32).to_le_bytes());
    out.extend_from_slice(&(pool as u32).to_le_bytes());
    for (i, bytes) in words.iter().enumerate() {
        let mut word = u32::from_le_bytes(*bytes);
        if i >= pool {
            word ^= bytecode::literal_pool_word_mask(i);
        }
        match word {
            0..=252 => out.push(word as u8),
            253..=65535 => {
                out.push(253);
                out.extend_from_slice(&(word as u16).to_le_bytes());
            }
            _ if word.wrapping_sub(first) <= u16::MAX as u32 => {
                out.push(254);
                out.extend_from_slice(&((word - first) as u16).to_le_bytes());
            }
            _ => {
                out.push(255);
                out.extend_from_slice(&word.to_le_bytes());
            }
        }
    }
    fs::write(PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("builtins.pack"), out).unwrap();
}
