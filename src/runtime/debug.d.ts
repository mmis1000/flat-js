import { type Scope, type ScopeDebugEntry } from "./shared";
export declare const isRuntimeInternalKey: (key: string | symbol) => boolean;
export declare const getScopeDebugPtr: (scope: Scope) => number | undefined;
export declare const getScopeDebugNames: (scope: Scope, debugNames?: readonly string[]) => string[];
/**
 * The options that code has to be compiled with to run in the scopes of a paused frame: the names and the syntax that its class or
 * function gives it, such as `#private`, `super.x` and `new.target`
 */
export declare const frameCompileOptions: (scopes: readonly Scope[]) => {
    evalMode: boolean;
    allowDirectEvalNewTarget: boolean;
    allowDirectEvalSuperProperty: boolean;
    allowDirectEvalSuperCall: boolean;
    inClassInitializer: boolean;
    hasPrivateName(name: string): boolean;
};
export declare const getScopeDebugEntries: (scope: Scope, debugNames?: readonly string[]) => ScopeDebugEntry[];
export declare const materializeScopeStaticBindings: (scope: Scope) => () => void;
