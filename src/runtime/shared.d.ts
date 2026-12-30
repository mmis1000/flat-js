import { FunctionTypes, InvokeType, ResolveType, TryCatchFinallyState, VariableType } from "../compiler";
import { TEXT_DADA_MASK, isSmallNumber, literalPoolWordMask } from "../compiler/shared";
declare const decodeLiteralFromProgram: (program: number[], pos: number) => any;
/** Pool entry starts at `pos` (`label` word). Same buffer shares one sparse cache so literals decode once per program. */
declare const literalPoolCache: WeakMap<number[], any[]>;
declare const getLiteralFromPool: (program: number[], pos: number) => any;
export declare const enum FunctionMethod {
    Call = 0,
    Apply = 1,
    Bind = 2
}
declare const functionMethods: WeakMap<Function, FunctionMethod>;
export declare const enum RealmField {
    ArrayIterator = 0,
    PromiseResolve = 1,
    PromiseThen = 2,
    ErrorConstructors = 3
}
declare const hasRealmIntrinsics: (global: object) => boolean;
declare const getRealmIntrinsics: (global: object) => {
    Object: ObjectConstructor;
    JSON: JSON;
    Array: ArrayConstructor;
    0: () => ArrayIterator<any>;
    RegExp: RegExpConstructor;
    Function: FunctionConstructor;
    eval: typeof eval;
    apply: typeof Reflect.apply;
    set: typeof Reflect.set;
    defineProperty: <T>(o: T, p: PropertyKey, attributes: PropertyDescriptor & ThisType<any>) => T;
    construct: typeof Reflect.construct;
    Promise: PromiseConstructor;
    1: {
        (): Promise<void>;
        <T>(value: T): Promise<Awaited<T>>;
        <T>(value: T | PromiseLike<T>): Promise<Awaited<T>>;
    };
    2: <TResult1 = any, TResult2 = never>(onfulfilled?: ((value: any) => TResult1 | PromiseLike<TResult1>) | null | undefined, onrejected?: ((reason: any) => TResult2 | PromiseLike<TResult2>) | null | undefined) => Promise<TResult1 | TResult2>;
    3: Map<Function, ErrorConstructor>;
    AggregateError: AggregateErrorConstructor;
    SuppressedError: (new (error: unknown, suppressed: unknown) => Error) | null;
};
declare const getRealmObject: (global: object) => ObjectConstructor;
/** Intrinsic `Function` from this realm; used to detect `Function(...)` / `new Function(...)` like `eval`. */
declare const HOST_FUNCTION: any;
/** The hidden binding in which an eval records whether its function in a block was hoisted. */
declare const blockFunctionMarker: (name: string) => string;
declare const toPropertyKey: (value: unknown) => PropertyKey;
declare const toNumeric: (value: unknown) => number | bigint;
export declare const enum FrameType {
    Function = 0,
    Try = 1
}
export declare const enum DynamicFunctionKind {
    Function = 0,
    Generator = 1,
    AsyncGenerator = 2
}
export declare const enum GeneratorResumeKind {
    Next = 0,
    Throw = 1,
    Return = 2
}
export type Scope = Record<string, any>;
export declare const enum Fields {
    type = 0,
    savedScopes = 1,
    scopes = 2,
    valueStack = 3,
    return = 4,
    catch = 5,
    finally = 6,
    variable = 7,
    name = 8,
    tdz = 9,
    immutable = 10,
    value = 11,
    offset = 12,
    state = 13,
    resolveType = 14,
    exit = 15,
    function = 16,
    self = 17,
    arguments = 18,
    invokeType = 19,
    ptr = 20,
    stack = 21,
    setDebugFunction = 22,
    step = 23,
    programSection = 24,
    evalResult = 25,
    newTarget = 26,
    break = 27,
    depth = 28,
    globalThis = 29,
    strict = 30,
    done = 31,
    yield = 32,
    await = 33,
    delegate = 34,
    pushValue = 35,
    setPendingThrow = 36,
    error = 37,
    generator = 38,
    variableEnvironment = 39,
    bodyOffset = 40,
    completed = 41,
    started = 42,
    pendingAction = 43,
    baseFrame = 44,
    gen = 45,
    execution = 46,
    delegateIterator = 47,
    delegatePhase = 48,
    delegateMode = 49,
    names = 50,
    flags = 51,
    values = 52,
    savedEvalResult = 53,
    homeObject = 54,
    delegateAsyncFromSync = 55,
    delegateAwaitDone = 56,
    delegateNextMethod = 57,
    asyncYieldResumeAwaitReturn = 58,
    resources = 59,
    awaitingDisposal = 60
}
interface BaseFrame {
    [Fields.type]: FrameType;
    [Fields.programSection]: number[];
    [Fields.scopes]: Scope[];
    [Fields.globalThis]: any;
    [Fields.strict]?: boolean;
    [Fields.valueStack]: any[];
    [Fields.generator]?: any;
    [Fields.variableEnvironment]?: Scope | null;
}
interface FunctionFrame extends BaseFrame {
    [Fields.type]: FrameType.Function;
    [Fields.return]: number;
    [Fields.invokeType]: InvokeType;
    [Fields.function]: unknown;
    [Fields.name]: string;
}
interface TryFrame extends BaseFrame {
    [Fields.type]: FrameType.Try;
    [Fields.savedScopes]: Scope[];
    [Fields.scopes]: Scope[];
    [Fields.valueStack]: any[];
    [Fields.state]: TryCatchFinallyState;
    [Fields.resolveType]: ResolveType;
    [Fields.value]: any;
    /** address */
    [Fields.catch]: number;
    /** address */
    [Fields.finally]: number;
    /** address */
    [Fields.exit]: number;
    /** address */
    [Fields.break]: number;
    /** how deep did it break out, jump to the break address on reach 0 */
    [Fields.depth]: number;
    [Fields.variable]: string;
    [Fields.savedEvalResult]: unknown;
    [Fields.resources]?: [unknown, Function | undefined, boolean, boolean][];
    [Fields.awaitingDisposal]?: boolean;
}
export type Frame = FunctionFrame | TryFrame;
export type Stack = Frame[];
type VariableRecord = {
    [Fields.type]: VariableType;
    [Fields.name]: string;
};
export declare const enum VariableFlags {
    None = 0,
    Immutable = 1,
    SloppySilentImmutable = 2,
    Lexical = 4,
    Deletable = 8
}
type StaticVariableStore = {
    [Fields.names]: string[];
    [Fields.flags]: number[];
    [Fields.values]: any[];
};
declare const SCOPE_FLAGS: unique symbol;
declare const SCOPE_STATIC_SLOTS: unique symbol;
declare const SCOPE_STATIC_STORE: unique symbol;
declare const SCOPE_DEBUG_PTR: unique symbol;
declare const SCOPE_WITH_OBJECT: unique symbol;
declare const SCOPE_REJECT_EVAL_ARGUMENTS_VAR: unique symbol;
declare const IDENTIFIER_REFERENCE_FRAME: unique symbol;
declare const IDENTIFIER_REFERENCE_SCOPE: unique symbol;
declare const SUPER_REFERENCE_BASE: unique symbol;
declare const SUPER_REFERENCE_THIS: unique symbol;
type IdentifierReference = {
    [IDENTIFIER_REFERENCE_FRAME]: Frame;
    [IDENTIFIER_REFERENCE_SCOPE]: Scope | null;
};
type SuperReference = {
    [SUPER_REFERENCE_BASE]: unknown;
    [SUPER_REFERENCE_THIS]: unknown;
};
type ScopeWithInternals = Scope & {
    [SCOPE_FLAGS]?: Record<string, number>;
    [SCOPE_STATIC_SLOTS]?: Record<string, number>;
    [SCOPE_STATIC_STORE]?: StaticVariableStore;
    [SCOPE_DEBUG_PTR]?: number;
    [SCOPE_WITH_OBJECT]?: object;
    [SCOPE_REJECT_EVAL_ARGUMENTS_VAR]?: boolean;
};
declare const getScopeInternal: (scope: Scope) => ScopeWithInternals;
declare const prepareGlobalScope: (scope: ScopeWithInternals) => void;
declare const strictArgumentsThrower: () => any;
declare const is_not_defined = " is not defined";
declare const is_a_constant = " is a constant";
declare const vmOwnedObjects: WeakSet<object>;
declare const markVmOwned: <T extends object>(value: T) => T;
declare const realmRecord: <T extends object>(global: object, record: T) => T;
declare const realmFunction: <T extends Function>(global: object, fn: T) => T;
declare const resumeGeneratorFromHost: (state: GeneratorState, method: GeneratorResumeKind, value: unknown) => Execution;
declare const generatorResult: (state: GeneratorState, value: unknown, done: boolean) => IteratorResult<unknown>;
declare const setGeneratorMethodPrototypes: (global: object, gen: any, iterator: symbol) => void;
declare const createRealmArray: (global: object, values?: any[]) => any[];
declare const getEmptyObject: () => Record<PropertyKey, any>;
declare const TDZ_VALUE: unique symbol;
declare const privateFieldBrands: WeakMap<object, PropertyDescriptor | null>;
declare const toReferencePropertyKey: (target: unknown, name: unknown) => PropertyKey;
declare const staticInitializers: WeakMap<Function, ((receiver: object) => void)[]>;
declare const instanceInitializers: WeakMap<Function, ((instance: object) => void)[]>;
declare const initializeInstanceFields: (ctor: Function, instance: object) => void;
export type ResultStep = {
    [Fields.done]: false;
    [Fields.yield]?: undefined;
    [Fields.await]?: undefined;
};
export type ResultDone = {
    [Fields.done]: true;
    [Fields.value]: unknown;
    [Fields.evalResult]: unknown;
    [Fields.yield]?: undefined;
    [Fields.await]?: undefined;
};
export type ResultYield = {
    [Fields.done]: false;
    [Fields.yield]: true;
    [Fields.await]?: undefined;
    [Fields.value]: unknown;
    [Fields.delegate]?: Iterator<unknown>;
};
export type ResultAwait = {
    [Fields.done]: false;
    [Fields.await]: true;
    [Fields.yield]?: undefined;
    [Fields.value]: unknown;
};
export type Result = ResultStep | ResultDone | ResultYield | ResultAwait;
declare const isResultYield: (r: Result) => r is ResultYield;
declare const isResultDone: (r: Result) => r is ResultDone;
declare const isIteratorYieldDone: (x: unknown) => x is {
    value: unknown;
    done: boolean;
};
/** ECMA-262 GetIterator: @@iterator must be present and callable; result must be an object. */
declare const getIteratorMethod: (iterable: unknown, intrinsic: ObjectConstructor, key: symbol) => any;
declare const getIterator: (iterable: unknown, method: unknown) => any;
/** ECMA-262 IteratorRecord creation captures the `next` method once. It is only checked when called. */
declare const getIteratorRecord: (iterable: unknown, intrinsic: ObjectConstructor) => IteratorRecord;
declare const getAsyncIteratorRecord: (iterable: unknown, intrinsic: ObjectConstructor) => IteratorRecord;
declare const iteratorNext: (iterator: {
    next: unknown;
}, value?: unknown) => any;
declare const iteratorRecordNext: (record: IteratorRecord, value?: unknown) => any;
declare const nativeAwait: (value: unknown, fulfilled: (value: unknown) => unknown, rejected: (error: unknown) => unknown) => Promise<unknown>;
declare const registerRealmAwait: (global: object, operation: typeof nativeAwait) => void;
declare const getRealmAwait: (global: object) => (value: unknown, fulfilled: (value: unknown) => unknown, rejected: (error: unknown) => unknown) => Promise<unknown>;
declare const getAsyncFunctionPrototype: (global: object) => any;
declare const asyncIteratorRecordNext: (record: IteratorRecord, awaitValue: typeof nativeAwait) => any;
declare const iteratorClose: (record: IteratorRecord, suppressErrors: boolean) => void;
declare const asyncIteratorReturn: (record: IteratorRecord) => {
    value: unknown;
} | undefined;
declare const iteratorComplete: (result: {
    done?: unknown;
}) => boolean;
declare const assertIteratorResult: (result: unknown) => object;
type RefinedEnvSet = Omit<WeakSet<Frame>, 'has'> & {
    has(value: Frame): boolean;
    has(value: any): value is Frame;
};
type Context = Record<string, any> | Frame;
type IteratorRecord = {
    iterator: any;
    next?: Function;
    done: boolean;
    asyncFromSync?: boolean;
    kind?: 'array';
    index?: number;
};
type DefaultClassConstructorInfo = {
    name: string;
    superClass?: unknown;
};
type RuntimeAdmitValue = (value: unknown, path: string) => void;
export type ScopeDebugEntry = [string, unknown, boolean];
type Execution = {
    [Fields.ptr]: number;
    [Fields.evalResult]: unknown;
    readonly [Fields.stack]: Stack;
    readonly [Fields.scopes]: Scope[];
    [Fields.step]: (debug?: boolean) => Result;
    [Fields.pushValue](value: unknown): void;
    [Fields.setPendingThrow](error: unknown): void;
};
type FunctionDescriptor = {
    [Fields.name]: string;
    [Fields.type]: FunctionTypes;
    [Fields.offset]: number;
    [Fields.bodyOffset]: number;
    [Fields.scopes]: Scope[];
    [Fields.programSection]: number[];
    [Fields.globalThis]: any;
    [Fields.homeObject]?: object;
};
declare const isGeneratorType: (t: FunctionTypes) => t is FunctionTypes.GeneratorDeclaration | FunctionTypes.GeneratorExpression | FunctionTypes.GeneratorMethod;
declare const isAsyncGeneratorType: (t: FunctionTypes) => t is FunctionTypes.AsyncGeneratorDeclaration | FunctionTypes.AsyncGeneratorExpression | FunctionTypes.AsyncGeneratorMethod;
declare const isAsyncType: (t: FunctionTypes) => t is FunctionTypes.AsyncFunctionDeclaration | FunctionTypes.AsyncFunctionExpression | FunctionTypes.AsyncArrowFunction | FunctionTypes.AsyncMethod;
declare const formatFunctionNameKey: (name: PropertyKey) => string;
declare const formatFunctionName: (name: PropertyKey, type?: FunctionTypes) => string;
declare const functionDescriptors: WeakMap<any, FunctionDescriptor>;
declare const environments: RefinedEnvSet;
declare const bindInfo: WeakMap<any, {
    16: any;
    17: any;
    18: any[];
}>;
declare const defaultClassConstructors: WeakMap<Function, DefaultClassConstructorInfo>;
type PendingAction = {
    [Fields.type]: GeneratorResumeKind.Throw | GeneratorResumeKind.Return;
    [Fields.value]: any;
};
type GeneratorDelegateState = {
    [Fields.delegateIterator]: any;
    [Fields.delegatePhase]: number;
    [Fields.delegateMode]?: GeneratorResumeKind;
    [Fields.delegateAsyncFromSync]?: boolean;
    [Fields.delegateAwaitDone]?: boolean;
    [Fields.delegateNextMethod]?: Function;
};
type GeneratorState = {
    [Fields.stack]: Stack;
    [Fields.ptr]: number;
    [Fields.completed]: boolean;
    [Fields.started]: boolean;
    [Fields.pendingAction]: null | PendingAction;
    [Fields.baseFrame]: Frame | null;
    [Fields.gen]: any;
    [Fields.execution]: Execution;
    [Fields.asyncYieldResumeAwaitReturn]?: boolean;
};
declare const generatorObjectStates: WeakMap<any, GeneratorState>;
declare const generatorMethodKinds: WeakMap<any, GeneratorResumeKind>;
declare const generatorStates: WeakMap<any, GeneratorState>;
declare const generatorSelfMethods: WeakMap<any, GeneratorState>;
type InvokeParamApply = {
    [Fields.type]: InvokeType.Apply;
    [Fields.function]: unknown;
    [Fields.name]: string;
    [Fields.self]: unknown;
};
type InvokeParamConstruct = {
    [Fields.type]: InvokeType.Construct;
    [Fields.function]: unknown;
    [Fields.name]: string;
    [Fields.newTarget]: unknown;
};
export type InvokeParam = InvokeParamApply | InvokeParamConstruct;
type RuntimeAsyncExecutionRequest = {
    program: number[];
    offset: number;
    globalThis: object;
    scopes: Scope[];
    invokeData: InvokeParam;
    args: unknown[];
};
type RuntimeAsyncHost = {
    createAsyncFromExecution(request: RuntimeAsyncExecutionRequest): unknown;
};
export { functionMethods, asyncIteratorRecordNext, nativeAwait, registerRealmAwait, getAsyncFunctionPrototype, getRealmAwait, getRealmObject, assertIteratorResult, bindInfo, decodeLiteralFromProgram, defaultClassConstructors, environments, functionDescriptors, formatFunctionName, formatFunctionNameKey, generatorMethodKinds, generatorObjectStates, generatorSelfMethods, generatorStates, realmRecord, realmFunction, resumeGeneratorFromHost, generatorResult, setGeneratorMethodPrototypes, createRealmArray, getEmptyObject, getScopeInternal, prepareGlobalScope, getAsyncIteratorRecord, getIterator, getIteratorMethod, getIteratorRecord, getLiteralFromPool, HOST_FUNCTION, isAsyncType, isAsyncGeneratorType, is_a_constant, isGeneratorType, is_not_defined, isIteratorYieldDone, isResultDone, isResultYield, isSmallNumber, iteratorComplete, asyncIteratorReturn, iteratorClose, iteratorNext, iteratorRecordNext, literalPoolCache, literalPoolWordMask, markVmOwned, getRealmIntrinsics, hasRealmIntrinsics, SCOPE_DEBUG_PTR, SCOPE_FLAGS, SCOPE_STATIC_SLOTS, SCOPE_STATIC_STORE, SCOPE_WITH_OBJECT, SCOPE_REJECT_EVAL_ARGUMENTS_VAR, TDZ_VALUE, privateFieldBrands, toReferencePropertyKey, strictArgumentsThrower, staticInitializers, instanceInitializers, initializeInstanceFields, TEXT_DADA_MASK, IDENTIFIER_REFERENCE_FRAME, IDENTIFIER_REFERENCE_SCOPE, SUPER_REFERENCE_BASE, SUPER_REFERENCE_THIS, blockFunctionMarker, toNumeric, toPropertyKey, vmOwnedObjects, };
export type { BaseFrame, Context, DefaultClassConstructorInfo, Execution, FunctionDescriptor, GeneratorDelegateState, FunctionFrame, GeneratorState, IteratorRecord, InvokeParamApply, InvokeParamConstruct, PendingAction, RefinedEnvSet, RuntimeAdmitValue, RuntimeAsyncExecutionRequest, RuntimeAsyncHost, ScopeWithInternals, StaticVariableStore, TryFrame, IdentifierReference, SuperReference, VariableRecord, };
