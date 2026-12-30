//! The numbers that the compiler and the VM share. They must equal those in `src/compiler/shared.ts`, which
//! `src/__tests__/rust-bytecode.test.ts` checks.

pub const TEXT_DADA_MASK: i32 = i32::MIN;
pub const STATIC_SLOT_NAMELESS: &str = "";

/// Signed zero uses the program's negative zero index list.
pub fn is_small_number(value: f64) -> bool {
    (0.0..=i32::MAX as f64).contains(&value) && value == value.trunc()
}

/// Matches JS rounding when `i * 0x9e3779b9 >= 2^53`.
#[inline(always)]
pub fn literal_pool_word_mask(i: usize) -> u32 {
    let prod_f64 = (i as f64) * (0x9e37_79b9_u32 as f64);
    let prod_u32 = (prod_f64 as i64) as u32;
    let iu = i as u32;
    let x = prod_u32 ^ (iu >> 1) ^ (iu << 3);
    x ^ (x >> 15) ^ (x << 15)
}

/// What an instruction does. The stack before and after each one is described in `shared.ts`.
#[allow(dead_code)]
pub mod op {
    /// Compile-time placeholder used to anchor branches and empty segments.
    pub const NOP: i32 = 0;
    /// Pushes a decoded literal value.
    pub const LITERAL: i32 = 1;
    /// Pushes `null`.
    pub const NULL_LITERAL: i32 = 2;
    /// Pushes `undefined`.
    pub const UNDEFINED_LITERAL: i32 = 3;
    /// Compile-time pseudo-op that resolves a node or op target to a numeric jump/function offset.
    pub const NODE_OFFSET: i32 = 4;
    /// Compile-time pseudo-op that resolves a function-like node to a `FunctionTypes` value.
    pub const NODE_FUNCTION_TYPE: i32 = 5;
    /// Jumps when the condition is falsy.
    pub const JUMP_IF_NOT: i32 = 6;
    /// Jumps when the condition is truthy.
    pub const JUMP_IF: i32 = 7;
    /// Performs an unconditional jump.
    pub const JUMP: i32 = 8;
    /// Jumps when the condition is truthy and preserves that condition.
    pub const JUMP_IF_AND_KEEP: i32 = 9;
    /// Jumps when the condition is falsy and preserves that condition.
    pub const JUMP_IF_NOT_AND_KEEP: i32 = 10;
    /// Initializes a function or source-file activation scope from the current call setup.
    pub const ENTER_FUNCTION: i32 = 11;
    /// Creates a block scope and defines its declared bindings.
    pub const ENTER_SCOPE: i32 = 12;
    /// Creates the function body scope after parameter initialization and makes it the active variable environment.
    pub const ENTER_BODY_SCOPE: i32 = 13;
    /// Creates a `with` object-environment scope from the provided value.
    pub const ENTER_WITH: i32 = 14;
    /// Removes the current block scope.
    pub const LEAVE_SCOPE: i32 = 15;
    /// Drops the top stack value.
    pub const POP: i32 = 16;
    /// Stores the current top value as the eval result without consuming it.
    pub const SET_EVAL_RESULT: i32 = 17;
    /// Duplicates the top stack value.
    pub const DUPLICATE: i32 = 18;
    /// Duplicates the value below the top stack value.
    pub const DUPLICATE_SECOND: i32 = 19;
    /// Swaps the top two stack values.
    pub const SWAP: i32 = 20;
    /// Pushes the current environment record / frame handle.
    pub const GET_RECORD: i32 = 21;
    /// Reads a statically resolved binding with TDZ / missing-binding checks.
    pub const GET_STATIC: i32 = 22;
    /// Reads a statically resolved binding and preserves its slot operands.
    pub const GET_STATIC_KEEP_CTX: i32 = 23;
    /// Reads a statically resolved binding without the checked access path.
    pub const GET_STATIC_UNCHECKED: i32 = 24;
    /// Reads a statically resolved binding without checks and preserves its slot operands.
    pub const GET_STATIC_UNCHECKED_KEEP_CTX: i32 = 25;
    /// Initializes an existing binding through a record lookup.
    pub const SET_INITIALIZED: i32 = 26;
    /// Initializes an existing statically resolved binding slot.
    pub const SET_INITIALIZED_STATIC: i32 = 27;
    /// Writes a binding or property and returns the written value.
    pub const SET: i32 = 28;
    /// Writes a checked statically resolved binding slot.
    pub const SET_STATIC: i32 = 29;
    /// Writes an unchecked statically resolved binding slot.
    pub const SET_STATIC_UNCHECKED: i32 = 30;
    /// Writes a binding or property and preserves the target on the stack.
    pub const SET_KEEP_CTX: i32 = 31;
    /// Applies multiple binding writes to the same environment.
    pub const SET_MULTIPLE: i32 = 32;
    /// Defines an own property on an object and preserves that object.
    pub const DEFINE_KEEP_CTX: i32 = 33;
    /// Applies object-literal `__proto__:` prototype mutation and preserves that object.
    pub const SET_PROTOTYPE_KEEP_CTX: i32 = 34;
    /// Reads a binding or property by name.
    pub const GET: i32 = 35;
    /// Reads a binding or property by name and preserves its lookup operands.
    pub const GET_KEEP_CTX: i32 = 36;
    /// Resolves an identifier reference once before later side effects.
    pub const RESOLVE_SCOPE: i32 = 37;
    /// Resolves an identifier reference and reads its current value before later RHS evaluation.
    pub const RESOLVE_SCOPE_GET_VALUE: i32 = 38;
    /// Clears the TDZ flag for a binding without consuming the lookup operands.
    pub const DE_TDZ: i32 = 39;
    /// Clears the TDZ flag for a statically resolved binding slot.
    pub const DE_TDZ_STATIC: i32 = 40;
    /// Marks a binding as immutable without consuming the lookup operands.
    pub const FREEZE_VARIABLE: i32 = 41;
    /// Marks a statically resolved binding slot as immutable.
    pub const FREEZE_VARIABLE_STATIC: i32 = 42;
    /// Creates a VM function object from encoded metadata.
    pub const DEFINE_FUNCTION: i32 = 43;
    /// Returns from the current function.
    pub const RETURN: i32 = 44;
    /// Initiates a `return` while inside try/catch/finally control flow.
    pub const RETURN_IN_TRY_CATCH_FINALLY: i32 = 45;
    /// Throws the top value immediately.
    pub const THROW: i32 = 46;
    /// Initiates a `throw` while inside try/catch/finally control flow.
    pub const THROW_IN_TRY_CATCH_FINALLY: i32 = 47;
    /// Initiates a `break` that may need to cross try/finally frames.
    pub const BREAK_IN_TRY_CATCH_FINALLY: i32 = 48;
    /// Leaves the current try/catch/finally phase according to its stored resolve state.
    pub const EXIT_TRY_CATCH_FINALLY: i32 = 49;
    /// Creates a try-control frame for upcoming try/catch/finally handling.
    pub const INIT_TRY_CATCH: i32 = 50;
    /// Calls a property or binding by `(target, name)`.
    pub const CALL: i32 = 51;
    /// Calls a property or binding whose callee value was pre-read earlier.
    pub const CALL_RESOLVED: i32 = 52;
    /// Calls a property or binding like `Call`, but preserves local-scope eval semantics.
    pub const CALL_AS_EVAL: i32 = 53;
    /// Calls a pre-read property or binding like `CallResolved`, but preserves local-scope eval semantics.
    pub const CALL_AS_EVAL_RESOLVED: i32 = 54;
    /// Constructs a new instance from a callable value.
    pub const NEW: i32 = 55;
    /// Calls a callable value already on the stack.
    pub const CALL_VALUE: i32 = 56;
    /// Expands a prepared argument array back into the VM call stack format.
    pub const EXPAND_ARGUMENT_ARRAY: i32 = 57;
    /// Computes `typeof value`.
    pub const TYPEOF: i32 = 58;
    /// Applies ECMAScript `ToPropertyKey`.
    pub const TO_PROPERTY_KEY: i32 = 59;
    /// Computes `typeof target[name]` / `typeof binding`.
    pub const TYPEOF_REFERENCE: i32 = 60;
    /// Computes `typeof` for a checked statically resolved binding slot.
    pub const TYPEOF_STATIC_REFERENCE: i32 = 61;
    /// Computes `typeof` for an unchecked statically resolved binding slot.
    pub const TYPEOF_STATIC_REFERENCE_UNCHECKED: i32 = 62;
    /// Evaluates `left instanceof right`.
    pub const INSTANCE_OF: i32 = 63;
    /// Creates a property-name iterator for `for...in`.
    pub const GET_PROPERTY_ITERATOR: i32 = 64;
    /// Creates an ECMAScript iterator record for `for...of`.
    pub const GET_ITERATOR: i32 = 65;
    /// Creates an ECMAScript async iterator record for `for await...of`.
    pub const GET_ASYNC_ITERATOR: i32 = 66;
    /// Advances an ECMAScript iterator record.
    pub const ITERATOR_NEXT: i32 = 67;
    /// Advances an ECMAScript async iterator record.
    pub const ASYNC_ITERATOR_NEXT: i32 = 68;
    /// Performs ECMAScript `IteratorClose` for a `for...of` iterator record.
    pub const ITERATOR_CLOSE: i32 = 69;
    /// Advances an iterator and pushes its `IteratorResult`.
    pub const NEXT_ENTRY: i32 = 70;
    /// Reads `.done` from an `IteratorResult`.
    pub const ENTRY_IS_DONE: i32 = 71;
    /// Reads `.value` from an `IteratorResult`.
    pub const ENTRY_GET_VALUE: i32 = 72;
    /// Creates a new array literal container.
    pub const ARRAY_LITERAL: i32 = 73;
    /// Creates a new object literal container.
    pub const OBJECT_LITERAL: i32 = 74;
    /// Copies own enumerable properties except the excluded keys into a fresh object.
    pub const OBJECT_REST: i32 = 75;
    /// Copies own enumerable properties from a source into an existing object literal target.
    pub const OBJECT_SPREAD: i32 = 76;
    /// Creates a regular expression object.
    pub const REGEXP_LITERAL: i32 = 77;
    /// Evaluates `left in right`.
    pub const B_IN: i32 = 78;
    /// Evaluates `left + right`.
    pub const B_PLUS: i32 = 79;
    /// Evaluates `left - right`.
    pub const B_MINUS: i32 = 80;
    /// Evaluates `left ^ right`.
    pub const B_CARET: i32 = 81;
    /// Evaluates `left & right`.
    pub const B_AMPERSAND: i32 = 82;
    /// Evaluates `left | right`.
    pub const B_BAR: i32 = 83;
    /// Evaluates `left > right`.
    pub const B_GREATER_THAN: i32 = 84;
    /// Evaluates `left >> right`.
    pub const B_GREATER_THAN_GREATER_THAN: i32 = 85;
    /// Evaluates `left >>> right`.
    pub const B_GREATER_THAN_GREATER_THAN_GREATER_THAN: i32 = 86;
    /// Evaluates `left >= right`.
    pub const B_GREATER_THAN_EQUALS: i32 = 87;
    /// Evaluates `left < right`.
    pub const B_LESS_THAN: i32 = 88;
    /// Evaluates `left << right`.
    pub const B_LESS_THAN_LESS_THAN: i32 = 89;
    /// Evaluates `left <= right`.
    pub const B_LESS_THAN_EQUALS: i32 = 90;
    /// Evaluates `left == right`.
    pub const B_EQUALS_EQUALS: i32 = 91;
    /// Evaluates `left === right`.
    pub const B_EQUALS_EQUALS_EQUALS: i32 = 92;
    /// Evaluates `left != right`.
    pub const B_EXCLAMATION_EQUALS: i32 = 93;
    /// Evaluates `left !== right`.
    pub const B_EXCLAMATION_EQUALS_EQUALS: i32 = 94;
    /// Evaluates `left * right`.
    pub const B_ASTERISK: i32 = 95;
    /// Evaluates `left / right`.
    pub const B_SLASH: i32 = 96;
    /// Evaluates `left % right`.
    pub const B_PERCENT: i32 = 97;
    /// Evaluates `left ** right`.
    pub const B_ASTERISK_ASTERISK: i32 = 98;
    /// Evaluates `target[name] += value`.
    pub const B_PLUS_EQUAL: i32 = 99;
    /// Evaluates a checked statically resolved `+=`.
    pub const B_PLUS_EQUAL_STATIC: i32 = 100;
    /// Evaluates an unchecked statically resolved `+=`.
    pub const B_PLUS_EQUAL_STATIC_UNCHECKED: i32 = 101;
    /// Evaluates `target[name] -= value`.
    pub const B_MINUS_EQUAL: i32 = 102;
    /// Evaluates a checked statically resolved `-=`.
    pub const B_MINUS_EQUAL_STATIC: i32 = 103;
    /// Evaluates an unchecked statically resolved `-=`.
    pub const B_MINUS_EQUAL_STATIC_UNCHECKED: i32 = 104;
    /// Evaluates `target[name] /= value`.
    pub const B_SLASH_EQUAL: i32 = 105;
    /// Evaluates a checked statically resolved `/=`.
    pub const B_SLASH_EQUAL_STATIC: i32 = 106;
    /// Evaluates an unchecked statically resolved `/=`.
    pub const B_SLASH_EQUAL_STATIC_UNCHECKED: i32 = 107;
    /// Evaluates `target[name] *= value`.
    pub const B_ASTERISK_EQUAL: i32 = 108;
    /// Evaluates a checked statically resolved `*=`.
    pub const B_ASTERISK_EQUAL_STATIC: i32 = 109;
    /// Evaluates an unchecked statically resolved `*=`.
    pub const B_ASTERISK_EQUAL_STATIC_UNCHECKED: i32 = 110;
    /// Evaluates `target[name] >>>= value`.
    pub const B_GREATER_THAN_GREATER_THAN_GREATER_THAN_EQUAL: i32 = 111;
    /// Evaluates a checked statically resolved `>>>=`.
    pub const B_GREATER_THAN_GREATER_THAN_GREATER_THAN_EQUAL_STATIC: i32 = 112;
    /// Evaluates an unchecked statically resolved `>>>=`.
    pub const B_GREATER_THAN_GREATER_THAN_GREATER_THAN_EQUAL_STATIC_UNCHECKED: i32 = 113;
    /// Deletes a property or binding target.
    pub const DELETE: i32 = 114;
    /// Throws a `ReferenceError` from the provided message.
    pub const THROW_REFERENCE_ERROR: i32 = 115;
    /// Evaluates `target[name]--` and returns the previous value.
    pub const POST_FIX_MINUS_MINUS: i32 = 116;
    /// Evaluates a checked statically resolved `--` and returns the previous value.
    pub const POST_FIX_MINUS_MINUS_STATIC: i32 = 117;
    /// Evaluates an unchecked statically resolved `--` and returns the previous value.
    pub const POST_FIX_MINUS_MINUS_STATIC_UNCHECKED: i32 = 118;
    /// Evaluates `target[name]++` and returns the previous value.
    pub const POST_FIX_PLUS_PLUS: i32 = 119;
    /// Evaluates a checked statically resolved `++` and returns the previous value.
    pub const POST_FIX_PLUS_PLUS_STATIC: i32 = 120;
    /// Evaluates an unchecked statically resolved `++` and returns the previous value.
    pub const POST_FIX_PLUS_PLUS_STATIC_UNCHECKED: i32 = 121;
    /// Applies unary `+`.
    pub const PREFIX_UNARY_PLUS: i32 = 122;
    /// Applies unary `-`.
    pub const PREFIX_UNARY_MINUS: i32 = 123;
    /// Applies logical negation.
    pub const PREFIX_EXCLAMATION: i32 = 124;
    /// Applies bitwise NOT.
    pub const PREFIX_TILDE: i32 = 125;
    /// Evaluates `++target[name]`.
    pub const PREFIX_PLUS_PLUS: i32 = 126;
    /// Evaluates a checked statically resolved prefix `++`.
    pub const PREFIX_PLUS_PLUS_STATIC: i32 = 127;
    /// Evaluates an unchecked statically resolved prefix `++`.
    pub const PREFIX_PLUS_PLUS_STATIC_UNCHECKED: i32 = 128;
    /// Evaluates `--target[name]`.
    pub const PREFIX_MINUS_MINUS: i32 = 129;
    /// Evaluates a checked statically resolved prefix `--`.
    pub const PREFIX_MINUS_MINUS_STATIC: i32 = 130;
    /// Evaluates an unchecked statically resolved prefix `--`.
    pub const PREFIX_MINUS_MINUS_STATIC_UNCHECKED: i32 = 131;
    /// Triggers debugger instrumentation.
    pub const DEBUGGER: i32 = 132;
    /// Creates a class constructor function and wires its prototype chain.
    pub const CREATE_CLASS: i32 = 133;
    /// Defines a method and preserves the target object.
    pub const DEFINE_METHOD: i32 = 134;
    /// Defines a non-enumerable getter and preserves the target object.
    pub const DEFINE_GETTER: i32 = 135;
    /// Defines a non-enumerable setter and preserves the target object.
    pub const DEFINE_SETTER: i32 = 136;
    /// Suspends a generator and yields the provided value.
    pub const YIELD: i32 = 137;
    /// Finalizes resumption of a suspended `yield` expression.
    pub const YIELD_RESUME: i32 = 138;
    /// Starts or resumes `yield*` delegation.
    pub const YIELD_STAR: i32 = 139;
    /// Suspends async execution until the awaited value settles.
    pub const AWAIT: i32 = 140;
    /// Calls `super(...)` during derived-constructor initialization.
    pub const SUPER_CALL: i32 = 141;
    /// Appends all values from an iterable into an existing array.
    pub const ARRAY_SPREAD: i32 = 142;
    /// Creates and caches a frozen tagged-template object for the current site.
    pub const TEMPLATE_OBJECT: i32 = 143;
    /// Creates a `super` property reference from a captured receiver and raw property name.
    pub const MAKE_SUPER_REFERENCE: i32 = 144;
    /// Register a field initializer with its property key or class-local private brand.
    pub const DEFINE_CLASS_FIELD: i32 = 145;
    /// Run queued static elements in declaration order, retaining the constructor.
    pub const INITIALIZE_STATIC_ELEMENTS: i32 = 146;
    /// Queue a static block with the constructor as its home object.
    pub const DEFINE_STATIC_BLOCK: i32 = 147;
    /// Allocate a class-local private name before evaluating computed keys.
    pub const CREATE_PRIVATE_NAME: i32 = 148;
    /// Attach a private method or accessor to its private name.
    pub const DEFINE_PRIVATE_METHOD: i32 = 149;
    pub const ADD_DISPOSABLE_RESOURCE: i32 = 150;
    pub const DISPOSE_RESOURCES: i32 = 151;
    /// Reports why the running `finally` region was entered.
    pub const PENDING_COMPLETION: i32 = 152;
    pub const DEFINE_AUTO_ACCESSOR: i32 = 153;
    pub const COLLECT_DECORATORS: i32 = 154;
    pub const BEGIN_DECORATORS: i32 = 155;
    pub const DEFINE_DECORATED_METHOD: i32 = 156;
    pub const APPLY_DECORATORS: i32 = 157;
    pub const FINISH_DECORATORS: i32 = 158;
    /// Converts the top of stack to a string using ES262 `ToString` (`ToPrimitive(..., "string")`).
    pub const TO_STRING: i32 = 159;
    /// Throws a TypeError if the top of stack is null or undefined. Leaves the value.
    pub const REQUIRE_OBJECT_COERCIBLE: i32 = 160;
    /// Throws a TypeError if the top of stack is not an iterator result object. Leaves the value.
    pub const REQUIRE_ITERATOR_RESULT: i32 = 161;
    /// Calls `return` of the iterator of a `for await...of` loop.
    pub const ASYNC_ITERATOR_RETURN: i32 = 162;
    /// Finds the variable environment that a function declared in a block is also copied to.
    pub const RESOLVE_FUNCTION_VAR: i32 = 163;
    /// Tests for exactly `null` or `undefined`, as `??` and `?.` do. `== null` also accepts an object like `document.all`.
    pub const IS_NULLISH: i32 = 164;
    /// Does nothing. A program that stops at a `debugger` statement is here, so it did not leave the statement yet.
    pub const AFTER_DEBUGGER: i32 = 165;
    pub const SET_STRICT: i32 = 166;

