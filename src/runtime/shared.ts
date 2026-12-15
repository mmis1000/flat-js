import { getProgramMetadataStart, protectedLiteralCheck, protectedLiteralSiteMix, protectedLiteralWordMask } from '../compiler/protection'
import { FunctionTypes, InvokeType, LiteralPoolKind, ResolveType, TryCatchFinallyState, VariableType } from "../compiler"
import { TEXT_DADA_MASK, isSmallNumber, literalPoolWordMask } from "../compiler/shared"

const decodeLiteralFromProgram = (program: number[], pos: number): any => {
    const label = (program[pos] ^ literalPoolWordMask(pos)) | 0
    const length = (program[pos + 1] ^ literalPoolWordMask(pos + 1)) | 0
    if (label === LiteralPoolKind.Boolean) {
        return ((program[pos + 2] ^ literalPoolWordMask(pos + 2)) | 0) !== 0
    }
    if (label === LiteralPoolKind.Number) {
        const buf = new ArrayBuffer(8)
        const u = new Uint32Array(buf)
        u[0] = (program[pos + 2] ^ literalPoolWordMask(pos + 2)) >>> 0
        u[1] = (program[pos + 3] ^ literalPoolWordMask(pos + 3)) >>> 0
        return new Float64Array(buf)[0]
    }
    if (label === LiteralPoolKind.String) {
        let s = ''
        for (let i = 0; i < length; i++) {
            const w = (program[pos + 2 + i] ^ literalPoolWordMask(pos + 2 + i)) | 0
            s += String.fromCharCode(w & 0xffff)
        }
        return s
    }
    if (label === LiteralPoolKind.BigInt) {
        let s = ''
        for (let i = 0; i < length; i++) {
            const w = (program[pos + 2 + i] ^ literalPoolWordMask(pos + 2 + i)) | 0
            s += String.fromCharCode(w & 0xffff)
        }
        return BigInt(s)
    }
    throw new Error('bad literal pool entry')
}

/** Pool entry starts at `pos` (`label` word). Same buffer shares one sparse cache so literals decode once per program. */
const literalPoolCache = new WeakMap<number[], any[]>()

const getLiteralFromPool = (program: number[], pos: number): any => {
    let byPos = literalPoolCache.get(program)
    if (!byPos) {
        byPos = []
        literalPoolCache.set(program, byPos)
    }
    const cached = byPos[pos]
    if (cached !== undefined) {
        return cached
    }
    const value = decodeLiteralFromProgram(program, pos)
    byPos[pos] = value
    return value
}

type ProtectedLiteralCacheEntry = readonly [literalSeed: number, value: any]

const decodeProtectedLiteralFromProgram = (program: number[], pos: number, literalSeed: number): any => {
    const metadataStart = getProgramMetadataStart(program)
    if (pos < 0 || pos + 3 > metadataStart) {
        throw new Error('bad protected literal entry')
    }

    const kind = (program[pos] ^ protectedLiteralWordMask(literalSeed, pos, 0)) | 0
    const length = (program[pos + 1] ^ protectedLiteralWordMask(literalSeed, pos + 1, 1)) | 0
    const check = (program[pos + 2] ^ protectedLiteralWordMask(literalSeed, pos + 2, 2)) | 0
    if (length < 0 || pos + 3 + length > metadataStart) {
        throw new Error('bad protected literal entry')
    }

    const payload: number[] = []
    for (let index = 0; index < length; index++) {
        payload.push((program[pos + 3 + index] ^ protectedLiteralWordMask(literalSeed, pos + 3 + index, index + 3)) | 0)
    }

    const decoded = [kind, length, ...payload]
    if (check !== protectedLiteralCheck(literalSeed, decoded)) {
        throw new Error('bad protected literal entry')
    }

    if (kind === LiteralPoolKind.Boolean && length === 1) {
        return payload[0] !== 0
    }
    if (kind === LiteralPoolKind.Number && length === 2) {
        const buf = new ArrayBuffer(8)
        const u = new Uint32Array(buf)
        u[0] = payload[0]! >>> 0
        u[1] = payload[1]! >>> 0
        return new Float64Array(buf)[0]
    }
    if (kind === LiteralPoolKind.String || kind === LiteralPoolKind.BigInt) {
        let s = ''
        for (let index = 0; index < payload.length; index++) {
            s += String.fromCharCode(payload[index]! & 0xffff)
        }
        return kind === LiteralPoolKind.BigInt ? BigInt(s) : s
    }
    throw new Error('bad protected literal entry')
}

