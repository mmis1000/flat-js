import * as fs from 'node:fs'
import * as path from 'node:path'

const read = (file: string) => fs.readFileSync(path.join(__dirname, '../..', file), 'utf8')

/** `BPlusEqual` to `B_PLUS_EQUAL` */
const toRustName = (name: string) => name
    .replace(/([a-z0-9])([A-Z])/g, '$1_$2')
    .replace(/([A-Z])([A-Z][a-z])/g, '$1_$2')
    .toUpperCase()

const readEnum = (source: string, name: string) => {
    const body = source.split(`export const enum ${name} {`)[1].split(/^\}/m)[0].replace(/\/\*[^]*?\*\//g, '')
    let next = 0
    return Object.fromEntries([...body.matchAll(/(\w+)(?:\s*=\s*(\d+))?\s*(?:,|$)/g)].map(([, member, value]) => {
        const number = value === undefined ? next : Number(value)
        next = number + 1
        return [toRustName(member), number]
    }))
}

const readModule = (source: string, name: string) => {
    const body = source.split(`pub mod ${name} {`)[1].split(/^\}/m)[0]
    return Object.fromEntries([...body.matchAll(/pub const (\w+): \w+ = (\d+);/g)].map(([, constant, value]) => [constant, Number(value)]))
}

describe('the numbers in the bytecode', () => {
    const shared = read('src/compiler/shared.ts')
    const rust = read('crates/flat-js-bytecode/src/lib.rs')

    test.each([
        ['OpCode', 'op'],
        ['FunctionTypes', 'fn_type'],
        ['VariableType', 'var_type'],
        ['SetFlag', 'set_flag'],
        ['LiteralPoolKind', 'literal_kind'],
        ['ResolveType', 'resolve_type'],
        ['EvalFlag', 'eval_flag'],
    ])('%s is the same in the compiler and the Rust VM', (enumName, moduleName) => {
        const expected = readEnum(shared, enumName)
        expect(Object.keys(expected).length).toBeGreaterThan(1)
        expect(readModule(rust, moduleName)).toEqual(expected)
    })
})
