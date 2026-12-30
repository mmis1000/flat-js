'use strict'

const path = require('node:path')
const { Worker, parentPort } = require('node:worker_threads')
const TestStream = require('test262-stream')

// Terminate the worker on timeout so synchronous eval stress tests cannot
// prevent the rest of the language tree from running.
if (parentPort) {
    const { check, onRejection } = require('./test262-modules')
    process.on('unhandledRejection', onRejection)
    parentPort.on('message', async test => {
        let failure
        try {
            await check(test)
        } catch (error) {
            failure = String(error).split('\n')[0]
        }
        setImmediate(() => {
            parentPort.postMessage(failure || (process.exitCode ? 'Unhandled rejection' : null))
            process.exitCode = 0
        })
    })
} else {
    main().catch(error => { console.error(error); process.exitCode = 1 })
}

async function main() {
    const native = process.argv.includes('--native-compiler')
    const paths = process.argv.slice(2).filter(arg => arg !== '--native-compiler')
    if (!paths.length) paths.push('test/language')
    const stream = new TestStream(path.resolve(__dirname, '../node_modules/test262'), { paths, omitRuntime: true })
    const files = new Set()
    let passed = 0, failed = 0, unsupported = 0
    const iterator = stream[Symbol.asyncIterator]()
    async function scan() {
        let worker
        try {
            while (true) {
                const { done, value: test } = await iterator.next()
                if (done) break
                if (test.attrs.flags.module && test.scenario === 'strict mode') continue
                files.add(test.file)
                if (test.attrs.features?.includes('immutable-arraybuffer') && !ArrayBuffer.prototype.transferToImmutable) {
                    unsupported++
                    continue
                }
                worker ??= new Worker(__filename, { argv: native ? ['--native-compiler'] : [] })
                const error = await new Promise(resolve => {
                    const timeout = setTimeout(() => resolve('Timed out'), 10000)
                    const finish = value => {
                        clearTimeout(timeout)
                        resolve(value)
                    }
                    worker.once('message', finish)
                    worker.once('error', finish)
                    worker.postMessage({ file: test.file, attrs: test.attrs, contents: test.contents, scenario: test.scenario })
                })
                worker.removeAllListeners('message')
                worker.removeAllListeners('error')
                if (error) {
                    console.error('FAIL', test.file, test.scenario, String(error))
                    failed++
                    if (error === 'Timed out' || error instanceof Error) {
                        await worker.terminate()
                        worker = null
                    }
                } else passed++
                if ((passed + failed) % 2000 === 0) console.log({ files: files.size, passed, failed, unsupported })
            }
        } finally {
            await worker?.terminate()
        }
    }
    await Promise.all(Array.from({ length: 4 }, scan))
    console.log({ files: files.size, passed, failed, unsupported })
    if (failed || unsupported || !passed) process.exitCode = 1
}
