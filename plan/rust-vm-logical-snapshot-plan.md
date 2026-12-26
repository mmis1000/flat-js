# Logical snapshots of the Rust VM

What to do with [the suggestions](rust-vm-logical-snapshot-suggestions.md), decided on 2026-12-26 after checking them
against commit `9b6cc60`. Numbers are from one machine with Node 24 and are only meant for comparison.

## Goal

A snapshot can be restored by a VM that is slightly different: rebuilt, with a changed struct, with a fixed or added built-in.

- The format may change whenever we want. It has a version number, and other versions are refused. There is no migration code.
- What does not fit is refused with a reason before any script runs. It never crashes and never continues with wrong state.
- Trust stays as it is. A snapshot contains bytecode, which the VM does not verify, so only restore your own.

## Where we are

`saveImage` copies the linear memory, so it covers every state for free. It depends on the layout that the compiler chose:

- After almost any rebuild the snapshot is refused: 121 different builds had 118 different fresh memories.
- 3 pairs of builds had the same fresh memory with different code. Between those the check accepts a snapshot,
  although nothing says that their structs have the same layout.
- A small session takes 0.8 MB, 0.18 MB with gzip. Most of it is the built-ins of the prelude, which every session has.
- After 300,000 dropped objects a snapshot takes 9 to 14 MB, and the restored session still reserves as much memory as
  before. (The 141 MB of the suggestions was measured before snapshots cleared freed memory.)

## Design

### Objects from the start are written as a path

Every session starts as a copy of the same booted memory. Objects that exist at that point are *boot objects*: built-ins,
prototypes, and also the scopes and `WeakMap`s that `builtins-js/` and `kernel.js` keep to themselves.

- `HeapSlot` gets a flag `boot`, set after booting and cleared when the slot is freed. No other code has to know of it.
- A boot object is written as the path that leads to it from a realm, for example `Array.prototype` → `map`, or
  function → captured scope → variable `iterState`. Steps are property keys, prototype, getter, setter, fallback, captured
  scope and variable name. Public paths are preferred over internal ones.
- Restoring boots the new VM and *walks* the path there. A new property next to it does no harm. If a step is missing, the
  snapshot is refused and the message names the path.

The suggestions propose numbers given by `defineBuiltin`, and to register each internal container by hand. Paths need
neither, and nobody can forget to register something.

### Changes to boot objects are found by comparing

The suggestions propose a `pristine` flag that every mutation clears. About 200 places access property lists directly, and
one that is missed would silently lose a change of the user. Instead:

- When a session is saved, its boot objects are compared with those of a booted VM. The host already keeps that memory
  (`booted` in `session.ts`). Objects are matched by their number within a group, see phase 1.
- A changed object is written with its path and the difference: properties, variables or entries that were set, changed
  or deleted, and a new prototype. That includes scopes, so `nextId` or `pending` in `kernel.js` need no special case.
- The suggestions prefer to write all properties of a changed object. Then one new global of the user would hide every
  global that the new version adds, and keep functions that it fixed by replacing them.

### Everything else is written as it is

- One function describes each struct for both writing and reading, so the two cannot disagree. It takes the struct apart
  without `..`, so a new field does not compile until someone decides what happens to it.
- Objects, strings, symbols and programs are numbered in the order in which they are found. Restoring gives them new
  slots. Tables by hash (`Index`, `IdTable`, `by_token`) are not written but built again.
- Caches are reset, not written: `global_cache`, `no_index_state`, `zones`, `args_unused`, scratch buffers.
- Regular expressions are compiled again from pattern and flags.
- No new dependency. The format is a few primitives: variable-length integers, raw values, lists, a tag for each kind.

### Code

- **User programs** are stored whole. The snapshot also stores a hash of the opcodes it was made with (name, number,
  operands), over as many as there were. Opcodes added at the end do not matter; changed ones are refused.
