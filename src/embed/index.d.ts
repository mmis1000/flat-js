/** The embedding API for browsers and other hosts. Pass the compiled `flat-js/wasm` as `wasm`. */
import { compiler } from './compiler';
import { Session, type SessionOptions } from './session';
export * from './runtime';
export { compiler };
export { createNativeCompiler } from './native-compiler';
export type CreateOptions = Omit<SessionOptions, 'compiler'> & {
    compiler?: SessionOptions['compiler'] | null;
};
/** A session with the default compiler. `compiler: null` leaves it out. */
export declare function createSession({ compiler: own, ...options }: CreateOptions): Session;
export declare function restoreSession(image: Uint8Array, { compiler: own, ...options }: CreateOptions): Session;
