export type CompactJsonValue = null | boolean | number | string | CompactJsonValue[] | {
    [key: string]: CompactJsonValue;
};
export type CompactJsonDelta = {
    kind: 'replace';
    value: CompactJsonValue;
} | {
    kind: 'object';
    entries: Record<string, CompactJsonDelta | {
        kind: 'delete';
    }>;
} | {
    kind: 'array';
    entries: Array<CompactJsonDelta | null>;
} | {
    kind: 'delete';
};
export declare const createCompactJsonDelta: (base: CompactJsonValue, next: CompactJsonValue) => CompactJsonDelta;
export declare const applyCompactJsonDelta: (base: CompactJsonValue, delta: CompactJsonDelta) => CompactJsonValue;