const protectedLiteralPoolCache = new WeakMap<number[], Array<ProtectedLiteralCacheEntry | undefined>>()

const getProtectedLiteralFromPool = (program: number[], pos: number, literalSeed: number): any => {
    let byPos = protectedLiteralPoolCache.get(program)
    if (!byPos) {
        byPos = []
        protectedLiteralPoolCache.set(program, byPos)
    }
    const cached = byPos[pos]
    if (cached !== undefined) {
        if (cached[0] !== literalSeed) {
            throw new Error('bad protected literal entry')
        }
        return cached[1]
    }
    const value = decodeProtectedLiteralFromProgram(program, pos, literalSeed)
    byPos[pos] = [literalSeed, value]
    return value
}

const recoverProtectedLiteralSeed = (
    seedDelta: number,
    blockSeed: number,
    operandPos: number,
    globalSeed: number,
): number => (seedDelta ^ blockSeed ^ protectedLiteralSiteMix(operandPos, globalSeed)) >>> 0

const CALL = Function.prototype.call
const APPLY = Function.prototype.apply
const BIND = Function.prototype.bind
const REGEXP = RegExp
const ARRAY_ITERATOR = Array.prototype[Symbol.iterator]
const ARRAY_ITERATOR_NEXT = Object.getPrototypeOf([][Symbol.iterator]()).next
/** Intrinsic `Function` from this realm; used to detect `Function(...)` / `new Function(...)` like `eval`. */
const HOST_FUNCTION = Object.getPrototypeOf(function () {}).constructor

const isPrimitive = (value: unknown) =>
    value === null || (typeof value !== 'object' && typeof value !== 'function')

const toPrimitive = (value: unknown, hint: 'number' | 'string') => {
    if (isPrimitive(value)) {
        return value
    }

    const object = value as Record<PropertyKey, any>
    const exoticToPrim = object[Symbol.toPrimitive]
    if (exoticToPrim !== undefined) {
        if (typeof exoticToPrim !== 'function') {
            throw new TypeError('@@toPrimitive must be a function')
        }
        const result = exoticToPrim.call(value, hint)
        if (isPrimitive(result)) {
            return result
        }
        throw new TypeError('Cannot convert object to primitive value')
    }

    const methodNames = hint === 'string'
        ? ['toString', 'valueOf']
        : ['valueOf', 'toString']

    for (const methodName of methodNames) {
        const method = object[methodName]
        if (typeof method === 'function') {
            const result = method.call(value)
            if (isPrimitive(result)) {
                return result
            }
        }
    }

    throw new TypeError('Cannot convert object to primitive value')
}

const toPropertyKey = (value: unknown): PropertyKey => {
    const key = toPrimitive(value, 'string')
    return typeof key === 'symbol' ? key : String(key)
}

const toNumeric = (value: unknown): number | bigint => {
    const numeric = toPrimitive(value, 'number')
    return typeof numeric === 'bigint' ? numeric : Number(numeric)
}

export const enum FrameType {
    Function,
    Try
}

export const enum DynamicFunctionKind {
    Function,
    Generator,
    AsyncGenerator,
}

export const enum GeneratorResumeKind {
    Next,
    Throw,
    Return,
}

export type Scope = Record<string, any>

export const enum Fields {
    type,
    savedScopes,
    scopes,
    valueStack,
    return,
    catch,
    finally,
    variable,
    name,
    tdz,
    immutable,
    value,
    offset,
    state,
    resolveType,
    exit,

    function,
    self,
    arguments,
    invokeType,

    ptr,
    stack,
    setDebugFunction,
    step,

    programSection,
    evalResult,
    newTarget,
    break,
    depth,

    globalThis,
    strict,
    done,
    yield,
    await,
    delegate,
    pushValue,
    setPendingThrow,
    error,
    generator,
    variableEnvironment,
    bodyOffset,
    completed,
    started,
    pendingAction,
    baseFrame,
    gen,
    execution,
    delegateIterator,
    delegatePhase,
    delegateMode,
    names,
    flags,
    values,
    savedEvalResult,
    homeObject,
    delegateAsyncFromSync,
    delegateAwaitDone,
    delegateNextMethod,
    asyncYieldResumeAwaitReturn,
}

