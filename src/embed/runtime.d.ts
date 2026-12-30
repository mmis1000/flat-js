/** The embedding API without a compiler, for sessions that run bytecode or bring their own compiler. */
export { Session, SessionError } from './session';
export { ParallelGroup, type ParallelAgent, type ParallelOptions, type ParallelSnapshot, type SharedParcel } from './parallel';
export type { AsyncOptions, ConsoleLevel, EvaluateOptions, GlobalName, HostCall, HostFunctionOptions, Limits, ModuleLoader, SessionErrorCode, SessionOptions, } from './session';
export { GuestError } from './codec';
export { deserializeBytecode, serializeBytecode, type Bytecode, type ModuleLink } from './bytecode';
export type { Compiler, EvalContext } from './compiler';
