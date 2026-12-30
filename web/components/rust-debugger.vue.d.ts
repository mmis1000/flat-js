import { PropType } from 'vue';
import type { ListedFrame } from '../rust-debug-frames';
import type { RustDebugBinding, RustDebugScope } from '../rust-vm-adapter';
import { type Expansion } from './rust-debugger-expansion';
declare const _default: import("vue").DefineComponent<import("vue").ExtractPropTypes<{
    frames: {
        type: PropType<ListedFrame[]>;
        default: () => never[];
    };
    scopes: {
        type: PropType<RustDebugScope[]>;
        default: () => never[];
    };
    /** Nothing runs, so there is no stack */
    idle: {
        type: BooleanConstructor;
        default: boolean;
    };
    activeFrameIndex: {
        type: NumberConstructor;
        default: number;
    };
    expansion: {
        type: PropType<Expansion>;
        required: true;
    };
    loadObjectProps: {
        type: PropType<(refId: number) => RustDebugBinding[]>;
        default: () => never[];
    };
    refreshKey: {
        type: NumberConstructor;
        default: number;
    };
}>, {}, {}, {}, {
    getFrameLabel(frame: ListedFrame): string;
    /** The outer scopes stay the same when a function is called, so count from there */
    scopePath(index: number): string[];
    isScopeExpanded(index: number): boolean;
    toggle(path: string[], initially?: boolean): void;
}, import("vue").ComponentOptionsMixin, import("vue").ComponentOptionsMixin, ("select-frame" | "update:expansion")[], "select-frame" | "update:expansion", import("vue").PublicProps, Readonly<import("vue").ExtractPropTypes<{
    frames: {
        type: PropType<ListedFrame[]>;
        default: () => never[];
    };
    scopes: {
        type: PropType<RustDebugScope[]>;
        default: () => never[];
    };
    /** Nothing runs, so there is no stack */
    idle: {
        type: BooleanConstructor;
        default: boolean;
    };
    activeFrameIndex: {
        type: NumberConstructor;
        default: number;
    };
    expansion: {
        type: PropType<Expansion>;
        required: true;
    };
    loadObjectProps: {
        type: PropType<(refId: number) => RustDebugBinding[]>;
        default: () => never[];
    };
    refreshKey: {
        type: NumberConstructor;
        default: number;
    };
}>> & Readonly<{
    "onUpdate:expansion"?: ((...args: any[]) => any) | undefined;
    "onSelect-frame"?: ((...args: any[]) => any) | undefined;
}>, {
    loadObjectProps: (refId: number) => RustDebugBinding[];
    refreshKey: number;
    idle: boolean;
    frames: ListedFrame[];
    scopes: RustDebugScope[];
    activeFrameIndex: number;
}, {}, {
    RustDebuggerBinding: import("vue").DefineComponent<{}, {}, any, import("vue").ComputedOptions, import("vue").MethodOptions, import("vue").ComponentOptionsMixin, import("vue").ComponentOptionsMixin, {}, string, import("vue").PublicProps, Readonly<import("vue").ExtractPropTypes<{}>>, {}, {}, {}, {}, string, import("vue").ComponentProvideOptions, true, {}, any>;
}, {}, string, import("vue").ComponentProvideOptions, true, {}, any>;
export default _default;
