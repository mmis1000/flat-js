import type { VmExports } from './image';
export interface ModuleLink {
    /** Imported modules: specifier, `type` attribute, and whether it is `import defer` */
    requests: {
        specifier: string;
        type: string;
        deferred: boolean;
    }[];
    /** Local name, index into `requests`, exported name (null for the namespace) */
    imports: [string, number, string | null][];
    /** Exported name, then a local name, or a request index and the name there (null for the namespace) */
    exports: [string, string | [number, string | null]][];
    stars: number[];
    hasAwait: boolean;
    bodyOffset: number;
}
/** A compiled script or module. It can be kept and run later without the compiler. */
export interface Bytecode {
    /** Name for error stacks. For a module it is the URL. */
    name: string;
    words: number[];
    /** Text that `Function.prototype.toString` cuts out of */
    source: string;
    /** (offset, start, end) of each function */
    spans: number[];
    /** (offset, line, column) */
    lines: number[];
    module?: ModuleLink;
}
export declare function serializeBytecode(code: Bytecode): Uint8Array;
export declare function deserializeBytecode(bytes: Uint8Array): Bytecode;
/** Attach the source and positions of a program that was just loaded. */
export declare function describeProgram(vm: VmExports, program: number, code: Omit<Bytecode, 'words'>): void;
