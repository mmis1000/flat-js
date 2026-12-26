//! Snapshots that do not depend on the build. See `plan/rust-vm-logical-snapshot-plan.md`.
//!
//! - `codec`: the primitives, and the macros with which `heap/schema.rs` and `vm/schema.rs` describe each struct once
//! - `boot`: names for the objects that every session has, and how to notice that one changed
//! - `code`: names for the code of the built-ins
//! - `snapshot`: saving and restoring

pub mod boot;
pub mod code;
pub mod codec;
mod snapshot;

pub use snapshot::Host;
