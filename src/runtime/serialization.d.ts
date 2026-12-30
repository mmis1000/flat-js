import { FunctionTypes } from "../compiler";
import { VmAsyncSession, type VmAsyncSessionBuiltinId, type VmAsyncSessionRestoreShellOptions, type VmPromiseState } from "./async-session";
import { Execution, GeneratorResumeKind, RuntimeAdmitValue, RuntimeAsyncHost } from "./shared";
import type { DebugCallback } from "./opcodes/types";
type PrimitiveSnapshotValue = {
    t: 'undefined';
} | {
    t: 'null';
} | {
    t: 'boolean';
    v: boolean;
} | {
    t: 'string';
    v: string;
} | {
    t: 'number';
    v: number | 'NaN' | 'Infinity' | '-Infinity' | '-0';
} | {
    t: 'bigint';
    v: string;
} | {
    t: 'tdz';
} | {
    t: 'symbol';
    v: WellKnownSymbolName;
};
type SnapshotValue = PrimitiveSnapshotValue | {
    t: 'ref';
    id: number;
} | {
    t: 'host';
    id: string;
} | {
    t: 'builtin';
    id: BuiltinRefId;
} | {
    t: 'vmAsyncBuiltin';
    id: VmAsyncSessionBuiltinId;
};
type SnapshotKey = {
    t: 'string';
    v: string;
} | {
    t: 'internal';
    v: InternalSymbolName;
} | {
    t: 'symbol';
    v: WellKnownSymbolName;
};
type SnapshotDescriptor = {
    key: SnapshotKey;
    configurable?: boolean;
    enumerable?: boolean;
} & ({
    kind: 'data';
    writable?: boolean;
    value: SnapshotValue;
} | {
    kind: 'accessor';
    get?: SnapshotValue;
    set?: SnapshotValue;
});
type SnapshotFunctionDescriptor = {
    name: string;
    type: FunctionTypes;
    offset: number;
    bodyOffset: number;
    scopes: SnapshotValue;
    programSection: SnapshotValue;
    globalThis: SnapshotValue;
    homeObject?: SnapshotValue;
};
type SnapshotDefaultClassConstructor = {
    name: string;
    superClass?: SnapshotValue;
};
type SnapshotBoundFunction = {
    function: SnapshotValue;
    self: SnapshotValue;
    arguments: SnapshotValue[];
};
type SnapshotGeneratorPendingAction = {
    type: GeneratorResumeKind.Throw | GeneratorResumeKind.Return;
    value: SnapshotValue;
};
type SnapshotGeneratorState = {
    stack: SnapshotValue;
    ptr: number;
    completed: boolean;
    started: boolean;
    pendingAction: SnapshotGeneratorPendingAction | null;
    baseFrame: SnapshotValue;
};
type SnapshotGeneratorMethodName = 'next' | 'throw' | 'return' | 'iterator';
type SnapshotGeneratorMethod = {
    generator: SnapshotValue;
    method: SnapshotGeneratorMethodName;
};
type SnapshotRecord = {
    id: number;
    kind: 'object' | 'array' | 'function' | 'frame' | 'map' | 'set' | 'weakMap' | 'weakSet';
    extensible: boolean;
    prototype: SnapshotValue;
    descriptors: SnapshotDescriptor[];
    programSource?: string;
    functionDescriptor?: SnapshotFunctionDescriptor;
    defaultClassConstructor?: SnapshotDefaultClassConstructor;
    boundFunction?: SnapshotBoundFunction;
    generatorState?: SnapshotGeneratorState;
    generatorMethod?: SnapshotGeneratorMethod;
    frameGenerator?: SnapshotValue;
    entries?: Array<[SnapshotValue, SnapshotValue]>;
    values?: SnapshotValue[];
};
type SnapshotHostOverlay = {
    id: string;
    descriptors: SnapshotDescriptor[];
    deleted: SnapshotKey[];
};
export type ExecutionSnapshot = {
    version: 1;
    source: string;
    ptr: number;
    evalResult: SnapshotValue;
    stack: SnapshotValue;
    records: SnapshotRecord[];
    hostOverlays?: SnapshotHostOverlay[];
};
type SnapshotExecutionState = {
    ptr: number;
    evalResult: SnapshotValue;
    stack: SnapshotValue;
};
type SnapshotVmPromiseReaction = {
    type: 'then';
    kind: 'fulfilled' | 'rejected';
    handler: SnapshotValue;
    result: number;
} | {
    type: 'await';
    kind: 'fulfilled' | 'rejected';
    task: number;
};
type SnapshotVmPromiseRecord = {
    id: number;
    promise: SnapshotValue;
    state: VmPromiseState;
    value: SnapshotValue;
    fulfillReactions: SnapshotVmPromiseReaction[];
    rejectReactions: SnapshotVmPromiseReaction[];
};
type SnapshotVmJob = {
    id: number;
    type: 'then';
    reaction: SnapshotVmPromiseReaction & {
        type: 'then';
    };
    argument: SnapshotValue;
    execution?: number;
} | {
    id: number;
    type: 'asyncContinuation';
    task: number;
    kind: 'fulfilled' | 'rejected';
    argument: SnapshotValue;
} | {
    id: number;
    type: 'asyncStart';
    task: number;
};
type SnapshotVmAsyncTask = {
    id: number;
    execution: number;
    promise: number;
};
type SnapshotVmTimerRecord = {
    id: number;
    dueTick: number;
    promise: number;
    value: SnapshotValue;
};
type SnapshotVmExecutionRecord = {
    id: number;
    state: SnapshotExecutionState;
};
export type VmAsyncSessionSnapshot = {
    version: 1;
    source: string;
    program: SnapshotValue;
    globalThis: SnapshotValue;
    mainExecution: number;
    executions: SnapshotVmExecutionRecord[];
    promises: SnapshotVmPromiseRecord[];
    asyncTasks: SnapshotVmAsyncTask[];
    jobs: SnapshotVmJob[];
    timers: SnapshotVmTimerRecord[];
    activeJob: SnapshotVmJob | null;
    currentTick: number;
    nextPromiseId: number;
    nextJobId: number;
    nextTimerId: number;
    nextAsyncTaskId: number;
    mainDone: boolean;
    paused: boolean;
    pausedPtr?: number;
    pausedExecution?: number;
    records: SnapshotRecord[];
    hostOverlays?: SnapshotHostOverlay[];
};
export type HostCapabilityDescriptorOverlay = {
    descriptors: Array<[PropertyKey, PropertyDescriptor]>;
    deleted: PropertyKey[];
};
export type HostCapabilityRegistry = {
    getId(value: unknown): string | undefined;
    getValue(id: string): unknown;
    getMutationReason?(value: unknown): string | undefined;
    getDescriptorOverlay?(value: unknown): HostCapabilityDescriptorOverlay | undefined;
};
type SnapshotOptions = {
    hostRegistry?: HostCapabilityRegistry;
};
export type CheckpointableAdmission = (value: unknown, path?: string) => void;
type SerializableHostObjectRedirectOptions = {
    globalThis?: any;
    functionRedirects?: WeakMap<Function, Function>;
};
type RestoreOptions = {
    hostRegistry?: HostCapabilityRegistry;
    compileFunction?: typeof import('../compiler').compile;
    functionRedirects?: WeakMap<Function, Function>;
    getDebugFunction?: () => null | DebugCallback;
    admitValue?: RuntimeAdmitValue;
    asyncHost?: RuntimeAsyncHost | null;
    vmAsyncSession?: VmAsyncSession;
};
declare const SNAPSHOT_HISTORY_VERSION = 1;
export type SnapshotCheckpointKind = 'execution' | 'vmAsyncSession';
type SnapshotCheckpointOptions = {
    id?: string;
    parentId?: string;
    label?: string;
    createdAt?: string;
    debugPausePtr?: number;
};
export type ExecutionSnapshotCheckpoint = {
    id: string;
    parentId?: string;
    label?: string;
    createdAt?: string;
    debugPausePtr?: number;
    kind: 'execution';
    snapshot: ExecutionSnapshot;
};
export type VmAsyncSessionSnapshotCheckpoint = {
    id: string;
    parentId?: string;
    label?: string;
    createdAt?: string;
    debugPausePtr?: number;
    kind: 'vmAsyncSession';
    snapshot: VmAsyncSessionSnapshot;
};
export type SnapshotCheckpoint = ExecutionSnapshotCheckpoint | VmAsyncSessionSnapshotCheckpoint;
export type SnapshotHistory = {
    version: typeof SNAPSHOT_HISTORY_VERSION;
    rootIds: string[];
    headId?: string;
    checkpoints: SnapshotCheckpoint[];
};
export type SnapshotHistoryRetentionPolicy = {
    maxCheckpoints: number;
    preserveHeadLineage?: boolean;
};
export declare const applySnapshotHistoryRetentionPolicy: (history: SnapshotHistory, policy: SnapshotHistoryRetentionPolicy) => SnapshotHistory;
export declare class UnsupportedSerializationError extends Error {
    readonly reason: string;
    readonly path: string;
    constructor(reason: string, path: string);
}
export declare function createHostRegistry(entries: Iterable<[string, unknown]> | Record<string, unknown>): HostCapabilityRegistry;
export declare const serializeExecutionSnapshot: (snapshot: ExecutionSnapshot) => string;
export declare const parseExecutionSnapshot: (text: string) => ExecutionSnapshot;
export declare const serializeVmAsyncSessionSnapshot: (snapshot: VmAsyncSessionSnapshot) => string;
export declare const parseVmAsyncSessionSnapshot: (text: string) => VmAsyncSessionSnapshot;
type InternalSymbolName = 'SCOPE_FLAGS' | 'SCOPE_STATIC_SLOTS' | 'SCOPE_STATIC_STORE' | 'SCOPE_DEBUG_PTR' | 'SCOPE_WITH_OBJECT' | 'SCOPE_REJECT_EVAL_ARGUMENTS_VAR' | 'IDENTIFIER_REFERENCE_FRAME' | 'IDENTIFIER_REFERENCE_SCOPE' | 'SUPER_REFERENCE_BASE' | 'SUPER_REFERENCE_THIS';
type WellKnownSymbolName = 'iterator' | 'asyncIterator' | 'toPrimitive' | 'toStringTag' | 'unscopables';
type BuiltinRefId = 'Object.prototype' | 'Array.prototype' | 'Function.prototype' | 'RegExp.prototype' | 'Date.prototype' | 'Map.prototype' | 'Set.prototype' | 'WeakMap.prototype' | 'WeakSet.prototype' | 'Promise.prototype' | 'Array.prototype[Symbol.iterator]' | 'String.prototype[Symbol.iterator]' | 'ThrowTypeError' | 'AsyncFunction.prototype' | 'GeneratorFunction' | 'GeneratorFunction.prototype' | 'Generator.prototype' | 'GeneratorIterator.prototype';
export declare const createSerializableHostObjectRedirects: (options?: SerializableHostObjectRedirectOptions) => WeakMap<Function, Function>;
export declare const createCheckpointableAdmission: (options?: SnapshotOptions) => CheckpointableAdmission;
export declare const createSnapshotHistory: () => SnapshotHistory;
export declare const appendExecutionSnapshotCheckpoint: (history: SnapshotHistory, execution: Execution, options?: SnapshotOptions, checkpoint?: SnapshotCheckpointOptions) => SnapshotHistory;
export declare const appendVmAsyncSessionSnapshotCheckpoint: (history: SnapshotHistory, session: VmAsyncSession, options?: VmAsyncSessionSnapshotOptions, checkpoint?: SnapshotCheckpointOptions) => SnapshotHistory;
export declare const serializeSnapshotHistory: (history: SnapshotHistory) => string;
export declare const parseSnapshotHistory: (text: string) => SnapshotHistory;
export declare const restoreExecutionCheckpoint: (history: SnapshotHistory, checkpointId: string, options?: RestoreOptions) => Execution;
export declare const restoreVmAsyncSessionCheckpoint: (history: SnapshotHistory, checkpointId: string, options?: VmAsyncSessionRestoreOptions) => VmAsyncSession;
export declare const snapshotExecution: (execution: Execution, options?: SnapshotOptions) => ExecutionSnapshot;
export declare const restoreExecution: (snapshot: ExecutionSnapshot, options?: RestoreOptions) => Execution;
export type VmAsyncSessionSnapshotOptions = SnapshotOptions;
export type VmAsyncSessionRestoreOptions = VmAsyncSessionRestoreShellOptions & {
    hostRegistry?: HostCapabilityRegistry;
};
export declare const snapshotVmAsyncSession: (session: VmAsyncSession, options?: VmAsyncSessionSnapshotOptions) => VmAsyncSessionSnapshot;
export declare const restoreVmAsyncSession: (snapshot: VmAsyncSessionSnapshot, options?: VmAsyncSessionRestoreOptions) => VmAsyncSession;
export declare function snapshotModuleExecutions(roots: {
    execution: Execution;
    meta: object;
}[], hostRegistry: HostCapabilityRegistry): {
    states: {
        execution: SnapshotExecutionState;
        meta: SnapshotValue;
    }[];
    graph: ExecutionSnapshot;
};
export declare function restoreModuleExecutions(snapshot: ReturnType<typeof snapshotModuleExecutions>, options: RestoreOptions, globalThis: object): {
    execution: Execution;
    meta: object;
}[];
export {};
