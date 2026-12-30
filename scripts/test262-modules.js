'use strict'

// Test262 supplies the assertions and fixtures. Only its harness runs as host JS.
// Both the test and every imported source are compiled and executed by Flat JS.
const fs = require('node:fs')
const path = require('node:path')
const vm = require('node:vm')
const TestStream = require('test262-stream')
const native = process.argv.includes('--native-compiler')
const { compile, compileModule } = require('./compiler-backend.cjs').compilerBackend(native)
const { nativeAwait, registerRealmAwait } = require('../lib/runtime')

const { createModuleLoader } = require('../lib/modules')
const root = path.resolve(__dirname, '../node_modules/test262')
const moduleDirectories = /^test[/\\]language[/\\](?:module-code|import|export|expressions[/\\](?:dynamic-import|import\.meta))[/\\]/
const isModuleTest = test => test.attrs.flags.module || moduleDirectories.test(test.file)

const testPromises = new WeakMap()
const realmAwaitScript = new vm.Script('(' + nativeAwait.toString() + ')')
function createTestRealm(test) {
    const context = vm.createContext(vm.constants.DONT_CONTEXTIFY)
    context.console = console
    testPromises.set(context.Promise.prototype, test.file + ' ' + test.scenario)
    registerRealmAwait(context, realmAwaitScript.runInContext(context))
    return context
}

async function execute(test) {
    const { flags, negative, includes } = test.attrs
    const id = path.resolve(root, test.file)
    // Test262 exercises non-extensible globals and non-configurable properties.
    const context = createTestRealm(test)
    const globalThis = context
    const options = {
        compiler: native ? { compile, compileModule } : undefined,
        globalThis,
        resolve(specifier, from, request) {
            const target = path.resolve(path.dirname(from), specifier)
            if (!target.startsWith(root + path.sep)) throw new TypeError('Invalid fixture path')
            return request.attributes.type ? target + '#' + request.attributes.type : target
        },
        load(key, request) {
            if (key === id && flags.module) return compiled
            const type = request?.attributes.type
            const file = type ? key.slice(0, -type.length - 1) : key
            if (type === 'bytes') {
                const data = globalThis.Uint8Array.from(fs.readFileSync(file))
                return { default: new globalThis.Uint8Array(data.buffer.transferToImmutable()) }
            }
            const source = fs.readFileSync(file, 'utf8')
            if (type === 'json') return { default: globalThis.JSON.parse(source) }
            if (type === 'text') return { default: source }
            return source
        },
    }
    const loader = createModuleLoader(options)
    let compiled
    let done
    if (flags.async) {
        done = new Promise((resolve, reject) => {
            globalThis.$DONE = error => error === undefined ? resolve() : reject(error)
        })
        done.catch(() => {})
    }
    globalThis.$262 = {
        global: globalThis,
        createRealm() {
            const realm = createTestRealm(test)
            const modules = createModuleLoader({ ...options, globalThis: realm })
            return { global: realm, evalScript: source => modules.runScript(source, id) }
        },
        evalScript: source => loader.runScript(source, id),
    }
    if (!flags.raw) {
        for (const include of ['sta.js', 'assert.js', ...includes]) {
            const helper = fs.readFileSync(path.join(root, 'harness', include), 'utf8')
            vm.runInContext(helper, context, { filename: include })
            // Host lexical declarations are invisible to the VM's global object.
            const declarations = helper.match(/defines:\s*\n((?:[ \t]+- [^\n]+\n)+)/)?.[1] ?? ''
            for (const [, name] of declarations.matchAll(/- ([$\w]+)/g)) {
                if (!(name in globalThis) && vm.runInContext('typeof ' + name, context) !== 'undefined') {
                    Object.defineProperty(globalThis, name, { configurable: true, get: () => vm.runInContext(name, context) })
                }
            }
        }
    }

    let phase = 'parse'
    try {
        if (flags.module) {
            compiled = compileModule(test.contents)
            phase = 'resolution'
            loader.link(id)
            phase = 'runtime'
            await loader.import(id)
        } else {
            const program = isModuleTest(test)
                ? loader.compileScript(test.contents)
                : compile(test.contents, { evalMode: true })[0]
            phase = 'runtime'
            loader.runScript(program, id)
        }
        if (done) await done
    } catch (error) {
        if (negative && phase !== negative.phase) throw new Error('Expected ' + negative.phase + ', failed during ' + phase + ': ' + error)
        throw error
    }
}

