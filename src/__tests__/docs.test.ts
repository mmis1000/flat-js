/** Runs the examples of the documentation, and checks that it is complete and that its links work. */
import * as fs from 'node:fs'
import * as path from 'node:path'
import { format } from 'node:util'
import * as ts from 'typescript'
import * as flatJs from '../index'
import * as compilerModule from '../compiler'
import * as embed from '../embed/node'
import * as embedRuntime from '../embed/runtime'
import * as nativeCompiler from '../embed/native-compiler'
import * as runtime from '../runtime'
import { Fields } from '../runtime'
import * as serialization from '../serialization'

const root = path.resolve(__dirname, '../..')
const pages = ['README.md', ...fs.readdirSync(path.join(root, 'docs')).map(name => `docs/${name}`)]
const read = (page: string) => fs.readFileSync(path.join(root, page), 'utf8').replace(/\r\n/g, '\n')
const documentation = pages.map(read).join('\n')

const modules: Record<string, unknown> = {
    'flat-js-next': flatJs,
    'flat-js-next/embed': embed,
    'flat-js-next/embed/runtime': embedRuntime,
    'flat-js-next/embed/native-compiler': nativeCompiler,
    './lib/compiler': compilerModule,
    // `Fields` only exists while TypeScript compiles
    './lib/runtime': { ...runtime, Fields: { step: Fields.step, done: Fields.done, evalResult: Fields.evalResult, scopes: Fields.scopes } },
    './lib/serialization': serialization,
}

type Example = [name: string, language: string, code: string]
const examples = pages.flatMap(page => {
    const text = read(page)
    return [...text.matchAll(/^```(js|ts)\n(.*?)^```$/gms)].map((match): Example =>
        [`${page}:${text.slice(0, match.index).split('\n').length + 1}`, match[1], match[2]])
}).filter(([, language, code]) => language === 'js' || code.includes('console.log'))

let running: object | undefined
afterEach(() => { running = undefined })

test.each(examples)('the example at %s', async (_, language, code) => {
    const expected = [...code.matchAll(/console\.log\(.*\) \/\/ (.*)$|^\/\/ prints: (.*)$/gm)].map(match => match[1] ?? match[2])
    const printed: string[] = []
    const script = language === 'js' ? code : ts.transpileModule(code, {
        compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ESNext },
    }).outputText
    const load = Object.assign((name: string) => modules[name] ?? require(name), { resolve: require.resolve })
    // Serve the packaged binaries at the URLs used by the browser examples.
    const fetchWasm = async (url: string) => {
        const files: Record<string, string> = {
            '/core-rust-linear.wasm': 'flat-js-next/wasm',
            '/flat-js-compiler.wasm': 'flat-js-next/wasm/compiler',
        }
        const bytes = fs.readFileSync(require.resolve(files[url]))
        return new Response(new Uint8Array(bytes), { headers: { 'Content-Type': 'application/wasm' } })
    }
    const output = { log: (...args: unknown[]) => { printed.push(format(...args)) } }
    new Function('require', 'exports', 'console', 'fetch', script)(load, {}, output, fetchWasm)
    // An example that prints too little is stopped by the time limit of the test
    const test = running = {}
    while (running === test && printed.length < expected.length) await new Promise(resolve => setImmediate(resolve))
    expect(printed).toEqual(expected)
})

test('the links lead somewhere', () => {
    const anchorsOf = (text: string) => [...text.replace(/^```.*?^```$/gms, '').matchAll(/^#+ (.*)$/gm)]
        .map(([, title]) => title.toLowerCase().replace(/[^\p{L}\p{N}\s_-]/gu, '').replace(/ /g, '-'))
    const withoutCode = (text: string) => text.replace(/^```.*?^```$/gms, '').replace(/`[^`\n]*`/g, '`')
    const broken = pages.flatMap(page => [...withoutCode(read(page)).matchAll(/\]\(([^)\s]+)\)/g)].map(match => match[1])
        .filter(link => !/^https?:/.test(link))
        .filter(link => {
            const [file, anchor] = link.split('#')
            const target = file ? path.join(path.dirname(page), file) : page
            if (!fs.existsSync(path.join(root, target))) return true
            return anchor !== undefined && !anchorsOf(read(target)).includes(anchor)
        }).map(link => `${page}: ${link}`))
    expect(broken).toEqual([])
})

/** Names of the public members of a class or an interface */
function membersOf(file: string, name: string): string[] {
    const source = ts.createSourceFile(file, fs.readFileSync(path.join(root, file), 'utf8'), ts.ScriptTarget.ESNext, true)
    const declaration = source.statements.find((node): node is ts.ClassDeclaration | ts.InterfaceDeclaration =>
        (ts.isClassDeclaration(node) || ts.isInterfaceDeclaration(node)) && node.name?.text === name)!
    return [...declaration.members].flatMap(member => (member.name && ts.isIdentifier(member.name) ? [member.name.text] : []))
}

test.each([
    ...['flat-js-next', 'flat-js-next/embed', 'flat-js-next/embed/runtime', './lib/serialization'].map(name => [name, Object.keys(modules[name] as object)]),
    ...['Session', 'SessionOptions', 'Limits', 'EvaluateOptions', 'AsyncOptions', 'HostFunctionOptions', 'HostCall', 'ModuleLoader']
        .map(name => [name, membersOf('src/embed/session.ts', name)]),
    ['WorkerCompilerOptions', membersOf('src/embed/worker-compiler.ts', 'WorkerCompilerOptions')],
    ...['ParallelGroup', 'ParallelAgent', 'ParallelOptions', 'ParallelSnapshot', 'SharedParcel'].map(name => [name, membersOf('src/embed/parallel.ts', name)]),
] as [string, string[]][])('everything of %s is documented', (_, names) => {
    expect(names.length).toBeGreaterThan(0)
    expect(names.filter(name => !new RegExp(`\\b${name}\\b`).test(documentation))).toEqual([])
})
