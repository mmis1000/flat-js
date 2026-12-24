This is a copy of the `regress` crate, version 0.10.5, without its tests and tools.

Changes:

- `src/budget.rs` is new. The backtracking matcher counts its steps there and gives up when the caller's
  budget is used up, so that a slow pattern cannot block the sandbox.