interface BaseFrame {
    [Fields.type]: FrameType
    [Fields.programSection]: number[]
    [Fields.scopes]: Scope[],
    [Fields.globalThis]: any
    [Fields.strict]?: boolean
    [Fields.valueStack]: any[]
    [Fields.generator]?: any
    [Fields.variableEnvironment]?: Scope | null
}

interface FunctionFrame extends BaseFrame {
    [Fields.type]: FrameType.Function
    [Fields.return]: number,
    [Fields.invokeType]: InvokeType
    [Fields.function]: unknown
    [Fields.name]: string
}

interface TryFrame extends BaseFrame {
    [Fields.type]: FrameType.Try,
    // scope snapshot
    [Fields.savedScopes]: Scope[],
    [Fields.scopes]: Scope[],
    // ref to frame's valueStack
    [Fields.valueStack]: any[]

    [Fields.state]: TryCatchFinallyState
    [Fields.resolveType]: ResolveType
    [Fields.value]: any

    /** address */
    [Fields.catch]: number,

    /** address */
    [Fields.finally]: number,

    /** address */
    [Fields.exit]: number,

    /** address */
    [Fields.break]: number,
    /** how deep did it break out, jump to the break address on reach 0 */
    [Fields.depth]: number,

    [Fields.variable]: string
    [Fields.savedEvalResult]: unknown
}

export type Frame = FunctionFrame | TryFrame

export type Stack = Frame[]

type VariableRecord = {
    [Fields.type]: VariableType
    [Fields.name]: string
}

export const enum VariableFlags {
    None = 0,
    Immutable = 1 << 0,
    SloppySilentImmutable = 1 << 1,
    Lexical = 1 << 2,
    Deletable = 1 << 3,
}

type StaticVariableStore = {
    [Fields.names]: string[],
    [Fields.flags]: number[],
    [Fields.values]: any[]
}

const SCOPE_FLAGS = Symbol()
const SCOPE_STATIC_SLOTS = Symbol()
const SCOPE_STATIC_STORE = Symbol()
const SCOPE_DEBUG_PTR = Symbol()
const SCOPE_WITH_OBJECT = Symbol()
const SCOPE_REJECT_EVAL_ARGUMENTS_VAR = Symbol()
const IDENTIFIER_REFERENCE_FRAME = Symbol()
const IDENTIFIER_REFERENCE_SCOPE = Symbol()
const SUPER_REFERENCE_BASE = Symbol()
const SUPER_REFERENCE_THIS = Symbol()
type IdentifierReference = {
    [IDENTIFIER_REFERENCE_FRAME]: Frame
    [IDENTIFIER_REFERENCE_SCOPE]: Scope | null
}
type SuperReference = {
    [SUPER_REFERENCE_BASE]: unknown
    [SUPER_REFERENCE_THIS]: unknown
}

type ScopeWithInternals = Scope & {
    [SCOPE_FLAGS]?: Record<string, number>
    [SCOPE_STATIC_SLOTS]?: Record<string, number>
    [SCOPE_STATIC_STORE]?: StaticVariableStore
    [SCOPE_DEBUG_PTR]?: number
    [SCOPE_WITH_OBJECT]?: object
    [SCOPE_REJECT_EVAL_ARGUMENTS_VAR]?: boolean
}

const is_not_defined = ' is not defined'
const is_a_constant = ' is a constant'
const vmOwnedObjects = new WeakSet<object>()
const markVmOwned = <T extends object>(value: T): T => {
    vmOwnedObjects.add(value)
    return value
}
const getEmptyObject = () => markVmOwned(Object.create(null) as Record<PropertyKey, any>)
const TDZ_VALUE = Symbol()

export type ResultStep = {
    [Fields.done]: false,
    [Fields.yield]?: undefined,
    [Fields.await]?: undefined,
}

export type ResultDone = {
    [Fields.done]: true,
    [Fields.value]: unknown,
    [Fields.evalResult]: unknown,
    [Fields.yield]?: undefined,
    [Fields.await]?: undefined,
}

export type ResultYield = {
    [Fields.done]: false,
    [Fields.yield]: true,
    [Fields.await]?: undefined,
    [Fields.value]: unknown,
    [Fields.delegate]?: Iterator<unknown>,
}

export type ResultAwait = {
    [Fields.done]: false,
    [Fields.await]: true,
    [Fields.yield]?: undefined,
    [Fields.value]: unknown,
}

