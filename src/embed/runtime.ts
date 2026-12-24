/** The embedding API without a compiler, for sessions that run bytecode or bring their own compiler. */
export { Session, SessionError } from './session'
export type {
    ConsoleLevel, EvaluateOptions, GlobalName, HostCall, Limits, ModuleLoader, SessionErrorCode, SessionOptions,
} from './session'
export { GuestError } from './codec'
export { deserializeBytecode, serializeBytecode, type Bytecode, type ModuleLink } from './bytecode'
export type { Compiler, EvalContext } from './compiler'
