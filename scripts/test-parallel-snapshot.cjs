'use strict'

const { isMainThread, Worker, parentPort } = require('node:worker_threads')
const { test } = require('node:test')
const { serialize, deserialize } = require('node:v8')
const assert = require('node:assert/strict')
const delay = require('node:timers/promises').setTimeout
const { ParallelGroup, createSession, loadParallelWasm, loadWasm } = require('flat-js-next/embed')

if (!isMainThread) {
    let session, incoming
    let loads = 0
    parentPort.on('message', async ({ id, action, data }) => {
        try {
            const value = await run(action, data)
            parentPort.postMessage({ id, value })
        } catch (e) {
            parentPort.postMessage({ id, error: e.stack })
        }
    })
    function run(action, data) {
        switch (action) {
            case 'start':
                incoming = data.inbox?.[0]
                session = createSession({
                    ...data,
                    globals: ['timers'],
                    modules: {
                        resolve: name => name,
                        load() {
                            loads++
                            return data.parallel.resume ? 'export default 20' : 'export default 10'
                        },
                    },
                })
                session.injectSharedReceiver('take', () => incoming)
                session.injectSharedSender('send2', 2, parcel => parentPort.postMessage({ parcel }))
                session.injectSharedSender('send3', 3, parcel => parentPort.postMessage({ parcel }))
                return session.unfinished.length
            case 'take':
                incoming = data
                return session.evaluateSync('globalThis.b = host__take(); globalThis.x = new Int32Array(b); x[2]')
            case 'sync':
                return session.evaluateSync(data)
            case 'eval':
                return session.evaluate(data)
            case 'loads':
                return loads
            case 'nested':
                session.injectHostFunction('nested')
                session.onHostCall(({ callId }) => session.resolveHostCall(callId, session.evaluateSync(data)))
                return session.evaluateSync('host__nested()')
            case 'result':
                return session.unfinished[data]
            case 'host':
                session.injectHostFunction('input')
                session.onHostCall(() => {})
                return
            case 'calls':
                return session.pendingHostCalls
            case 'answer':
                return session.resolveHostCall(session.pendingHostCalls[0].callId, data)
            case 'close':
                session.close()
                return
        }
    }
} else {
    const wasm = loadParallelWasm()
    function pair(t, start) {
        const worker = new Worker(__filename)
        t.after(() => worker.terminate())
        const pending = new Map(),
            parcels = []
        let serial = 0
        worker.on('message', ({ id, parcel, value, error }) => {
            if (parcel) return parcels.push(parcel)
            const request = pending.get(id)
            pending.delete(id)
            if (error) request.reject(Error(error))
            else request.resolve(value)
        })
        const call = (action, data) =>
            new Promise((resolve, reject) => {
                const id = ++serial
                pending.set(id, { resolve, reject })
                worker.postMessage({ id, action, data })
            })
        const init = start(worker)
        return {
            worker,
            call,
            parcels,
            ready: call('start', init),
            sync: code => call('sync', code),
            words: new Int32Array(init.parallel.memory.buffer),
        }
    }
    function create(t, options) {
        const group = new ParallelGroup(wasm, { watchdogMs: 5000, ...options })
        t.after(() => group.close())
        return { group, add: options => pair(t, w => ({ ...group.add(w, options), allowEval: options?.allowEval })) }
    }
    async function until(predicate) {
        const end = performance.now() + 4000
        while (!(await predicate())) {
            if (performance.now() > end) throw Error('Worker did not reach the expected state')
            await delay(1)
        }
    }
    async function restore(t, image) {
        const agents = {}
        const group = await ParallelGroup.restore(
            wasm,
            structuredClone(image),
            (id, init) => {
                agents[id] = pair(t, () => init)
                return agents[id].worker
            },
            { watchdogMs: 5000 }
        )
        t.after(() => group.close())
        await Promise.all(Object.values(agents).map(a => a.ready))
        return { group, agents }
    }

    test(
        'restore FIFO waits across three agents, a queued parcel, shared growth and private state',
        { timeout: 20000 },
        async t => {
            const { group, add } = create(t)
            const a = add(),
                b = add(),
                c = add()
            await Promise.all([a.ready, b.ready, c.ready])
            await a.sync(
                'globalThis.b=new SharedArrayBuffer(16,{maxByteLength:64});globalThis.x=new Int32Array(b); x[2]=42;host__send2(b);host__send3(b)'
            )
            assert.equal(await b.call('take', a.parcels[0]), 42)
            await a.sync('globalThis.p=Atomics.waitAsync(x,0,0).value;0')
            const blocked = b.sync('Atomics.wait(x,0,0)')
            // The queue head and tail point at different logical waiters.
            await until(() => Atomics.load(a.words, 10) !== Atomics.load(a.words, 11))
            const image = await group.snapshot()
            assert.equal(image.agents.length, 3)
            assert(image.arena.length < 256 * 65536)
            assert.equal(await a.sync('Atomics.notify(x,0)'), 2)
            assert.equal(await blocked, 'ok')
            assert.equal(await a.call('eval', 'p'), 'ok')
            await a.sync('x[2]=88')
            const clone = await restore(t, image)
            const { 1: r, 2: s, 3: u } = clone.agents
            const [parcel] = clone.group.restoredParcels
            assert.notEqual(parcel.group, a.parcels[1].group)
            await assert.rejects(u.call('take', a.parcels[1]), /parcel/)
            assert.equal(await u.call('take', parcel), 42)
            assert.equal(await u.sync('b.grow(32);x[2]=77;Atomics.notify(x,0,1)'), 1)
            assert.equal(await r.call('eval', 'p'), 'ok')
            assert.equal(await u.sync('Atomics.notify(x,0,1)'), 1)
            assert.equal(await s.call('result', 0), 'ok')
            assert.deepEqual(await s.sync('[x.length,x[2]]'), [8, 77])
            assert.deepEqual(await a.sync('[x.length,x[2]]'), [4, 88])
            await r.sync('host__send3(b)')
            assert.equal(await u.call('take', r.parcels[0]), 77)
            await Promise.all([r, s, u].map(w => w.call('close')))
            assert.equal((await clone.group.stats()).reserved, 0)
            await group.release(a.parcels[1])
        }
    )

    test('relative deadlines survive delayed restore and an idle wait is rearmed', { timeout: 15000 }, async t => {
        const { group, add } = create(t)
        const a = add()
        await a.ready
        await a.sync('globalThis.x = new Int32Array(new SharedArrayBuffer(4));globalThis.p=Atomics.waitAsync(x,0,0,1400).value;0')
        await delay(800)
        const image = await group.snapshot()
        await delay(900)
        const { agents } = await restore(t, image)
        const start = performance.now()
        assert.equal(await agents[1].call('eval', 'p'), 'timed-out')
        const elapsed = performance.now() - start
        assert(elapsed > 130 && elapsed < 1100, 'remaining ms ' + elapsed)
        assert.equal(await a.call('eval', 'p'), 'timed-out')
        const second = await group.snapshot()
        assert.equal(second.agents.length, 1)
        await assert.rejects(
            ParallelGroup.restore(loadWasm(), image, () => {}),
            /same Wasm build/
        )
        image.arena[0] ^= 1
        await assert.rejects(restore(t, image), /Damaged/)
    })

    test('running evaluateSync reaches a fuel boundary and both copies continue', { timeout: 15000 }, async t => {
        const { group, add } = create(t)
        const a = add(),
            b = add()
        await Promise.all([a.ready, b.ready])
        await a.sync('globalThis.x=new Int32Array(new SharedArrayBuffer(8));host__send2(x.buffer)')
        await b.call('take', a.parcels[0])
        const running = a.sync('let i=0; x[0]=1; while(x[1]===0)i++;i>0')
        while (!(await b.sync('x[0]'))) await delay(1)
        const image = await group.snapshot()
        await b.sync('x[1]=1')
        assert.equal(await running, true)
        const { agents } = await restore(t, image)
        await agents[2].sync('x[1]=1')
        assert.equal(await agents[1].call('result', 0), true)
    })

    test('no wait or timer is lost across repeated barriers and delayed synchronous restore', { timeout: 15000 }, async t => {
        const { group, add } = create(t)
        const a = add(),
            b = add()
        await Promise.all([a.ready, b.ready])
        await a.sync('globalThis.x = new Int32Array(new SharedArrayBuffer(8));host__send2(x.buffer)')
        await b.call('take', a.parcels[0])
        await a.sync(
            'globalThis.pending=Atomics.waitAsync(x,0,0).value;globalThis.timer=new Promise(r=>setTimeout(()=>r(71),800));0'
        )
        const first = a.call('eval', 'pending')
        const wait = b.sync('Atomics.wait(x,1,0,1100)')
        await delay(150)
        await group.snapshot()
        const image = await group.snapshot()
        assert.equal(await wait, 'timed-out')
        assert.equal(await b.sync('Atomics.notify(x,0)'), 1)
        assert.equal(await first, 'ok')
        const { agents } = await restore(t, image)
        const start = performance.now()
        assert.equal(await agents[1].call('eval', 'timer'), 71)
        assert(performance.now() - start > 100)
        assert.equal(await agents[2].call('result', 0), 'timed-out')
        assert(performance.now() - start > 300)
        assert.equal(await agents[2].sync('Atomics.notify(x,0)'), 1)
        assert.equal(await agents[1].call('result', 0), 'ok')
    })

    test('restore an outstanding host call and a queued script without replaying either', { timeout: 15000 }, async t => {
        const { group, add } = create(t)
        const a = add()
        await a.ready
        await a.call('host')
        const first = a.call('eval', 'globalThis.n=1;host__input(++n)')
        const second = a.call('eval', '++n')
        while (!(await a.call('calls')).length) await delay(1)
        const image = await group.snapshot()
        await a.call('answer', 20)
        assert.deepEqual(await Promise.all([first, second]), [20, 3])
        const { agents } = await restore(t, image)
        assert.deepEqual((await agents[1].call('calls'))[0].args, [2])
        await agents[1].call('answer', 30)
        assert.equal(await agents[1].call('result', 0), 30)
        assert.equal(await agents[1].call('result', 1), 3)
    })

    test(
        'a pause during startup reaches the idle worker, and a closing group cannot produce an image',
        { timeout: 15000 },
        async t => {
            const { group, add } = create(t)
            const a = add()
            // Observe the first ACTIVE slot even if the worker is still booting the guest.
            await until(() => Atomics.load(a.words, 16) === 1)
            const image = await group.snapshot()
            await a.ready
            assert.equal(image.agents.length, 1)
            await assert.rejects(
                ParallelGroup.restore(wasm, { ...image, agents: [] }, () => assert.fail('unexpected worker')),
                /roster/
            )
            await assert.rejects(
                ParallelGroup.restore(wasm, { ...image, agents: [...image.agents, ...image.agents] }, () =>
                    assert.fail('unexpected worker')
                ),
                /Damaged worker/
            )
            await a.sync('globalThis.b = new SharedArrayBuffer(16);0')
            const capture = group.snapshot()
            const other = group.snapshot()
            group.close()
            await assert.rejects(other, /in progress/)
            await assert.rejects(capture, /closed/)
        }
    )

    test(
        'a loaded dynamic import retains its place ahead of a queued script and the original source',
        { timeout: 15000 },
        async t => {
            const { group, add } = create(t)
            const a = add({ allowEval: false, canBlock: false })
            await a.ready
            await a.call('host')
            const first = a.call('eval', "globalThis.out=[];globalThis.p=import('m').then(m=>out.push(m.default));host__input()")
            await until(async () => (await a.call('loads')) === 1 && (await a.call('calls')).length)
            const second = a.call('eval', "out.push('queued')")
            await a.call('calls')
            const image = await group.snapshot()
            await a.call('answer', 7)
            await Promise.all([first, second])
            assert.deepEqual(await a.sync('out'), [10, 'queued'])
            const { agents } = await restore(t, image)
            const b = agents[1]
            await b.call('answer', 7)
            assert.equal(await b.call('result', 1), 2)
            assert.equal(await b.call('loads'), 0)
            assert.deepEqual(await b.sync('out'), [10, 'queued'])
            await assert.rejects(b.sync("eval('1')"), /does not allow/)
            await assert.rejects(b.sync('Atomics.wait(new Int32Array(new SharedArrayBuffer(4)),0,0,0)'), /cannot be called/)
        }
    )

    test('nested wait rejects capture without stranding the other workers', { timeout: 15000 }, async t => {
        const { group, add } = create(t)
        const a = add(),
            b = add()
        await Promise.all([a.ready, b.ready])
        await a.sync('globalThis.x=new Int32Array(new SharedArrayBuffer(12));host__send2(x.buffer)')
        await b.call('take', a.parcels[0])
        const waiting = a.call('nested', 'Atomics.wait(x,0,0)')
        await until(() => Atomics.load(a.words, 10) !== 0)
        await assert.rejects(group.snapshot(), /nested host call/)
        assert.equal(await b.sync('Atomics.notify(x,0)'), 1)
        assert.equal(await waiting, 'ok')
        assert.equal((await group.snapshot()).agents.length, 2)
    })

    test('restored parcel order survives reuse of an earlier parcel slot and a retired agent', { timeout: 15000 }, async t => {
        const { group, add } = create(t)
        const a = add(),
            b = add()
        await Promise.all([a.ready, b.ready])
        await a.sync(
            'globalThis.send = n=>{const x=new Int32Array(new SharedArrayBuffer(12));x[2]=n;host__send2(x.buffer)};send(1);send(2)'
        )
        assert.equal(await b.call('take', a.parcels[0]), 1)
        await a.sync('send(3)')
        await a.call('close')
        const restored = await restore(t, await group.snapshot())
        const ids = restored.group.restoredParcels.map(parcel => parcel.id)
        assert.deepEqual(
            ids,
            a.parcels.slice(1).map(parcel => parcel.id)
        )
        for (const [i, token] of restored.group.restoredParcels.entries()) {
            assert.equal(await restored.agents[2].call('take', token), i + 2)
        }
        const c = pair(t, worker => {
            const init = restored.group.add(worker)
            assert.equal(init.parallel.agent, 3)
            return init
        })
        await c.ready
    })

    test('rearm the full queue after a pause within the watchdog interval', { timeout: 15000 }, async t => {
        const { group, add } = create(t, { watchdogMs: 1800 })
        const a = add()
        await a.ready
        await a.sync(
            'globalThis.x=new Int32Array(new SharedArrayBuffer(4));globalThis.ps=Array.from({length:2048},()=>Atomics.waitAsync(x,0,0).value);0'
        )
        const restored = await restore(t, await group.snapshot())
        for (const agent of [a, restored.agents[1]]) {
            assert.equal(await agent.sync('Atomics.notify(x,0)'), 2048)
            assert.equal(await agent.call('eval', 'Promise.all(ps).then(values=>values.every(v=>v==="ok"))'), true)
        }
    })

    test(
        'serialized image supplies the inbox before the restored continuation consumes its parcel',
        { timeout: 15000 },
        async t => {
            const { group, add } = create(t)
            const a = add(),
                b = add()
            await Promise.all([a.ready, b.ready])
            await a.sync('globalThis.x=new Int32Array(new SharedArrayBuffer(12));x[2]=77;host__send2(x.buffer)')
            const pending = b.sync('Atomics.wait(new Int32Array(new SharedArrayBuffer(4)),0,0,400);new Int32Array(host__take())[2]')
            const rejected = assert.rejects(pending, /shared parcel/)
            await until(() => Atomics.load(a.words, 10) !== 0)
            const saved = serialize(await group.snapshot())
            await rejected
            const workers = {}
            const copy = await ParallelGroup.restore(wasm, deserialize(saved), (id, init, inbox) => {
                workers[id] = pair(t, () => ({ ...init, inbox }))
                return workers[id].worker
            })
            t.after(() => copy.close())
            await Promise.all(Object.values(workers).map(w => w.ready))
            assert.equal(await workers[2].call('result', 0), 77)
            await assert.rejects(workers[2].call('take', copy.restoredParcels[0]), /shared parcel/)
        }
    )
}