export type Result = ResultStep | ResultDone | ResultYield | ResultAwait

const isResultYield = (r: Result): r is ResultYield =>
    r[Fields.done] === false && r[Fields.yield] === true

const isResultDone = (r: Result): r is ResultDone => r[Fields.done] === true

const isIteratorYieldDone = (x: unknown): x is { value: unknown, done: boolean } =>
    x !== null && typeof x === 'object' && 'value' in x && 'done' in x

/** ECMA-262 GetIterator: @@iterator must be present and callable; result must be an object. */
const getIterator = (iterable: unknown) => {
    if (iterable == null) {
        throw new TypeError('Cannot convert undefined or null to object')
    }
    const method = (iterable as any)[Symbol.iterator]
    if (typeof method !== 'function') {
        throw new TypeError('object is not iterable')
    }
    const iterator = method.call(iterable)
    if (iterator == null || typeof iterator !== 'object') {
        throw new TypeError('iterator must be an object')
    }
    return iterator
}

/** ECMA-262 IteratorRecord creation captures the `next` method once. */
const getIteratorRecord = (iterable: unknown): IteratorRecord => {
    const method = (iterable as any)?.[Symbol.iterator]
    if (
        Array.isArray(iterable)
        && method === ARRAY_ITERATOR
        && Object.getPrototypeOf([][Symbol.iterator]()).next === ARRAY_ITERATOR_NEXT
    ) {
        return markVmOwned({ iterator: iterable, done: false, kind: 'array' as const, index: 0 })
    }

    const iterator = getIterator(iterable)
    const next = (iterator as any).next
    if (typeof next !== 'function') {
        throw new TypeError('iterator must have next method')
    }
    return markVmOwned({ iterator, next, done: false })
}

const getAsyncIteratorRecord = (iterable: unknown): IteratorRecord => {
    if (iterable == null) {
        throw new TypeError('Cannot convert undefined or null to object')
    }

    const asyncMethod = (iterable as any)[Symbol.asyncIterator]
    if (asyncMethod != null) {
        if (typeof asyncMethod !== 'function') {
            throw new TypeError('async iterator method must be callable')
        }
        const iterator = asyncMethod.call(iterable)
        if (iterator == null || typeof iterator !== 'object') {
            throw new TypeError('async iterator must be an object')
        }
        const next = iterator.next
        if (typeof next !== 'function') {
            throw new TypeError('iterator must have next method')
        }
        return markVmOwned({ iterator, next, done: false })
    }

    const syncMethod = (iterable as any)[Symbol.iterator]
    if (typeof syncMethod !== 'function') {
        throw new TypeError('object is not async iterable')
    }
    const iterator = syncMethod.call(iterable)
    if (iterator == null || typeof iterator !== 'object') {
        throw new TypeError('iterator must be an object')
    }
    const next = iterator.next
    if (typeof next !== 'function') {
        throw new TypeError('iterator must have next method')
    }
    return markVmOwned({ iterator, next, done: false, asyncFromSync: true })
}

const iteratorNext = (iterator: { next: unknown }, value?: unknown) => {
    const next = iterator.next
    if (typeof next !== 'function') {
        throw new TypeError('iterator must have next method')
    }
    const result = value === undefined ? next.call(iterator) : next.call(iterator, value)
    if (result == null || typeof result !== 'object') {
        throw new TypeError('iterator result must be an object')
    }
    return result
}

const iteratorRecordNext = (record: IteratorRecord, value?: unknown) => {
    if (record.kind === 'array') {
        const index = record.index ?? 0
        const array = record.iterator as ArrayLike<unknown>
        if (index >= array.length) {
            record.done = true
            return markVmOwned({ value: undefined, done: true })
        }
        record.index = index + 1
        return markVmOwned({ value: array[index], done: false })
    }
    if (typeof record.next !== 'function') {
        throw new TypeError('iterator must have next method')
    }
    const result = value === undefined
        ? record.next.call(record.iterator)
        : record.next.call(record.iterator, value)
    if (result == null || typeof result !== 'object') {
        throw new TypeError('iterator result must be an object')
    }
    if (Boolean((result as { done?: unknown }).done)) {
        record.done = true
    }
    return result
}

