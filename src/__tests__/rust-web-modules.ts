import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import type { RustModules } from '../../web/rust-host'

const load = (file: string) => readFileSync(join(__dirname, '../../lib/wasm-lab', file))

export const vmBytes = load('core-rust-linear.wasm')
export const rustModules: RustModules = {
    wasm: new WebAssembly.Module(vmBytes),
    compiler: new WebAssembly.Module(load('flat-js-compiler.wasm')),
}
