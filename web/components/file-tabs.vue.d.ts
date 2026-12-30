declare const _default: import("vue").DefineComponent<import("vue").ExtractPropTypes<{
    files: {};
    active: {};
    locked: {
        type: BooleanConstructor;
    };
}>, (_ctx: any, _cache: any) => import("vue").VNode<import("vue").RendererNode, import("vue").RendererElement, {
    [key: string]: any;
}>, {}, {}, {}, import("vue").ComponentOptionsMixin, import("vue").ComponentOptionsMixin, ("update:active" | "update:files")[], "update:active" | "update:files", import("vue").PublicProps, Readonly<import("vue").ExtractPropTypes<{
    files: {};
    active: {};
    locked: {
        type: BooleanConstructor;
    };
}>> & Readonly<{
    "onUpdate:files"?: ((...args: any[]) => any) | undefined;
    "onUpdate:active"?: ((...args: any[]) => any) | undefined;
}>, {
    locked: boolean;
}, {}, {}, {}, string, import("vue").ComponentProvideOptions, true, {}, any>;
export default _default;