const asyncIteratorRecordNext = (
    record: IteratorRecord,
    promiseResolve: (value: unknown) => PromiseLike<unknown>
) => {
    if (typeof record.next !== 'function') {
        throw new TypeError('iterator must have next method')
    }
    const result = record.next.call(record.iterator)
    if (!record.asyncFromSync) {
        return result
    }

    const syncResult = assertIteratorResult(result) as { done?: unknown, value?: unknown }
    const done = iteratorComplete(syncResult)
    if (done) {
        record.done = true
    }
    return promiseResolve(syncResult.value).then((value) => ({ value, done }))
}

const iteratorClose = (record: IteratorRecord, suppressErrors: boolean) => {
    if (record.done) {
        return
    }
    record.done = true
    if (record.kind === 'array') {
        return
    }

    try {
        const returnMethod = (record.iterator as { return?: unknown }).return
        if (returnMethod == null) {
            return
        }
        if (typeof returnMethod !== 'function') {
            throw new TypeError('iterator return method must be callable')
        }
        const result = returnMethod.call(record.iterator)
        if (result == null || typeof result !== 'object') {
            throw new TypeError('iterator return result must be an object')
        }
    } catch (error) {
        if (!suppressErrors) {
            throw error
        }
    }
}

const iteratorComplete = (result: { done?: unknown }) => Boolean(result.done)

const assertIteratorResult = (result: unknown) => {
    if (result == null || typeof result !== 'object') {
        throw new TypeError('iterator result must be an object')
    }
    return result
}

type RefinedEnvSet = Omit<WeakSet<Frame>, 'has'> & {
    has (value: Frame): boolean
    has (value: any): value is Frame
}

type Context = Record<string, any> | Frame

type IteratorRecord = {
    iterator: any
    next?: Function
    done: boolean
    asyncFromSync?: boolean
    kind?: 'array'
    index?: number
}

type DefaultClassConstructorInfo = {
    name: string
    superClass?: unknown
}

type RuntimeAdmitValue = (value: unknown, path: string) => void

export type ScopeDebugEntry = [string, unknown, boolean]

type Execution = {
    [Fields.ptr]: number
    [Fields.evalResult]: unknown
    readonly [Fields.stack]: Stack
    readonly [Fields.scopes]: Scope[]
    [Fields.step]: (debug?: boolean) => Result
    [Fields.pushValue](value: unknown): void
    [Fields.setPendingThrow](error: unknown): void
}

type FunctionDescriptor = {
    [Fields.name]: string,
    [Fields.type]: FunctionTypes,
    [Fields.offset]: number,
    [Fields.bodyOffset]: number,
    [Fields.scopes]: Scope[],
    [Fields.programSection]: number[],
    [Fields.globalThis]: any
    [Fields.homeObject]?: object
}

const isGeneratorType = (t: FunctionTypes) =>
    t === FunctionTypes.GeneratorDeclaration ||
    t === FunctionTypes.GeneratorExpression ||
    t === FunctionTypes.GeneratorMethod

const isAsyncGeneratorType = (t: FunctionTypes) =>
    t === FunctionTypes.AsyncGeneratorDeclaration ||
    t === FunctionTypes.AsyncGeneratorExpression ||
    t === FunctionTypes.AsyncGeneratorMethod

const isAsyncType = (t: FunctionTypes) =>
    t === FunctionTypes.AsyncFunctionDeclaration ||
    t === FunctionTypes.AsyncFunctionExpression ||
    t === FunctionTypes.AsyncArrowFunction ||
    t === FunctionTypes.AsyncMethod

const formatFunctionNameKey = (name: PropertyKey): string => {
    if (typeof name !== 'symbol') {
        return String(name)
    }

    return name.description === undefined ? '' : `[${name.description}]`
}

const formatFunctionName = (name: PropertyKey, type?: FunctionTypes): string => {
    const formattedName = formatFunctionNameKey(name)
    if (type === FunctionTypes.GetAccessor) {
        return `get ${formattedName}`
    }
    if (type === FunctionTypes.SetAccessor) {
        return `set ${formattedName}`
    }
    return formattedName
}

const functionDescriptors = new WeakMap<any, FunctionDescriptor>()

const environments = new WeakSet() as unknown as RefinedEnvSet

const bindInfo = new WeakMap<any, { [Fields.function]: any, [Fields.self]: any, [Fields.arguments]: any[] }>()
const defaultClassConstructors = new WeakMap<Function, DefaultClassConstructorInfo>()

