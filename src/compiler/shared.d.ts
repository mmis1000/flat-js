export declare const TEXT_DADA_MASK = 2147483648;
/** Runtime binding-name sentinel for static temp slots that are never resolved by name. */
export declare const STATIC_SLOT_NAMELESS = "";
export declare const isSmallNumber: (a: any) => a is number;
/** Literal pool tail entries: `[label, length, ...payload]` (`length` = payload word count). MUST SYNC with runtime `decodeLiteralFromProgram`. */
export declare const enum LiteralPoolKind {
    Boolean = 1,
    Number = 2,
    String = 3,
    BigInt = 4
}
/** XOR mask for each pool word at absolute program index `i` (position-dependent). MUST SYNC with runtime `literalPoolWordMask`. */
export declare const literalPoolWordMask: (i: number) => number;
export declare const setProgramSource: (program: number[], source: string) => number[];
export declare const getProgramSource: (program: number[]) => string | undefined;
export declare const setProgramFunctionSpans: (program: number[], spans: Int32Array) => number[];
export declare const getProgramFunctionSpans: (program: number[]) => Int32Array | undefined;
export declare const enum SpecialVariable {
    This = "[this]",
    InitializerOwner = "[initializerOwner]",
    FieldName = "[fieldName]",
    ModuleRoots = "[module roots]",
    ImportMeta = "[import.meta]",
    DynamicImport = "[import]",
    ImportSource = "[import.source]",
    ImportDefer = "[import.defer]",
    SwitchValue = "[switch]",
    LoopIterator = "[iter]",
    IteratorEntry = "[entry]",
    SyntheticScope = "[syntheticScope]",
    Super = "[super]",
    SuperHomeObject = "[superHome]",
    NewTarget = "[newTarget]"
}
export declare const enum StatementFlag {
    Try = 1,
    Catch = 2,
    Finally = 4,
    TryCatchFlags = 7,
    Eval = 8
}
export declare const enum TryCatchFinallyState {
    Try = 0,
    Catch = 1,
    Finally = 2
}
export declare const enum ResultType {
    Normal = 0,
    Return = 1,
    Throw = 2,
    Break = 3
}
export declare const enum VariableType {
    Var = 1,
    Let = 2,
    Const = 3,
    Parameter = 4,
    Function = 5,
    /** Annex B.3.3: a `var` for a function in a block of a sloppy script or eval, dropped if it would conflict. */
    BlockFunction = 6
}
export declare const enum SetFlag {
    DeTDZ = 1,
    Freeze = 2
}
export declare const enum InvokeType {
    Apply = 0,
    Construct = 1,
    Generator = 2
}
export type ProgramScopeDebugMap = Map<number, readonly string[]>;
export declare const enum OpCode {
    /**
     * Compile-time placeholder used to anchor branches and empty segments.
     * Stack (bottom to top): <empty>
     * Result: not executed directly.
     * Notes: Codegen emits this with length 0, so it normally produces no runtime word.
     */
    Nop = 0,
    /**
     * Pushes a decoded literal value.
     * Stack (bottom to top): <empty>
     * Result: literalValue
     * Notes: Reads the next encoded word as either a small inline integer or a literal-pool address.
     */
    Literal = 1,
    /**
     * Pushes `null`.
     * Stack (bottom to top): <empty>
     * Result: null
     */
    NullLiteral = 2,
    /**
     * Pushes `undefined`.
     * Stack (bottom to top): <empty>
     * Result: undefined
     */
    UndefinedLiteral = 3,
    /**
     * Compile-time pseudo-op that resolves a node or op target to a numeric jump/function offset.
     * Stack (bottom to top): <empty>
     * Result: not executed directly.
     * Notes: The encoder rewrites this into a `Literal` that pushes the resolved offset.
     */
    NodeOffset = 4,
    /**
     * Compile-time pseudo-op that resolves a function-like node to a `FunctionTypes` value.
     * Stack (bottom to top): <empty>
     * Result: not executed directly.
     * Notes: The encoder rewrites this into a `Literal` that pushes the resolved function type.
     */
    NodeFunctionType = 5,
    /**
     * Jumps when the condition is falsy.
     * Stack (bottom to top): offset, condition
     * Result: no stack result.
     */
    JumpIfNot = 6,
    /**
     * Jumps when the condition is truthy.
     * Stack (bottom to top): offset, condition
     * Result: no stack result.
     */
    JumpIf = 7,
    /**
     * Performs an unconditional jump.
     * Stack (bottom to top): offset
     * Result: no stack result.
     */
    Jump = 8,
    /**
     * Jumps when the condition is truthy and preserves that condition.
     * Stack (bottom to top): offset, condition
     * Result: condition
     */
    JumpIfAndKeep = 9,
    /**
     * Jumps when the condition is falsy and preserves that condition.
     * Stack (bottom to top): offset, condition
     * Result: condition
     */
    JumpIfNotAndKeep = 10,
    /**
     * Initializes a function or source-file activation scope from the current call setup.
     * Stack (bottom to top): `thisValue`, `fn`, `fnName`, `InvokeType.Apply`, argument * O, argumentCount, parameterName * N (reversed), parameterNameCount, simpleParameterList, hasParameterExpressions, restParameterIndex, [variableName, variableType] * M, variableCount, functionType
     * Result: no stack result.
     * Notes: Under `InvokeType.Construct`, the bottom value is `newTarget` instead of `thisValue`. `restParameterIndex` is `-1` when absent. This opcode binds parameters, locals, `this`, `new.target`, and debug scope state.
     */
    EnterFunction = 11,
    /**
     * Creates a block scope and defines its declared bindings.
     * Stack (bottom to top): [variableName, variableType] * M, variableCount
     * Result: no stack result.
     */
    EnterScope = 12,
    /**
     * Creates the function body scope after parameter initialization and makes it the active variable environment.
     * Stack (bottom to top): [variableName, variableType] * M, variableCount
     * Result: no stack result.
     */
    EnterBodyScope = 13,
    /**
     * Creates a `with` object-environment scope from the provided value.
     * Stack (bottom to top): value
     * Result: no stack result.
     * Notes: Applies `ToObject`, throws on `null` / `undefined`, and enables `@@unscopables` name filtering.
     */
    EnterWith = 14,
    /**
     * Removes the current block scope.
     * Stack (bottom to top): <empty>
     * Result: no stack result.
     */
    LeaveScope = 15,
    /**
     * Drops the top stack value.
     * Stack (bottom to top): value
     * Result: no stack result.
     */
    Pop = 16,
    /**
     * Stores the current top value as the eval result without consuming it.
     * Stack (bottom to top): value
     * Result: stack unchanged.
     * Notes: Peeks the top entry only.
     */
    SetEvalResult = 17,
    /**
     * Duplicates the top stack value.
     * Stack (bottom to top): value
     * Result: value, value
     */
    Duplicate = 18,
    /**
     * Duplicates the value below the top stack value.
     * Stack (bottom to top): value, top
     * Result: value, top, value
     */
    DuplicateSecond = 19,
    /**
     * Swaps the top two stack values.
     * Stack (bottom to top): belowTop, top
     * Result: top, belowTop
     */
    Swap = 20,
    /**
     * Pushes the current environment record / frame handle.
     * Stack (bottom to top): <empty>
     * Result: currentRecord
     */
    GetRecord = 21,
    /**
     * Reads a statically resolved binding with TDZ / missing-binding checks.
     * Stack (bottom to top): scopeDepth, scopeIndex
     * Result: value
     */
    GetStatic = 22,
    /**
     * Reads a statically resolved binding and preserves its slot operands.
     * Stack (bottom to top): scopeDepth, scopeIndex
     * Result: scopeDepth, scopeIndex, value
     * Notes: Used when later evaluation must keep the same static binding while using the pre-read value.
     */
    GetStaticKeepCtx = 23,
    /**
     * Reads a statically resolved binding without the checked access path.
     * Stack (bottom to top): scopeDepth, scopeIndex
     * Result: value
     */
    GetStaticUnchecked = 24,
    /**
     * Reads a statically resolved binding without checks and preserves its slot operands.
     * Stack (bottom to top): scopeDepth, scopeIndex
     * Result: scopeDepth, scopeIndex, value
     * Notes: Used when later evaluation must keep the same unchecked static binding while using the pre-read value.
     */
    GetStaticUncheckedKeepCtx = 25,
    /**
     * Initializes an existing binding through a record lookup.
     * Stack (bottom to top): env, name, value
     * Result: value
     */
    SetInitialized = 26,
    /**
     * Initializes an existing statically resolved binding slot.
     * Stack (bottom to top): value, scopeDepth, scopeIndex
     * Result: value
     */
    SetInitializedStatic = 27,
    /**
     * Writes a binding or property and returns the written value.
     * Stack (bottom to top): target, name, value
     * Result: value
     */
    Set = 28,
    /**
     * Writes a checked statically resolved binding slot.
     * Stack (bottom to top): value, scopeDepth, scopeIndex
     * Result: value
     */
    SetStatic = 29,
    /**
     * Writes an unchecked statically resolved binding slot.
     * Stack (bottom to top): value, scopeDepth, scopeIndex
     * Result: value
     */
    SetStaticUnchecked = 30,
    /**
     * Writes a binding or property and preserves the target on the stack.
     * Stack (bottom to top): target, name, value
     * Result: target
     */
    SetKeepCtx = 31,
    /**
     * Applies multiple binding writes to the same environment.
     * Stack (bottom to top): [name, value, setFlag] * M, itemCount, env
     * Result: no stack result.
     * Notes: Each `setFlag` controls TDZ clearing and optional freezing for that item.
     */
    SetMultiple = 32,
    /**
     * Defines an own property on an object and preserves that object.
     * Stack (bottom to top): object, name, value
     * Result: object
     */
    DefineKeepCtx = 33,
    /**
     * Applies object-literal `__proto__:` prototype mutation and preserves that object.
     * Stack (bottom to top): object, value
     * Result: object
     */
    SetPrototypeKeepCtx = 34,
    /**
     * Reads a binding or property by name.
     * Stack (bottom to top): target, name
     * Result: value
     */
    Get = 35,
    /**
     * Reads a binding or property by name and preserves its lookup operands.
     * Stack (bottom to top): target, name
     * Result: target, name, value
     * Notes: Used for compound assignments so the left value is read before the RHS while preserving the original reference.
     */
    GetKeepCtx = 36,
    /**
     * Resolves an identifier reference once before later side effects.
     * Stack (bottom to top): target, name
     * Result: resolvedReference, name
     * Notes: Used for dynamic identifier writes/updates/calls where later evaluation must preserve the original binding choice.
     */
    ResolveScope = 37,
    /**
     * Resolves an identifier reference and reads its current value before later RHS evaluation.
     * Stack (bottom to top): target, name
     * Result: resolvedReference, name, currentValue
     * Notes: Used for dynamic identifier compound assignments/calls so both binding selection and left-value read happen before later side effects.
     */
    ResolveScopeGetValue = 38,
    /**
     * Clears the TDZ flag for a binding without consuming the lookup operands.
     * Stack (bottom to top): env, name
     * Result: stack unchanged.
     * Notes: Peeks the top two entries only.
     */
    DeTDZ = 39,
    /**
     * Clears the TDZ flag for a statically resolved binding slot.
     * Stack (bottom to top): scopeDepth, scopeIndex
     * Result: no stack result.
     */
    DeTDZStatic = 40,
    /**
     * Marks a binding as immutable without consuming the lookup operands.
     * Stack (bottom to top): env, name
     * Result: stack unchanged.
     * Notes: Peeks the top two entries only.
     */
    FreezeVariable = 41,
    /**
     * Marks a statically resolved binding slot as immutable.
     * Stack (bottom to top): scopeDepth, scopeIndex
     * Result: no stack result.
     */
    FreezeVariableStatic = 42,
    /**
     * Creates a VM function object from encoded metadata.
     * Stack (bottom to top): name, expectedArgumentCount, nodeOffset, bodyOffset, nodeFunctionType
     * Result: fn
     */
    DefineFunction = 43,
    /**
     * Returns from the current function.
     * Stack (bottom to top): value
     * Result: no direct stack result in the current frame.
     * Notes: Unwinds to the nearest function frame. On the caller side, it pushes the effective return value, with constructor semantics able to substitute `this`.
     */
    Return = 44,
    /**
     * Initiates a `return` while inside try/catch/finally control flow.
     * Stack (bottom to top): value
     * Result: no direct stack result.
     * Notes: This stages the return through pending `finally` logic when needed.
     */
    ReturnInTryCatchFinally = 45,
    /**
     * Throws the top value immediately.
     * Stack (bottom to top): value
     * Result: no result; always throws.
     */
    Throw = 46,
    /**
     * Initiates a `throw` while inside try/catch/finally control flow.
     * Stack (bottom to top): value
     * Result: no direct stack result.
     * Notes: This stages the throw through catch/finally logic when needed.
     */
    ThrowInTryCatchFinally = 47,
    /**
     * Initiates a `break` that may need to cross try/finally frames.
     * Stack (bottom to top): depth, breakAddr
     * Result: no direct stack result.
     */
    BreakInTryCatchFinally = 48,
    /**
     * Leaves the current try/catch/finally phase according to its stored resolve state.
     * Stack (bottom to top): <empty>
     * Result: no direct stack result.
     * Notes: Reads the active try frame state rather than value-stack operands.
     */
    ExitTryCatchFinally = 49,
    /**
     * Creates a try-control frame for upcoming try/catch/finally handling.
     * Stack (bottom to top): exitAddr, catchAddr, finallyAddr, catchClauseName
     * Result: no stack result.
     */
    InitTryCatch = 50,
    /**
     * Calls a property or binding by `(target, name)`.
     * Stack (bottom to top): target, name, argument * M, argumentCount
     * Result: returnValue
     * Notes: VM functions transfer control into a new frame instead of pushing synchronously. Async functions yield promises, and generator functions yield iterators.
     */
    Call = 51,
    /**
     * Calls a property or binding whose callee value was pre-read earlier.
     * Stack (bottom to top): target, name, fn, argument * M, argumentCount
     * Result: returnValue
     * Notes: Used when identifier binding resolution and callee read must happen before argument side effects.
     */
    CallResolved = 52,
    /**
     * Calls a property or binding like `Call`, but preserves local-scope eval semantics.
     * Stack (bottom to top): target, name, argument * M, argumentCount
     * Result: returnValue
     * Notes: Only differs from `Call` when the resolved function is `eval`.
     */
    CallAsEval = 53,
    /**
     * Calls a pre-read property or binding like `CallResolved`, but preserves local-scope eval semantics.
     * Stack (bottom to top): target, name, fn, argument * M, argumentCount
     * Result: returnValue
     * Notes: Only differs from `CallResolved` when the resolved function is `eval`.
     */
    CallAsEvalResolved = 54,
    /**
     * Constructs a new instance from a callable value.
     * Stack (bottom to top): fn, argument * M, argumentCount
     * Result: instanceOrConstructorReturn
     * Notes: VM constructors transfer control into a new frame instead of pushing synchronously.
     */
    New = 55,
    /**
     * Calls a callable value already on the stack.
     * Stack (bottom to top): fn, argument * M, argumentCount
     * Result: returnValue
     * Notes: VM functions transfer control into a new frame instead of pushing synchronously. Async functions yield promises, and generator functions yield iterators.
     */
    CallValue = 56,
    /**
     * Expands a prepared argument array back into the VM call stack format.
     * Stack (bottom to top): argumentArray
     * Result: argument * M, argumentCount
     * Notes: Used for spread calls/new/super without lowering to `.apply(...)`.
     */
    ExpandArgumentArray = 57,
    /**
     * Computes `typeof value`.
     * Stack (bottom to top): value
     * Result: typeofValue
     */
    Typeof = 58,
    /**
     * Applies ECMAScript `ToPropertyKey`.
     * Stack (bottom to top): value
     * Result: propertyKey
     */
    ToPropertyKey = 59,
    /**
     * Computes `typeof target[name]` / `typeof binding`.
     * Stack (bottom to top): target, name
     * Result: typeofValue
     * Notes: Missing environment bindings produce `'undefined'` instead of throwing.
     */
    TypeofReference = 60,
    /**
     * Computes `typeof` for a checked statically resolved binding slot.
     * Stack (bottom to top): scopeDepth, scopeIndex
     * Result: typeofValue
     */
    TypeofStaticReference = 61,
    /**
     * Computes `typeof` for an unchecked statically resolved binding slot.
     * Stack (bottom to top): scopeDepth, scopeIndex
     * Result: typeofValue
     */
    TypeofStaticReferenceUnchecked = 62,
    /**
     * Evaluates `left instanceof right`.
     * Stack (bottom to top): left, right
     * Result: left instanceof right
     */
    InstanceOf = 63,
    /**
     * Creates a property-name iterator for `for...in`.
     * Stack (bottom to top): value
     * Result: iterator
     */
    GetPropertyIterator = 64,
    /**
     * Creates an ECMAScript iterator record for `for...of`.
     * Stack (bottom to top): iterable
     * Result: iteratorRecord
     * Notes: Captures the iterator's `next` method during loop prologue.
     */
    GetIterator = 65,
    /**
     * Creates an ECMAScript async iterator record for `for await...of`.
     * Stack (bottom to top): iterable
     * Result: asyncIteratorRecord
     * Notes: Captures `next`, preferring `@@asyncIterator` and falling back to async-from-sync iteration.
     */
    GetAsyncIterator = 66,
    /**
     * Advances an ECMAScript iterator record.
     * Stack (bottom to top): iteratorRecord
     * Result: iteratorEntry
     */
    IteratorNext = 67,
    /**
     * Advances an ECMAScript async iterator record.
     * Stack (bottom to top): asyncIteratorRecord
     * Result: promise-like iteratorEntry
     */
    AsyncIteratorNext = 68,
    /**
     * Performs ECMAScript `IteratorClose` for a `for...of` iterator record.
     * Stack (bottom to top): iteratorRecord, suppressErrors
     * Result: no stack result.
     * Notes: `suppressErrors` is true for throw completions, where close errors do not replace the original throw.
     */
    IteratorClose = 69,
    /**
     * Advances an iterator and pushes its `IteratorResult`.
     * Stack (bottom to top): iterator
     * Result: iteratorEntry
     */
    NextEntry = 70,
    /**
     * Reads `.done` from an `IteratorResult`.
     * Stack (bottom to top): iteratorEntry
     * Result: isDone
     */
    EntryIsDone = 71,
    /**
     * Reads `.value` from an `IteratorResult`.
     * Stack (bottom to top): iteratorEntry
     * Result: entryValue
     */
    EntryGetValue = 72,
    /**
     * Creates a new array literal container.
     * Stack (bottom to top): <empty>
     * Result: array
     */
    ArrayLiteral = 73,
    /**
     * Creates a new object literal container.
     * Stack (bottom to top): <empty>
     * Result: object
     */
    ObjectLiteral = 74,
    /**
     * Copies own enumerable properties except the excluded keys into a fresh object.
     * Stack (bottom to top): source, excludedKey * N, excludedKeyCount
     * Result: restObject
     * Notes: Uses `ToPropertyKey`-style exclusion matching for string/number/symbol keys and preserves the current realm's `Object.prototype`.
     */
    ObjectRest = 75,
    /**
     * Copies own enumerable properties from a source into an existing object literal target.
     * Stack (bottom to top): target, source
     * Result: target
     */
    ObjectSpread = 76,
    /**
     * Creates a regular expression object.
     * Stack (bottom to top): source, flags
     * Result: regexp
     */
    RegexpLiteral = 77,
    /**
     * Evaluates `left in right`.
     * Stack (bottom to top): left, right
     * Result: left in right
     */
    BIn = 78,
    /**
     * Evaluates `left + right`.
     * Stack (bottom to top): left, right
     * Result: left + right
     */
    BPlus = 79,
    /**
     * Evaluates `left - right`.
     * Stack (bottom to top): left, right
     * Result: left - right
     */
    BMinus = 80,
    /**
     * Evaluates `left ^ right`.
     * Stack (bottom to top): left, right
     * Result: left ^ right
     */
    BCaret = 81,
    /**
     * Evaluates `left & right`.
     * Stack (bottom to top): left, right
     * Result: left & right
     */
    BAmpersand = 82,
    /**
     * Evaluates `left | right`.
     * Stack (bottom to top): left, right
     * Result: left | right
     */
    BBar = 83,
    /**
     * Evaluates `left > right`.
     * Stack (bottom to top): left, right
     * Result: left > right
     */
    BGreaterThan = 84,
    /**
     * Evaluates `left >> right`.
     * Stack (bottom to top): left, right
     * Result: left >> right
     */
    BGreaterThanGreaterThan = 85,
    /**
     * Evaluates `left >>> right`.
     * Stack (bottom to top): left, right
     * Result: left >>> right
     */
    BGreaterThanGreaterThanGreaterThan = 86,
    /**
     * Evaluates `left >= right`.
     * Stack (bottom to top): left, right
     * Result: left >= right
     */
    BGreaterThanEquals = 87,
    /**
     * Evaluates `left < right`.
     * Stack (bottom to top): left, right
     * Result: left < right
     */
    BLessThan = 88,
    /**
     * Evaluates `left << right`.
     * Stack (bottom to top): left, right
     * Result: left << right
     */
    BLessThanLessThan = 89,
    /**
     * Evaluates `left <= right`.
     * Stack (bottom to top): left, right
     * Result: left <= right
     */
    BLessThanEquals = 90,
    /**
     * Evaluates `left == right`.
     * Stack (bottom to top): left, right
     * Result: left == right
     */
    BEqualsEquals = 91,
    /**
     * Evaluates `left === right`.
     * Stack (bottom to top): left, right
     * Result: left === right
     */
    BEqualsEqualsEquals = 92,
    /**
     * Evaluates `left != right`.
     * Stack (bottom to top): left, right
     * Result: left != right
     */
    BExclamationEquals = 93,
    /**
     * Evaluates `left !== right`.
     * Stack (bottom to top): left, right
     * Result: left !== right
     */
    BExclamationEqualsEquals = 94,
    /**
     * Evaluates `left * right`.
     * Stack (bottom to top): left, right
     * Result: left * right
     */
    BAsterisk = 95,
    /**
     * Evaluates `left / right`.
     * Stack (bottom to top): left, right
     * Result: left / right
     */
    BSlash = 96,
    /**
     * Evaluates `left % right`.
     * Stack (bottom to top): left, right
     * Result: left % right
     */
    BPercent = 97,
    /**
     * Evaluates `left ** right`.
     * Stack (bottom to top): left, right
     * Result: left ** right
     */
    BAsteriskAsterisk = 98,
    /**
     * Evaluates `target[name] += value`.
     * Stack (bottom to top): target, name, leftValue, value
     * Result: newValue
     */
    BPlusEqual = 99,
    /**
     * Evaluates a checked statically resolved `+=`.
     * Stack (bottom to top): scopeDepth, scopeIndex, leftValue, value
     * Result: newValue
     */
    BPlusEqualStatic = 100,
    /**
     * Evaluates an unchecked statically resolved `+=`.
     * Stack (bottom to top): scopeDepth, scopeIndex, leftValue, value
     * Result: newValue
     */
    BPlusEqualStaticUnchecked = 101,
    /**
     * Evaluates `target[name] -= value`.
     * Stack (bottom to top): target, name, leftValue, value
     * Result: newValue
     */
    BMinusEqual = 102,
    /**
     * Evaluates a checked statically resolved `-=`.
     * Stack (bottom to top): scopeDepth, scopeIndex, leftValue, value
     * Result: newValue
     */
    BMinusEqualStatic = 103,
    /**
     * Evaluates an unchecked statically resolved `-=`.
     * Stack (bottom to top): scopeDepth, scopeIndex, leftValue, value
     * Result: newValue
     */
    BMinusEqualStaticUnchecked = 104,
    /**
     * Evaluates `target[name] /= value`.
     * Stack (bottom to top): target, name, leftValue, value
     * Result: newValue
     */
    BSlashEqual = 105,
    /**
     * Evaluates a checked statically resolved `/=`.
     * Stack (bottom to top): scopeDepth, scopeIndex, leftValue, value
     * Result: newValue
     */
    BSlashEqualStatic = 106,
    /**
     * Evaluates an unchecked statically resolved `/=`.
     * Stack (bottom to top): scopeDepth, scopeIndex, leftValue, value
     * Result: newValue
     */
    BSlashEqualStaticUnchecked = 107,
    /**
     * Evaluates `target[name] *= value`.
     * Stack (bottom to top): target, name, leftValue, value
     * Result: newValue
     */
    BAsteriskEqual = 108,
    /**
     * Evaluates a checked statically resolved `*=`.
     * Stack (bottom to top): scopeDepth, scopeIndex, leftValue, value
     * Result: newValue
     */
    BAsteriskEqualStatic = 109,
    /**
     * Evaluates an unchecked statically resolved `*=`.
     * Stack (bottom to top): scopeDepth, scopeIndex, leftValue, value
     * Result: newValue
     */
    BAsteriskEqualStaticUnchecked = 110,
    /**
     * Evaluates `target[name] >>>= value`.
     * Stack (bottom to top): target, name, leftValue, value
     * Result: newValue
     */
    BGreaterThanGreaterThanGreaterThanEqual = 111,
    /**
     * Evaluates a checked statically resolved `>>>=`.
     * Stack (bottom to top): scopeDepth, scopeIndex, leftValue, value
     * Result: newValue
     */
    BGreaterThanGreaterThanGreaterThanEqualStatic = 112,
    /**
     * Evaluates an unchecked statically resolved `>>>=`.
     * Stack (bottom to top): scopeDepth, scopeIndex, leftValue, value
     * Result: newValue
     */
    BGreaterThanGreaterThanGreaterThanEqualStaticUnchecked = 113,
    /**
     * Deletes a property or binding target.
     * Stack (bottom to top): target, name
     * Result: deleteSucceeded
     */
    Delete = 114,
    /**
     * Throws a `ReferenceError` from the provided message.
     * Stack (bottom to top): message
     * Result: no result; always throws.
     */
    ThrowReferenceError = 115,
    /**
     * Evaluates `target[name]--` and returns the previous value.
     * Stack (bottom to top): target, name
     * Result: oldValue
     */
    PostFixMinusMinus = 116,
    /**
     * Evaluates a checked statically resolved `--` and returns the previous value.
     * Stack (bottom to top): scopeDepth, scopeIndex
     * Result: oldValue
     */
    PostFixMinusMinusStatic = 117,
    /**
     * Evaluates an unchecked statically resolved `--` and returns the previous value.
     * Stack (bottom to top): scopeDepth, scopeIndex
     * Result: oldValue
     */
    PostFixMinusMinusStaticUnchecked = 118,
    /**
     * Evaluates `target[name]++` and returns the previous value.
     * Stack (bottom to top): target, name
     * Result: oldValue
     */
    PostFixPlusPlus = 119,
    /**
     * Evaluates a checked statically resolved `++` and returns the previous value.
     * Stack (bottom to top): scopeDepth, scopeIndex
     * Result: oldValue
     */
    PostFixPlusPlusStatic = 120,
    /**
     * Evaluates an unchecked statically resolved `++` and returns the previous value.
     * Stack (bottom to top): scopeDepth, scopeIndex
     * Result: oldValue
     */
    PostFixPlusPlusStaticUnchecked = 121,
    /**
     * Applies unary `+`.
     * Stack (bottom to top): value
     * Result: +value
     */
    PrefixUnaryPlus = 122,
    /**
     * Applies unary `-`.
     * Stack (bottom to top): value
     * Result: -value
     */
    PrefixUnaryMinus = 123,
    /**
     * Applies logical negation.
     * Stack (bottom to top): value
     * Result: !value
     */
    PrefixExclamation = 124,
    /**
     * Applies bitwise NOT.
     * Stack (bottom to top): value
     * Result: ~value
     */
    PrefixTilde = 125,
    /**
     * Evaluates `++target[name]`.
     * Stack (bottom to top): target, name
     * Result: newValue
     */
    PrefixPlusPlus = 126,
    /**
     * Evaluates a checked statically resolved prefix `++`.
     * Stack (bottom to top): scopeDepth, scopeIndex
     * Result: newValue
     */
    PrefixPlusPlusStatic = 127,
    /**
     * Evaluates an unchecked statically resolved prefix `++`.
     * Stack (bottom to top): scopeDepth, scopeIndex
     * Result: newValue
     */
    PrefixPlusPlusStaticUnchecked = 128,
    /**
     * Evaluates `--target[name]`.
     * Stack (bottom to top): target, name
     * Result: newValue
     */
    PrefixMinusMinus = 129,
    /**
     * Evaluates a checked statically resolved prefix `--`.
     * Stack (bottom to top): scopeDepth, scopeIndex
     * Result: newValue
     */
    PrefixMinusMinusStatic = 130,
    /**
     * Evaluates an unchecked statically resolved prefix `--`.
     * Stack (bottom to top): scopeDepth, scopeIndex
     * Result: newValue
     */
    PrefixMinusMinusStaticUnchecked = 131,
    /**
     * Triggers debugger instrumentation.
     * Stack (bottom to top): <empty>
     * Result: no stack result.
     * Notes: Invokes the registered debug callback or falls back to the host `debugger` statement.
     */
    Debugger = 132,
    /**
     * Creates a class constructor function and wires its prototype chain.
     * Stack (bottom to top): ctorFn, superClass, className
     * Result: classFn
     * Notes: Without a constructor, `ctorFn` is `undefined`, or `null` if the class has an `extends`. A default constructor is
     * synthesized then.
     */
    CreateClass = 133,
    /**
     * Defines a method and preserves the target object.
     * Stack (bottom to top): object, name, fn, enumerable
     * Result: object
     */
    DefineMethod = 134,
    /**
     * Defines a non-enumerable getter and preserves the target object.
     * Stack (bottom to top): object, name, fn
     * Result: object
     * Notes: Preserves any existing setter on that property.
     */
    DefineGetter = 135,
    /**
     * Defines a non-enumerable setter and preserves the target object.
     * Stack (bottom to top): object, name, fn
     * Result: object
     * Notes: Preserves any existing getter on that property.
     */
    DefineSetter = 136,
    /**
     * Suspends a generator and yields the provided value.
     * Stack (bottom to top): value
     * Result: no immediate stack result.
     * Notes: On suspension it returns `{ value, done: false }` to the caller or host.
     */
    Yield = 137,
    /**
     * Finalizes resumption of a suspended `yield` expression.
     * Stack (bottom to top): resumeValue
     * Result: resumeValue
     * Notes: If the caller resumed with `.throw()` or `.return()`, this consumes the resume value and transfers control instead.
     */
    YieldResume = 138,
    /**
     * Starts or resumes `yield*` delegation.
     * Stack (bottom to top): iterable on first entry; resumeValue or delegatedResult on later entries
     * Result: delegateReturnValue when delegation completes
     * Notes: May suspend repeatedly, forward `.throw()` / `.return()`, or re-enter with a delegated iterator result.
     */
    YieldStar = 139,
    /**
     * Suspends async execution until the awaited value settles.
     * Stack (bottom to top): value
     * Result: no immediate stack result.
     * Notes: The async runner later pushes the resolved value back onto the stack or resumes with a pending throw on rejection.
     */
    Await = 140,
    /**
     * Calls `super(...)` during derived-constructor initialization.
     * Stack (bottom to top): newTarget, fn, argument * M, argumentCount
     * Result: constructedThis
     * Notes: The caller may keep additional setup values below these operands; they are preserved.
     */
    SuperCall = 141,
    /**
     * Appends all values from an iterable into an existing array.
     * Stack (bottom to top): array, iterable
     * Result: array
     */
    ArraySpread = 142,
    /**
     * Creates and caches a frozen tagged-template object for the current site.
     * Stack (bottom to top): rawPart * N, cookedPart * N, partCount
     * Result: templateObject
     * Notes: Reuses the same object for the same program site and realm, and defines a frozen non-enumerable `raw` array.
     */
    TemplateObject = 143,
    /**
     * Creates a `super` property reference from a captured receiver and raw property name.
     * Stack (bottom to top): actualThis, propertyName
     * Result: superReference, propertyName
     * Notes: Captures the current home object's prototype before later ToPropertyKey conversion.
     */
    MakeSuperReference = 144,
    /** Register a field initializer with its property key or class-local private brand. */
    DefineClassField = 145,
    /** Run queued static elements in declaration order, retaining the constructor. */
    InitializeStaticElements = 146,
    /** Queue a static block with the constructor as its home object. */
    DefineStaticBlock = 147,
    /** Allocate a class-local private name before evaluating computed keys. */
    CreatePrivateName = 148,
    /** Attach a private method or accessor to its private name. */
    DefinePrivateMethod = 149,
    AddDisposableResource = 150,
    DisposeResources = 151,
    /**
     * Reports why the running `finally` region was entered.
     * Stack (bottom to top): <empty>
     * Result: `ResolveType.throw`, `ResolveType.return`, or 0 for anything else
     */
    PendingCompletion = 152,
    DefineAutoAccessor = 153,
    CollectDecorators = 154,
    BeginDecorators = 155,
    DefineDecoratedMethod = 156,
    ApplyDecorators = 157,
    FinishDecorators = 158,
    /** Converts the top of stack to a string using ES262 `ToString` (`ToPrimitive(..., "string")`). */
    ToString = 159,
    /** Throws a TypeError if the top of stack is null or undefined. Leaves the value. */
    RequireObjectCoercible = 160,
    /** Throws a TypeError if the top of stack is not an iterator result object. Leaves the value. */
    RequireIteratorResult = 161,
    /**
     * Calls `return` of the iterator of a `for await...of` loop.
     * Stack (bottom to top): asyncIteratorRecord
     * Result: `{ value }` with the value to await, or undefined if there is no such method
     */
    AsyncIteratorReturn = 162,
    /**
     * Finds the variable environment that a function declared in a block is also copied to.
     * Stack (bottom to top): name
     * Result: a reference for `Set`, or undefined if the function was not hoisted
     */
    ResolveFunctionVar = 163,
    /**
     * Tests for exactly `null` or `undefined`, as `??` and `?.` do. `== null` also accepts an object like `document.all`.
     * Stack (bottom to top): value
     * Result: boolean
     */
    IsNullish = 164,
    /**
     * Does nothing. It follows each `Debugger`, so that a program that stops there still is at the `debugger` statement,
     * and not at the statement after it, or at the end of the function.
     * Stack (bottom to top): <empty>
     * Result: no stack result.
     */
    AfterDebugger = 165,
    /**
     * Makes the running code strict or sloppy. All parts of a class are strict, also those that the code around it evaluates.
     * Stack (bottom to top): isStrict
     * Result: no stack result.
     */
    SetStrict = 166
}
export declare const enum ResolveType {
    normal = 0,
    throw = 1,
    return = 2,
    break = 3
}
/** What the Rust VM asks of the compiler for `eval` and the like, see `vm_compile_flags` */
export declare const enum EvalFlag {
    RuntimeEval = 1,
    /** The code that calls `eval` is strict. */
    Strict = 2,
    NewTarget = 4,
    SuperProperty = 8,
    InClassInitializer = 16,
    /** The code is in a derived constructor, so it may call `super()`. */
    SuperCall = 32
}
export declare const enum FunctionTypes {
    SourceFile = 0,
    SourceFileInPlace = 1,
    EvalSourceFileInPlace = 2,
    FunctionDeclaration = 3,
    FunctionExpression = 4,
    ArrowFunction = 5,
    MethodDeclaration = 6,
    GetAccessor = 7,
    SetAccessor = 8,
    Constructor = 9,
    GeneratorDeclaration = 10,
    GeneratorExpression = 11,
    GeneratorMethod = 12,
    AsyncGeneratorDeclaration = 13,
    AsyncGeneratorExpression = 14,
    AsyncGeneratorMethod = 15,
    AsyncFunctionDeclaration = 16,
    AsyncFunctionExpression = 17,
    AsyncArrowFunction = 18,
    AsyncMethod = 19,
    DerivedConstructor = 20
}
