export { compile } from './compiler';
export { run, getExecution } from './runtime';
export declare function compileAndRun(src: string, global?: any): any;
export { compileModule, createModuleLoader, ModuleLoader, type CompiledModule, type ModuleHost, type ModuleNamespace, type ModuleRequest } from './modules';
