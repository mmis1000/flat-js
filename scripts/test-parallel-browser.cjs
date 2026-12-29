'use strict'

// Run with an installed Playwright Chromium. The guest programs use the public
// bytecode format so the browser bundle only needs flat-js-next/embed/runtime.
const { chromium } = require(process.env.PLAYWRIGHT_CORE || 'playwright-core')
const { compiler, serializeBytecode } = require('flat-js-next/embed')
const webpack = require('webpack')
const path = require('node:path')
const fs = require('node:fs')
const http = require('node:http')
const assert = require('node:assert/strict')
const { once } = require('node:events')
const output = path.resolve(__dirname, '../.temp_cache/parallel-browser')

const worker = `
importScripts('/runtime.js')
onmessage = async ({ data: { init, parcel, recipient } }) => {
    const session = new flat.Session(init)
    if (parcel) session.injectSharedReceiver('take', () => parcel)
    else session.injectSharedSender('send', recipient, parcel => postMessage({ parcel }))
    const bytes = new Uint8Array(await (await fetch(parcel ? '/receiver' : '/sender')).arrayBuffer())
    const result = await session.evaluate(flat.deserializeBytecode(bytes))
    session.close()
    postMessage({ result })
    close()
}
`

async function main() {
    await new Promise((resolve, reject) => {
        webpack({
            entry: require.resolve('flat-js-next/embed/runtime'),
            target: 'web', mode: 'development', devtool: false,
            output: { path: output, filename: 'runtime.js', library: { name: 'flat', type: 'var' } },
        }, (error, stats) => {
            if (error || stats.hasErrors()) reject(error || Error(stats.toString({ all: false, errors: true })))
            else resolve()
        })
    })
    const code = source => serializeBytecode(compiler.script(source, 'parallel.js'))
    const files = {
        '/runtime.js': ['text/javascript', fs.readFileSync(path.join(output, 'runtime.js'))],
        '/worker.js': ['text/javascript', worker],
        '/parallel.wasm': ['application/wasm', fs.readFileSync(require.resolve('flat-js-next/wasm/parallel'))],
        '/sender': ['application/octet-stream', code(`
            const a = new Int32Array(new SharedArrayBuffer(8, {maxByteLength: 16}))
            const ready = Atomics.waitAsync(a, 0, 0, 5000)
            host__send(a.buffer)
            ready.value.then(status => [status, a.length, a[1]])
        `)],
        '/receiver': ['application/octet-stream', code(`
            const a = new Int32Array(host__take())
            a.buffer.grow(16)
            Atomics.store(a, 1, 42)
            Atomics.notify(a, 0)
        `)],
    }
    const server = http.createServer((req, res) => {
        if (req.url !== '/no-isolation') {
            res.setHeader('Cross-Origin-Opener-Policy', 'same-origin')
            res.setHeader('Cross-Origin-Embedder-Policy', 'require-corp')
        }
        const [type, data] = files[req.url] || ['text/html', '<script src="/runtime.js"></script>']
        res.setHeader('Content-Type', type)
        res.end(data)
    })
    server.listen(0,'127.0.0.1')
    await once(server,'listening')
    const url = 'http://127.0.0.1:' + server.address().port
    let browser
    try {
        browser = await chromium.launch()
        const page = await browser.newPage()
        const errors = []
        page.on('pageerror', error => errors.push(error.message))
        await page.goto(url + '/no-isolation')
        assert.match(await page.evaluate(async () => {
            const wasm = await WebAssembly.compileStreaming(fetch('/parallel.wasm'))
            try { new flat.ParallelGroup(wasm) } catch (e) { return e.message }
        }), /cross-origin isolation/)
        await page.goto(url)
        const result = await page.evaluate(async () => {
            const wasm = await WebAssembly.compileStreaming(fetch('/parallel.wasm'))
            const { promise, resolve, reject } = Promise.withResolvers()
            const group = new flat.ParallelGroup(wasm, { onFailure: reject, watchdogMs: 10000 })
            const sender = new Worker('/worker.js'), receiver = new Worker('/worker.js')
            const init = group.add(sender), target = group.add(receiver)
            const results = []
            const timer = setTimeout(() => reject(Error('No worker result')), 15000)
            try {
                let mainError
                try { new flat.Session(init) } catch (e) { mainError = e.message }
                sender.onmessage = receiver.onmessage = ({ data }) => {
                    if (data.parcel) receiver.postMessage({ init: target, parcel: data.parcel })
                    else {
                        results.push(data.result)
                        if (results.length === 2) resolve()
                    }
                }
                sender.postMessage({ init, recipient: target.parallel.agent })
                await promise
                return { mainError, value: results.find(Array.isArray), count: results.find(Number.isInteger), stats: await group.stats() }
            } finally {
                clearTimeout(timer)
                group.close()
            }
        })
        assert.match(result.mainError, /dedicated worker/)
        assert.deepEqual(result.value, ['ok', 4, 42])
        assert.equal(result.count, 1)
        assert.equal(result.stats.reserved, 0)
        assert.deepEqual(errors, [])
        console.log('Chromium', browser.version(), 'passed worker transfer, growth, waitAsync, notify, cleanup and isolation checks')
    } finally {
        await browser?.close()
        server.close()
    }
}
main().catch(error => { console.error(error); process.exitCode = 1 })