- **Functions of the built-ins** that exist after booting are boot objects. Others are created while running: `console`,
  `setTimeout` and every `host__` function, or the callbacks of a pending `Promise.all`. They have not started, so they
  need no position in the code, only the name of the function in the source and the scope it captured. The new
  version of the function then runs. If it is gone, or uses variables that the saved scope does not have, the snapshot is
  refused.
- **Paused code of the built-ins** has a position in the bytecode: a frame inside of `Array.prototype.map`, or a pending
  `Array.fromAsync`. Such a snapshot stores the position as it is and a hash of all built-in bytecode, and is refused if
  that differs. It still survives changes of the Rust code. There is no second way of saving: the built-ins
  themselves are written as paths here too.
- **Native functions and paused native operations** (`NativeContinuation`, 18 kinds) are written by name, not by number.

## Steps

Each step is a commit of its own with its tests. The raw image stays the default until the last one.

### Phase 0: Make the present check strict

- [x] **Identify the build.** `build-rust-vm.js` adds a section with the hash of the module, and `loadImage` compares it. Then
  no two different builds accept each other's images. The kernel is in the check as well. A module that `cargo` built
  without the script has no such section, and is only told apart by its memory, as before.
- [x] **`SavedState`** in `session.ts` has a version.

### Phase 1: Prove the two risky ideas

Stop and reconsider if one of them fails; until here nothing depends on them.

- [x] **Paths.** Walk from the realm and give every boot object a path; list those that get none. Check that variable names
  of built-in scopes survive compiling.
  *Done when* every boot object of a booted session has a path, and walking all of them in a second booted VM gives the same
  slots.
- [x] **Comparing.** Find the changed boot objects of a session.
  *Done when* a new session has none, and random changes to random built-ins are all found, compared with a list kept by
  the test.
- [x] **A slightly different VM to test with.** Not a cargo feature, because the built-ins and the kernel have to differ as well:
  `scripts/check-other-build.cjs` copies the sources, changes them, builds that and moves sessions in both directions. It takes
  about 25 seconds and is not part of CI.

**What the prototype showed** (`heap/fields.rs`, `portable.rs`, `src/embed/portable.ts`, `portable.test.ts`):

- All 2,240 objects of a new session have a path of their own, 613 of them only over what scripts can reach. With `Temporal`
  and `Intl` it is 4,142. In a VM with other slots, strings, structs, built-ins and kernel, every second path was followed: all
  led to an object of the same kind, although 958 of 2,071 had another number there. Only new internals had no counterpart in
  the older VM.
- 1,487 random changes in 240 sessions were all found, without any false one. Comparing takes about 10 ms.
- **Variables have no names** in compiled code if they are found by position. The built-ins are now compiled with
  `preserveRuntimeBindingNames`. The compiled file grows by 2.5 %, a new session takes 1.6 instead of 1.3 ms, and a raw
  snapshot 812 instead of 781 KB.
- **`Temporal` and `Intl` are made on first use**, and already by the first host function. Their objects exist in no new
  session, and have other slots in each. So boot objects come in groups, one for each such global, and are numbered within
  their group. A session is compared with a new one that has the same groups, and restoring has to make the same ones first.
- **Open:** 72 paths go over numbered initializers of classes such as `URL`. They break when a private field is inserted.

### Phase 2: Idle sessions

- [x] **Format and plain data.** Header with version, strings including ropes, symbols, BigInt, objects, arrays, scopes, user
  functions and programs, `Map`, `Set`, `Date`, regular expressions, buffers and views, proxies, bound functions.
- [x] **Classes, weak things, iterators.** Private brands, `WeakMap`, `WeakRef`, `FinalizationRegistry` with the order of
  pending callbacks, iterators with their position, `document.all`-like marks.
- [x] **Changed built-ins**, including those of `kernel.js`, and global names.
- [x] **Functions created by built-ins**, with a table of function names that `build-vm-builtins.cjs` writes, for the kernel as
  well. Without it no session with `console` or a host function can be saved.
- [x] **Modules**, with live bindings and namespaces.
- [x] **The host's side.** `SavedState` gets its own version. `session.snapshot({ portable: true })`; `restoreSession` tells the
  two kinds apart by their first bytes. What is not covered yet throws an error that names it.

