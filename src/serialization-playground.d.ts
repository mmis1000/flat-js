import { type ExecutionSnapshot, type SnapshotHistory, type VmAsyncSession, type VmAsyncSessionRunResult, type VmAsyncSessionSnapshot } from './serialization';
export type PlaygroundSnapshotDocument = {
    kind: 'history';
    history: SnapshotHistory;
} | {
    kind: 'vmAsyncSession';
    snapshot: VmAsyncSessionSnapshot;
    debugPausePtr?: number;
} | {
    kind: 'execution';
    snapshot: ExecutionSnapshot;
    debugPausePtr?: number;
};
export declare function continueVmAsyncSession(session: VmAsyncSession): VmAsyncSessionRunResult;
export declare function serializePlaygroundSnapshotDocument(document: Exclude<PlaygroundSnapshotDocument, {
    kind: 'history';
}>): string;
export declare function parsePlaygroundSnapshotDocument(text: string): PlaygroundSnapshotDocument;
export declare function relabelSnapshotCheckpoint(history: SnapshotHistory, checkpointId: string, label?: string): SnapshotHistory;
export declare function deleteSnapshotCheckpointBranch(history: SnapshotHistory, checkpointId: string): SnapshotHistory;