type PendingAction = {
    [Fields.type]: GeneratorResumeKind.Throw | GeneratorResumeKind.Return,
    [Fields.value]: any,
}

type GeneratorDelegateState = {
    [Fields.delegateIterator]: any,
    [Fields.delegatePhase]: number,
    [Fields.delegateMode]?: GeneratorResumeKind,
    [Fields.delegateAsyncFromSync]?: boolean,
    [Fields.delegateAwaitDone]?: boolean,
    [Fields.delegateNextMethod]?: Function,
}

type GeneratorState = {
    [Fields.stack]: Stack,
    [Fields.ptr]: number,
    [Fields.completed]: boolean,
    [Fields.started]: boolean,
    [Fields.pendingAction]: null | PendingAction,
    [Fields.baseFrame]: Frame | null,
    [Fields.gen]: any,
    [Fields.execution]: Execution
    [Fields.asyncYieldResumeAwaitReturn]?: boolean,
}
const generatorObjectStates = new WeakMap<any, GeneratorState>()
const generatorMethodKinds = new WeakMap<any, GeneratorResumeKind>()
const generatorStates = new WeakMap<any, GeneratorState>()
const generatorSelfMethods = new WeakMap<any, GeneratorState>()


type InvokeParamApply = {
    [Fields.type]: InvokeType.Apply,
    [Fields.function]: unknown,
    [Fields.name]: string,
    [Fields.self]: unknown,
}
type InvokeParamConstruct = {
    [Fields.type]: InvokeType.Construct,
    [Fields.function]: unknown,
    [Fields.name]: string,
    [Fields.newTarget]: unknown
}

export type InvokeParam = InvokeParamApply | InvokeParamConstruct

type RuntimeAsyncExecutionRequest = {
    program: number[]
    offset: number
    globalThis: object
    scopes: Scope[]
    invokeData: InvokeParam
    args: unknown[]
}

type RuntimeAsyncHost = {
    createAsyncFromExecution(request: RuntimeAsyncExecutionRequest): unknown
}


export {
    APPLY,
    asyncIteratorRecordNext,
    assertIteratorResult,
    BIND,
    bindInfo,
    CALL,
    decodeLiteralFromProgram,
    defaultClassConstructors,
    environments,
    functionDescriptors,
    formatFunctionName,
    formatFunctionNameKey,
    generatorMethodKinds,
    generatorObjectStates,
    generatorSelfMethods,
    generatorStates,
    getEmptyObject,
    getAsyncIteratorRecord,
    getIterator,
    getIteratorRecord,
    getLiteralFromPool,
    getProtectedLiteralFromPool,
    recoverProtectedLiteralSeed,
    HOST_FUNCTION,
    isAsyncType,
    isAsyncGeneratorType,
    is_a_constant,
    isGeneratorType,
    is_not_defined,
    isIteratorYieldDone,
    isResultDone,
    isResultYield,
    isSmallNumber,
    iteratorComplete,
    iteratorClose,
    iteratorNext,
    iteratorRecordNext,
    literalPoolCache,
    literalPoolWordMask,
    markVmOwned,
    REGEXP,
    SCOPE_DEBUG_PTR,
    SCOPE_FLAGS,
    SCOPE_STATIC_SLOTS,
    SCOPE_STATIC_STORE,
    SCOPE_WITH_OBJECT,
    SCOPE_REJECT_EVAL_ARGUMENTS_VAR,
    TDZ_VALUE,
    TEXT_DADA_MASK,
    IDENTIFIER_REFERENCE_FRAME,
    IDENTIFIER_REFERENCE_SCOPE,
    SUPER_REFERENCE_BASE,
    SUPER_REFERENCE_THIS,
    toNumeric,
    toPropertyKey,
    vmOwnedObjects,
}

export type {
    BaseFrame,
    Context,
    DefaultClassConstructorInfo,
    Execution,
    FunctionDescriptor,
    GeneratorDelegateState,
    FunctionFrame,
    GeneratorState,
    IteratorRecord,
    InvokeParamApply,
    InvokeParamConstruct,
    PendingAction,
    RefinedEnvSet,
    RuntimeAdmitValue,
    RuntimeAsyncExecutionRequest,
    RuntimeAsyncHost,
    ScopeWithInternals,
    StaticVariableStore,
    TryFrame,
    IdentifierReference,
    SuperReference,
    VariableRecord,
}
