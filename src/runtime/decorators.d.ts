export type Decorators = [unknown, Function][];
type ElementKind = 'method' | 'getter' | 'setter' | 'field' | 'accessor';
type Decoration = {
    global: object;
    pending: Decorators;
    elements: Array<Array<() => void>>;
    methods: Function[][];
    apply: () => Function;
    finish: () => Function;
    metadata: object | undefined;
};
export declare const decorations: WeakMap<Function, Decoration>;
export declare const beginDecorators: (global: object, ctor: Function, decorators: Decorators) => void;
export declare const decorateElement: (ctor: Function, name: PropertyKey, kind: ElementKind, isStatic: boolean, brand: WeakMap<object, unknown> | null, descriptor: PropertyDescriptor) => {
    transforms: Function[];
    extras: Function[];
} | undefined;
export {};