    /// `++` rather than `--`
    pub fn is_increment(op: i32) -> bool {
        matches!(
            op,
            POST_FIX_PLUS_PLUS | POST_FIX_PLUS_PLUS_STATIC | POST_FIX_PLUS_PLUS_STATIC_UNCHECKED
            | PREFIX_PLUS_PLUS | PREFIX_PLUS_PLUS_STATIC | PREFIX_PLUS_PLUS_STATIC_UNCHECKED
        )
    }

    /// `x++` rather than `++x`
    pub fn is_postfix(op: i32) -> bool {
        matches!(
            op,
            POST_FIX_PLUS_PLUS | POST_FIX_PLUS_PLUS_STATIC | POST_FIX_PLUS_PLUS_STATIC_UNCHECKED
            | POST_FIX_MINUS_MINUS | POST_FIX_MINUS_MINUS_STATIC | POST_FIX_MINUS_MINUS_STATIC_UNCHECKED
        )
    }
}

/// What kind of function `EnterFunction` starts
#[allow(dead_code)]
pub mod fn_type {
    pub const SOURCE_FILE: u8 = 0;
    pub const SOURCE_FILE_IN_PLACE: u8 = 1;
    pub const EVAL_SOURCE_FILE_IN_PLACE: u8 = 2;
    pub const FUNCTION_DECLARATION: u8 = 3;
    pub const FUNCTION_EXPRESSION: u8 = 4;
    pub const ARROW_FUNCTION: u8 = 5;
    pub const METHOD_DECLARATION: u8 = 6;
    pub const GET_ACCESSOR: u8 = 7;
    pub const SET_ACCESSOR: u8 = 8;
    pub const CONSTRUCTOR: u8 = 9;
    pub const GENERATOR_DECLARATION: u8 = 10;
    pub const GENERATOR_EXPRESSION: u8 = 11;
    pub const GENERATOR_METHOD: u8 = 12;
    pub const ASYNC_GENERATOR_DECLARATION: u8 = 13;
    pub const ASYNC_GENERATOR_EXPRESSION: u8 = 14;
    pub const ASYNC_GENERATOR_METHOD: u8 = 15;
    pub const ASYNC_FUNCTION_DECLARATION: u8 = 16;
    pub const ASYNC_FUNCTION_EXPRESSION: u8 = 17;
    pub const ASYNC_ARROW_FUNCTION: u8 = 18;
    pub const ASYNC_METHOD: u8 = 19;
    pub const DERIVED_CONSTRUCTOR: u8 = 20;
}

