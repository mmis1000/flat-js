export declare const SERIALIZATION_PLAYGROUND_EXAMPLE_SOURCE = "const events = []\n\nfunction record(value) {\n    events.push(value)\n    log(events.join(' -> '))\n}\n\nasync function main() {\n    record('start')\n    vmSleep(2).then(() => {\n        record('later timer')\n    })\n    await vmSleep(1)\n    debugger\n    record('first after restore')\n}\n\nmain()\n";
export declare const SERIALIZATION_PLAYGROUND_CHECKPOINT_HISTORY_EXAMPLE_SOURCE = "const events = []\n\nfunction record(value) {\n    events.push(value)\n    log(events.join(' -> '))\n}\n\nrecord('root checkpoint')\ndebugger\nrecord('after first continue')\ndebugger\nrecord('after second continue')\ndebugger\nrecord('done')\n";
export type SerializationPlaygroundExampleBuild = {
    snapshotText: string;
    debugPausePtr: number;
};
export type SerializationPlaygroundCheckpointHistoryExampleBuild = {
    historyText: string;
    checkpointIds: [string, string, string];
    debugPausePtrs: [number, number, number];
};
export declare function createSerializationPlaygroundExampleVmGlobal(): Record<string, unknown>;
export declare function createSerializationPlaygroundExampleHostRegistry(log: (value: unknown) => void, vmGlobal?: Record<string, unknown>): import("./serialization").HostCapabilityRegistry;
export declare function createSerializationPlaygroundCheckpointHistoryExampleHostRegistry(log: (value: unknown) => void, vmGlobal?: Record<string, unknown>): import("./serialization").HostCapabilityRegistry;
export declare function buildSerializationPlaygroundExampleSnapshotDocument(): SerializationPlaygroundExampleBuild;
export declare function buildSerializationPlaygroundExampleSnapshotText(): string;
export declare function buildSerializationPlaygroundCheckpointHistoryExampleDocument(): SerializationPlaygroundCheckpointHistoryExampleBuild;
export declare function buildSerializationPlaygroundCheckpointHistoryExampleText(): string;