// Test262 observes completion through throws and $DONE. Report discarded
// test-realm promises separately, keeping assertion and runner failures fatal.
function rejectionFailsTest(reason, promise) {
    if (reason?.code === 'ENOENT' || reason?.code === 'EISDIR') return false
    const origin = testPromises.get(Object.getPrototypeOf(promise))
    if (!origin || reason?.constructor?.name === 'Test262Error' || reason?.name === 'Test262Error') return true
    console.warn('Discarded rejection', origin, String(reason))
    return false
}

function onRejection(reason, promise) {
    if (!rejectionFailsTest(reason, promise)) return
    console.error('Unhandled rejection', reason)
    process.exitCode = 1
}

async function check(test) {
    const { negative } = test.attrs
    try {
        await execute(test)
    } catch (error) {
        if (negative && (error?.constructor?.name === negative.type || error?.name === negative.type)) return
        throw error
    }
    if (negative) throw new Error('Expected ' + negative.phase + ' ' + negative.type)
}

async function main() {
    process.on('unhandledRejection', onRejection)
    const paths = process.argv.slice(2).filter(arg => arg !== '--native-compiler')
    if (paths[0] === '--class-elements') {
        paths.shift()
        for (const kind of ['statements', 'expressions']) {
            const dir = 'test/language/' + kind + '/class'
            paths.push(dir + '/elements')
            for (const file of fs.readdirSync(path.join(root, dir))) {
                if (/^static-init-.*\.js$/.test(file)) paths.push(dir + '/' + file)
            }
        }
    }
    if (paths[0] === '--resources') {
        paths.shift()
        const base = 'test/language/statements/'
        paths.push(base + 'using', base + 'await-using')
        for (const dir of ['for-of', 'for-await-of']) {
            for (const file of fs.readdirSync(path.join(root, base, dir))) {
                if (/using.*\.js$/.test(file)) paths.push(base + dir + '/' + file)
            }
        }
    }
    const defaultSuite = !paths.length
    if (defaultSuite) paths.push('test/language')
    const stream = new TestStream(root, { paths, omitRuntime: true })
    const files = new Set()
    let passed = 0, failed = 0, unsupported = 0
    for await (const test of stream) {
        if (defaultSuite && !isModuleTest(test)) continue
        // ECMAScript modules have a single, inherently strict scenario.
        if (test.attrs.flags.module && test.scenario === 'strict mode') continue
        if (defaultSuite && test.attrs.features?.includes('immutable-arraybuffer')
            && typeof ArrayBuffer.prototype.transferToImmutable !== 'function') {
            unsupported++
            continue
        }
        files.add(test.file)
        let timer
        try {
            await Promise.race([check(test), new Promise((_, reject) => {
                timer = setTimeout(() => reject(new Error('Timed out')), 5000)
            })])
            passed++
        } catch (error) {
            failed++
            console.error('FAIL', test.file, test.scenario, String(error).split('\n')[0])
            if (process.env.VERBOSE) console.error(error.stack)
        } finally {
            clearTimeout(timer)
        }
    }
    console.log({ files: files.size, passed, failed, unsupported })
    if (unsupported) console.log('Use Node 26 with --js-immutable-arraybuffer for import-bytes tests.')
    if (failed || !passed) process.exitCode = 1
}

function executeAgent(test, print) {
    process.on('unhandledRejection', (reason, promise) => {
        if (rejectionFailsTest(reason, promise)) {
            print('Test262:AsyncTestFailure:Error: Unhandled rejection ' + String(reason))
        }
    })
    execute(test).then(() => {
        if (test.attrs.flags.async) print('Test262:AsyncTestComplete')
    }, error => {
        const name = error?.name || error?.constructor?.name || 'Error'
        print('Test262:AsyncTestFailure:' + name + ': ' + String(error))
    })
}

module.exports = { executeAgent, isModuleTest, check, onRejection }
if (require.main === module) main().catch(error => { console.error(error); process.exitCode = 1 })
