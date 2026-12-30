/** What the Rust REPL page keeps, so that refreshing it continues where it was. Each tab has its own record. */
import type { Expansion } from './components/rust-debugger-expansion';
import type { SourceFile } from './module-project';
export interface SavedDebugger {
    /** The modules of the running program in the order of evaluation, and which one is running */
    modules: {
        id: string;
        vmModId: number;
    }[];
    moduleIndex: number;
    /** Where the code of each module comes from. Compiling again could give other positions after an update. */
    sections: [vmModId: number, section: {
        name: string;
        sourceMap: ([number, number, number, number] | undefined)[];
        internals: boolean[];
    }][];
    selectedFrameIndex: number;
}
export interface SavedRepl {
    files: SourceFile[];
    active: string;
    snippet: string;
    output: string;
    history: string[];
    /** Missing if nothing ran yet */
    vm?: Uint8Array;
    /** Only while a program is paused */
    debug?: SavedDebugger;
}
/** How the debugger pane looks */
export interface SavedPane {
    collapsed: boolean;
    expansion: Expansion;
}
export declare function loadPane(): SavedPane;
/** This is done at once, while a record with a VM can be too large to write when the page closes. */
export declare function savePane(pane: SavedPane): void;
export declare function loadRepl(): Promise<SavedRepl | undefined>;
export declare function saveRepl(state: SavedRepl): Promise<void>;
