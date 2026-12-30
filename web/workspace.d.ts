import { type ProjectSections, type SourceFile } from './module-project';
export declare function useWorkspace(initial: SourceFile[]): {
    files: import("vue").Ref<{
        name: string;
        code: string;
        breakpoints: number[];
    }[], SourceFile[] | {
        name: string;
        code: string;
        breakpoints: number[];
    }[]>;
    active: import("vue").Ref<string, string>;
    currentFile: import("vue").ComputedRef<{
        name: string;
        code: string;
        breakpoints: number[];
    }>;
    highlighted: import("vue").Ref<string, string>;
    revision: import("vue").Ref<number, number>;
    sections: import("vue").ShallowRef<ProjectSections, ProjectSections>;
    replaceFiles: (next: SourceFile[]) => void;
    followSection: (program: number[]) => void;
    sectionInfo: (program?: number[]) => import("../src/compiler").DebugInfo | undefined;
};