/// How a variable was declared
#[allow(dead_code)]
pub mod var_type {
    pub const VAR: i32 = 1;
    pub const LET: i32 = 2;
    pub const CONST: i32 = 3;
    pub const PARAMETER: i32 = 4;
    pub const FUNCTION: i32 = 5;
    /// Annex B.3.3: a `var` for a function in a block of a sloppy script or eval, dropped if it would conflict.
    pub const BLOCK_FUNCTION: i32 = 6;
}

/// What `SetMultiple` does to a variable besides setting it
#[allow(dead_code)]
pub mod set_flag {
    pub const DE_TDZ: i32 = 1;
    pub const FREEZE: i32 = 2;
}

/// The first word of an entry in the literal pool
#[allow(dead_code)]
pub mod literal_kind {
    pub const BOOLEAN: i32 = 1;
    pub const NUMBER: i32 = 2;
    pub const STRING: i32 = 3;
    pub const BIG_INT: i32 = 4;
}

/// How a `finally` block is left
#[allow(dead_code)]
pub mod resolve_type {
    pub const NORMAL: i32 = 0;
    pub const THROW: i32 = 1;
    pub const RETURN: i32 = 2;
    pub const BREAK: i32 = 3;
}

/// What the VM asks of the compiler for `eval` and the like
#[allow(dead_code)]
pub mod eval_flag {
    pub const RUNTIME_EVAL: u32 = 1;
    /// The code that calls `eval` is strict.
    pub const STRICT: u32 = 2;
    pub const NEW_TARGET: u32 = 4;
    pub const SUPER_PROPERTY: u32 = 8;
    pub const IN_CLASS_INITIALIZER: u32 = 16;
    /// The code is in a derived constructor, so it may call `super()`.
    pub const SUPER_CALL: u32 = 32;
}

// What `vm_module_set_value` gets, as `ModuleValue` in `src/embed/modules.ts`
pub const MODULE_VALUE_BYTES: u32 = 0;
pub const MODULE_VALUE_TEXT: u32 = 1;
pub const MODULE_VALUE_JSON: u32 = 2;
/// The value that the host's code in the VM kept under the name in the data
pub const MODULE_VALUE_KEPT: u32 = 3;

/// Which program `vm_put_words` gives words to: the first one, the next script or module, or a running `eval`
pub const PROGRAM_MAIN: u32 = 0;
pub const PROGRAM_EXTRA: u32 = 1;
pub const PROGRAM_EVAL: u32 = 2;
