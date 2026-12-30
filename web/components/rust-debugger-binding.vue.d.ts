import { PropType } from 'vue';
import type { RustDebugBinding } from '../rust-vm-adapter';
import { type Expansion } from './rust-debugger-expansion';
/** A variable or a property. Its own properties are read when it is expanded, so a cycle has no end but costs nothing. */
declare const _default: import("vue").DefineComponent<import("vue").ExtractPropTypes<{
    binding: {
        type: PropType<RustDebugBinding>;
        required: true;
    };
    /** The names that lead here, from the scope on */
    path: {
        type: PropType<string[]>;
        required: true;
    };
    expansion: {
        type: PropType<Expansion>;
        required: true;
    };
    loadObjectProps: {
        type: PropType<(refId: number) => RustDebugBinding[]>;
        required: true;
    };
    refreshKey: {
        type: NumberConstructor;
        default: number;
    };
}>, {}, {}, {
    expanded(): boolean;
    refId(): number | null;
    props(): RustDebugBinding[];
    valueClass(): string;
}, {}, import("vue").ComponentOptionsMixin, import("vue").ComponentOptionsMixin, {
    toggle: (path: string[]) => boolean;
}, string, import("vue").PublicProps, Readonly<import("vue").ExtractPropTypes<{
    binding: {
        type: PropType<RustDebugBinding>;
        required: true;
    };
    /** The names that lead here, from the scope on */
    path: {
        type: PropType<string[]>;
        required: true;
    };
    expansion: {
        type: PropType<Expansion>;
        required: true;
    };
    loadObjectProps: {
        type: PropType<(refId: number) => RustDebugBinding[]>;
        required: true;
    };
    refreshKey: {
        type: NumberConstructor;
        default: number;
    };
}>> & Readonly<{
    onToggle?: ((path: string[]) => any) | undefined;
}>, {
    refreshKey: number;
}, {}, {}, {}, string, import("vue").ComponentProvideOptions, true, {}, any>;
export default _default;