*Done when* the snapshot tests in `embed.test.ts` that have no paused script pass with both kinds and across both builds.

### Phase 3: Waiting sessions

- [x] **Promises, microtasks, generators and async functions**, so that a session can be saved at an `await`, with timers
  and pending deferred host calls. This is the most common case in practice.
- [x] **Callbacks of built-ins**, such as those of `Promise.all` and `finally`. *Done when* a pending `Promise.all` survives
  a change of the built-ins.

### Phase 4: Paused scripts

- [x] **The stack**: frames, `try` blocks, temporary values, sync host calls, `eval` that waits for the compiler.
- [x] **Paused native operations** and frames inside of built-ins, with the hash of the built-in bytecode. *Done when* they
  work in a VM with other Rust code, and are refused by one with other built-ins.
- [x] **ShadowRealms.** Boot the same number of realms, then use paths within each.
- [x] **Refuse for good**, with a clear error: memory shared between several VMs, a pending `Atomics.waitAsync`, and
  code that the host runs while other code waits.

*Done when* the script that saves and restores at every host call gives the same result as an uninterrupted run, in the
same build and across both.

**How it came out** (`src/portable/`, `heap/schema.rs`, `vm/schema.rs`):

- Each struct has one list of its fields, from which macros make both directions. The version of the format follows from these
  lists. Fields that are not saved do not count, so adding a cache changes nothing. A unit test reminds of the few
  hand-written parts.
- The numbers in a snapshot (opcodes, flags, well-known symbols, 21 groups) are compared by name and value. New ones at the end
  of a group are fine.
- A sync call of a host function pauses inside of the kernel, so it needs the same kernel. Deferred calls and timers do not.
- Functions without a unique name are identified by a hash of their text, and so is everything within them. That is why
  the function around each file of the built-ins has a name now.
- Realms are groups like `Temporal`. BigInts are compared by value, because the constants of a program can share them.
- The compiler knows which scopes exist at run time; the table of functions uses the same code (`runtime-scopes.ts`). A test
  compares it with every function that exists.
- A restored session, saved again, gives the same bytes. The fuzzers rely on that.

### Phase 5: Make it the default

- [x] **Compare size and speed** with the raw image. Medians of 15 with Node 24, size in KB and times in ms, raw → portable:

  | Session | Size | Save | Restore |
  |---|---|---|---|
  | new | 903 → 0.4 | 7.2 → 1.6 | 4.0 → 3.3 |
  | with `Intl` and `Temporal` | 1,544 → 0.6 | 8.8 → 2.2 | 5.0 → 6.8 |
  | 20,000 objects with an array each | 7,721 → 1,742 | 18 → 7 | 16 → 13 |
  | 200,000 numbers and 1 MB of text | 13,649 → 3,655 | 27 → 7 | 20 → 38 |

  A new session takes 2.5 ms for comparison. 300,000 dropped objects were not measured again; garbage is never written.
- [ ] **Switch the default** if that holds, then decide whether the raw image is still worth keeping.
- [ ] **Recycling.** Let the host see how much memory a session reserves and how much is live. Saving and restoring then
  gives the rest back.
- [x] **README**: what survives an update, what is refused, and how to tell.

## Tests

- **Both ways of saving on the same script**: the raw image is complete, so its result is the expected one.
- **Random programs**, saved at random points, on a VM that collects garbage constantly as well.
- **Damaged snapshots** must be refused or end only their own session.
- **No stored snapshots of old versions.** The second build does that job without making the format permanent.

## Risks

| Risk | What limits it |
|---|---|
| Some boot object has no stable path | Phase 1 shows it before anything depends on it |
| New state of the VM is forgotten | A new field does not compile until it is handled |
| Refactoring built-ins renames internals that a snapshot refers to | It is refused with the path; public paths are preferred |
| Work for every new feature, which the raw image does not have | The price of the goal; phase 2 can ship alone if later phases are not worth it |
