import { FunctionTypes, InvokeType, OpCode, ResolveType, SpecialVariable, TryCatchFinallyState } from "../../compiler"
import {
    Fields,
    FrameType,
    FunctionFrame,
    generatorResult,
    GeneratorState,
    TryFrame,
    environments,
    RealmField,
    getRealmIntrinsics,
    iteratorClose,
    IteratorRecord,
    functionDescriptors,
    markVmOwned,
} from "../shared"
import { BREAK_COMMAND, OpcodeContextField, type OpcodeHandlerResult, type RuntimeOpcodeContext } from "./types"

export const handleControlOpcode = (command: OpCode, ctx: RuntimeOpcodeContext): OpcodeHandlerResult => {
    switch (command) {
        case OpCode.Return: {
            const result = ctx[OpcodeContextField.popCurrentFrameStack]()
            const topResidue = ctx[OpcodeContextField.currentFrame][Fields.valueStack].length
            const topWasFunction = ctx[OpcodeContextField.currentFrame][Fields.type] === FrameType.Function

            while (ctx[OpcodeContextField.peak](ctx[OpcodeContextField.stack])[Fields.type] !== FrameType.Function) {
                ctx[OpcodeContextField.stack].pop()
            }

            const functionFrame = ctx[OpcodeContextField.peak](ctx[OpcodeContextField.stack]) as FunctionFrame
            const returnAddr = functionFrame[Fields.return]
            const genState = functionFrame[Fields.generator] as GeneratorState | undefined
            const isGenBase = !!(genState && genState[Fields.baseFrame] === functionFrame)
            const descriptor = functionDescriptors.get(functionFrame[Fields.function])
            const isDerivedConstructor = descriptor?.[Fields.type] === FunctionTypes.DerivedConstructor
            const resultIsObject = result !== null && (typeof result === 'function' || typeof result === 'object')

            if (topWasFunction && !functionFrame[Fields.generator] && topResidue > 0) {
                throw new Error('bad return')
            }

            if (isGenBase) {
                genState![Fields.completed] = true
                genState![Fields.stack] = []
                ctx[OpcodeContextField.stack].pop()

                if (returnAddr < 0) {
                    ctx[OpcodeContextField.returnsExternal] = true
                    ctx[OpcodeContextField.returnValue] = generatorResult(genState!, result, true)
                    return BREAK_COMMAND
                }

                const prevFrame = ctx[OpcodeContextField.peak](ctx[OpcodeContextField.stack])
                prevFrame[Fields.valueStack].push(generatorResult(genState!, result, true))
                ctx[OpcodeContextField.ptr] = returnAddr
                ctx[OpcodeContextField.currentProgram] = prevFrame[Fields.programSection]
                return BREAK_COMMAND
            }

            if (returnAddr < 0) {
                if (functionFrame[Fields.invokeType] === InvokeType.Apply) {
                    ctx[OpcodeContextField.returnsExternal] = true
                    ctx[OpcodeContextField.returnValue] = result
                    return BREAK_COMMAND
                }

                if (resultIsObject) {
                    ctx[OpcodeContextField.returnsExternal] = true
                    ctx[OpcodeContextField.returnValue] = result
                    return BREAK_COMMAND
                }
                if (isDerivedConstructor && result !== undefined) {
                    throw new TypeError('Derived constructors may only return object or undefined')
                }

                ctx[OpcodeContextField.returnsExternal] = true
                ctx[OpcodeContextField.returnValue] = ctx[OpcodeContextField.getValue](functionFrame, SpecialVariable.This)
                return BREAK_COMMAND
            }

            ctx[OpcodeContextField.stack].pop()

            const prevFrame = ctx[OpcodeContextField.peak](ctx[OpcodeContextField.stack])
            if (functionFrame[Fields.invokeType] === InvokeType.Apply) {
                prevFrame[Fields.valueStack].push(result)
            } else if (resultIsObject) {
                prevFrame[Fields.valueStack].push(result)
            } else {
                if (isDerivedConstructor && result !== undefined) {
                    throw new TypeError('Derived constructors may only return object or undefined')
                }
                prevFrame[Fields.valueStack].push(ctx[OpcodeContextField.getValue](functionFrame, SpecialVariable.This))
            }

            ctx[OpcodeContextField.ptr] = returnAddr
            ctx[OpcodeContextField.currentProgram] = prevFrame[Fields.programSection]
        }
            break
        case OpCode.Throw: {
            throw ctx[OpcodeContextField.popCurrentFrameStack]()
        }
        case OpCode.ThrowReferenceError: {
            const msg = ctx[OpcodeContextField.popCurrentFrameStack]<string>()
            throw new ReferenceError(msg)
        }
        case OpCode.AddDisposableResource: {
            const frame = ctx[OpcodeContextField.currentFrame] as TryFrame
            const async = !!ctx[OpcodeContextField.popCurrentFrameStack]()
            const value = ctx[OpcodeContextField.peak]<any>(frame[Fields.valueStack])
            let method
            let fallback = false
            if (value == null) {
                if (!async) break
            } else {
                if (typeof value !== 'object' && typeof value !== 'function') throw new TypeError('Invalid resource')
                if (async) method = value[Symbol.asyncDispose]
                if (method == null) {
                    fallback = async
                    method = value[Symbol.dispose]
                }
                if (typeof method !== 'function') throw new TypeError('Invalid disposal method')
            }
            const resources = frame[Fields.resources] ??= markVmOwned([])
            resources.push(markVmOwned([value, method, async, fallback] as [unknown, Function | undefined, boolean, boolean]))
            break
        }
        case OpCode.CloseResourceIterator: {
            const frame = ctx[OpcodeContextField.currentFrame] as TryFrame
            const abruptOnly = ctx[OpcodeContextField.popCurrentFrameStack]()
            const completion = frame[Fields.resolveType]
            const throwing = abruptOnly && completion === ResolveType.throw
            if (!abruptOnly || throwing || completion === ResolveType.return) {
                const record: IteratorRecord = ctx[OpcodeContextField.getValue](frame, SpecialVariable.LoopIterator)
                if (record.asyncFromSync === undefined) iteratorClose(record, !!throwing)
                else if (!record.done) {
                    record.done = true
                    try {
                        const close = record.iterator.return
                        if (close != null) {
                            const result: any = Reflect.apply(close, record.iterator, [])
                            if (record.asyncFromSync && Object(result) !== result) throw new TypeError('Invalid iterator result')
                            const promise = Promise.resolve(record.asyncFromSync ? result.value : result).then(value => {
                                if (!record.asyncFromSync && Object(value) !== value) throw new TypeError('Invalid iterator result')
                            })
                            return { [Fields.done]: false, [Fields.await]: true, [Fields.value]: throwing ? promise.catch(() => {}) : promise }
                        }
                    } catch (error) {
                        if (!throwing) throw error
                    }
                }
            }
            ctx[OpcodeContextField.pushCurrentFrameStack](undefined)
            break
        }
        case OpCode.DisposeResources: {
            const frame = ctx[OpcodeContextField.currentFrame] as TryFrame
            const resources = frame[Fields.resources]
            const fail = (error: unknown) => {
                if (frame[Fields.resolveType] === ResolveType.throw) {
                    const realm = getRealmIntrinsics(frame[Fields.globalThis])
                    const Suppressed = realm.SuppressedError
                    if (typeof Suppressed === 'function') {
                        error = new Suppressed(error, frame[Fields.value])
                    } else {
                        // Older hosts still need to carry both errors through the remaining disposers.
                        const ErrorCtor = realm[RealmField.ErrorConstructors].get(Error) ?? Error
                        error = Object.defineProperties(new ErrorCtor(), {
                            name: { value: 'SuppressedError', writable: true, configurable: true },
                            error: { value: error, writable: true, configurable: true },
                            suppressed: { value: frame[Fields.value], writable: true, configurable: true },
                        })
                    }
                }
                frame[Fields.resolveType] = ResolveType.throw
                frame[Fields.value] = error
            }
            if (frame[Fields.awaitingDisposal] !== undefined) {
                const result = frame[Fields.valueStack].pop()
                if (!frame[Fields.awaitingDisposal]) fail(result)
                frame[Fields.awaitingDisposal] = undefined
            }
            while (resources?.length) {
                const [value, method, async, fallback] = resources.pop()!
                let result
                try {
                    if (method) result = Reflect.apply(method, value, [])
                    if (fallback) result = undefined
                } catch (error) {
                    if (!fallback) {
                        fail(error)
                        continue
                    }
                    result = Promise.reject(error)
                }
                if (async) {
                    frame[Fields.awaitingDisposal] = true
                    ctx[OpcodeContextField.ptr] = ctx[OpcodeContextField.commandPtr]
                    return { [Fields.done]: false, [Fields.await]: true as const, [Fields.value]: result }
                }
            }
            break
        }
        case OpCode.InitTryCatch: {
            const catchName = ctx[OpcodeContextField.popCurrentFrameStack]<string>()
            const finallyAddr = ctx[OpcodeContextField.popCurrentFrameStack]<number>()
            const catchAddr = ctx[OpcodeContextField.popCurrentFrameStack]<number>()
            const exitAddr = ctx[OpcodeContextField.popCurrentFrameStack]<number>()

            const frame: TryFrame = markVmOwned({
                [Fields.type]: FrameType.Try,
                [Fields.savedScopes]: ctx[OpcodeContextField.currentFrame][Fields.scopes],
                [Fields.scopes]: ctx[OpcodeContextField.currentFrame][Fields.scopes].slice(0),
                [Fields.valueStack]: markVmOwned([] as any[]),
                [Fields.state]: TryCatchFinallyState.Try,
                [Fields.resolveType]: ResolveType.normal,
                [Fields.value]: undefined,
                [Fields.catch]: catchAddr,
                [Fields.finally]: finallyAddr,
                [Fields.break]: 0,
                [Fields.depth]: 0,
                [Fields.variable]: catchName,
                [Fields.savedEvalResult]: undefined,
                [Fields.exit]: exitAddr,
                [Fields.programSection]: ctx[OpcodeContextField.currentProgram],
                [Fields.globalThis]: ctx[OpcodeContextField.currentFrame][Fields.globalThis],
                [Fields.strict]: ctx[OpcodeContextField.currentFrame][Fields.strict],
                [Fields.variableEnvironment]: ctx[OpcodeContextField.currentFrame][Fields.variableEnvironment],
                [Fields.generator]: ctx[OpcodeContextField.currentFrame][Fields.generator],
            } as TryFrame)

            environments.add(frame)
            ctx[OpcodeContextField.stack].push(frame)
        }
            break
        case OpCode.ReturnInTryCatchFinally:
            ctx[OpcodeContextField.initiateReturn]()
            break
        case OpCode.ThrowInTryCatchFinally:
            ctx[OpcodeContextField.initiateThrow]()
            break
        case OpCode.BreakInTryCatchFinally:
            ctx[OpcodeContextField.initiateBreak]()
            break
        case OpCode.ExitTryCatchFinally: {
            const frame = ctx[OpcodeContextField.currentFrame] as TryFrame
            const prevState = frame[Fields.state]
            const prevResolveType = frame[Fields.resolveType]
            const prevValue = frame[Fields.value]
            const exit = frame[Fields.exit]
            const finallyPtr = frame[Fields.finally]

            frame[Fields.scopes] = frame[Fields.savedScopes].slice(0)

            switch (prevState) {
                case TryCatchFinallyState.Finally:
                    ctx[OpcodeContextField.evalResult] = frame[Fields.savedEvalResult]
                    switch (prevResolveType) {
                        case ResolveType.normal:
                            ctx[OpcodeContextField.stack].pop()
                            ctx[OpcodeContextField.ptr] = exit
                            return BREAK_COMMAND
                        case ResolveType.throw:
                            ctx[OpcodeContextField.stack].pop()
                            ctx[OpcodeContextField.executeThrow](prevValue)
                            return BREAK_COMMAND
                        case ResolveType.return:
                            ctx[OpcodeContextField.stack].pop()
                            ctx[OpcodeContextField.executeReturn](prevValue)
                            return BREAK_COMMAND
                        case ResolveType.break:
                            ctx[OpcodeContextField.executeBreak]()
                            return BREAK_COMMAND
                    }
                    break
                case TryCatchFinallyState.Try:
                case TryCatchFinallyState.Catch:
                    if (frame[Fields.finally] >= 0) {
                        frame[Fields.state] = TryCatchFinallyState.Finally
                        frame[Fields.resolveType] = ResolveType.normal
                        frame[Fields.value] = undefined
                        frame[Fields.savedEvalResult] = ctx[OpcodeContextField.evalResult]
                        ctx[OpcodeContextField.ptr] = finallyPtr
                        return BREAK_COMMAND
                    }

                    ctx[OpcodeContextField.stack].pop()
                    ctx[OpcodeContextField.ptr] = exit
                    return BREAK_COMMAND
                default:
                    {
                        const nothing: never = prevState
                        return nothing
                    }
            }
        }
        case OpCode.Debugger: {
            const debugFn = ctx[OpcodeContextField.getDebugCallback]()
            if (debugFn) {
                debugFn(ctx[OpcodeContextField.commandPtr])
            } else {
                debugger
            }
        }
            break
        case OpCode.Await: {
            const value = ctx[OpcodeContextField.popCurrentFrameStack]()
            return {
                [Fields.done]: false,
                [Fields.await]: true as const,
                [Fields.value]: value,
            }
        }
    }
}
