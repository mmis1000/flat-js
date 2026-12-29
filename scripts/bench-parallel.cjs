'use strict'

// Costs seen by the guest. Compile before starting each timer. Run outside CI
// because scheduling and the host's Wasm optimizing tier affect these numbers.
const { Worker, isMainThread, parentPort } = require('node:worker_threads')
const { once } = require('node:events')
const { performance } = require('node:perf_hooks')
const assert = require('node:assert/strict')
const { createSession, ParallelGroup, compiler, loadParallelWasm } = require('flat-js-next/embed')

const write = '(()=>{for(let i=0;i<50000;i++) x[i&7]++;return x[0]})()'
const increment = '(()=>{for(let i=0;i<5000;i++)Atomics.add(x,0,1);return 5000})()'
const allocate = '(()=>{for(let i=0;i<2000;i++)new SharedArrayBuffer(64);return 2000})()'
function exchange(me) {
    return `(()=>{
        for(let i=0;i<250;i++){
            while(Atomics.load(x,1)!==${me}) Atomics.wait(x,1,${1-me})
            Atomics.store(x,1,${1-me})
            Atomics.notify(x,1,1)
        }
        return 250
    })()`
}

if (!isMainThread) {
    let session, parcel
    parentPort.on('message', ({ init, source, recipient, receive }) => {
        if (init) {
            session = createSession(init)
            if (recipient) session.injectSharedSender('share', recipient, p => { parcel = p })
            if (receive) session.injectSharedReceiver('take', () => receive)
        }
        if (source === 'close') {
            session.close()
            parentPort.close()
            parentPort.postMessage({})
            return
        }
        const code = compiler.script(source, 'benchmark')
        const start = performance.now()
        const result = session.evaluateSync(code)
        parentPort.postMessage({ ms: performance.now() - start, result, parcel })
    })
} else main().catch(e => { console.error(e); process.exitCode = 1 })

async function main() {
    const group = new ParallelGroup(loadParallelWasm())
    const workers = [new Worker(__filename), new Worker(__filename)]
    const [producer, consumer] = workers.map(worker => group.add(worker))
    const [a,b] = workers.map(worker => async (source, options = {}) => {
        const answer = once(worker, 'message')
        worker.postMessage({ ...options, source })
        return (await answer)[0]
    })
    async function median(name, measure) {
        const times = []
        for (let i=0; i<7; i++) {
            const ms = await measure()
            if (i >= 2) times.push(ms)
        }
        console.log(name, times.sort((a,b) => a-b)[2].toFixed(3), 'ms')
    }
    try {
        console.log(process.version, process.platform, process.arch)
        const regular = createSession()
        const code = compiler.script(write, 'benchmark')
        regular.evaluateSync('globalThis.x = new Int32Array(8);0')
        await median('Ordinary build, 50k private increments', () => {
            const t = performance.now()
            regular.evaluateSync(code)
            return performance.now() - t
        })
        regular.close()
        await a('globalThis.x = new Int32Array(8);0', { init: producer, recipient: consumer.parallel.agent })
        await median('Parallel build, 50k private increments', async () => (await a(write)).ms)
        const { parcel } = await a('globalThis.x = new Int32Array(new SharedArrayBuffer(32, {maxByteLength:65536}));host__share(x.buffer)')
        await b('globalThis.x = new Int32Array(host__take());0', { init: consumer, receive: parcel })
        console.log('One buffer shared by two guests', await group.stats())
        await median('50k shared increments without contention', async () => (await a(write)).ms)
        await a('x.fill(0);0')
        const pair = async (left,right) => Math.max(...(await Promise.all([a(left), b(right)])).map(r => r.ms))
        await median('10k atomic adds across two workers', () => pair(increment,increment))
        assert.equal((await a('x[0]')).result, 70000)
        await median('250 wait/notify round trips', () => pair(exchange(0),exchange(1)))
        await median('2k allocations of 64 bytes with GC', async () => (await a(allocate)).ms)
        await Promise.all([a('close'), b('close')])
        assert.equal((await group.stats()).reserved, 0)
    } finally {
        group.close()
        for (const worker of workers) await worker.terminate()
    }
}
