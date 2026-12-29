'use strict'

// Integration tests exercise the public API in real worker threads, including the
// coordinator's error path. Each test owns its group and independent VM instances.
const { isMainThread, Worker, parentPort } = require('node:worker_threads')
const { test } = require('node:test')
const assert = require('node:assert/strict')
const { setTimeout: delay } = require('node:timers/promises')
const { ParallelGroup, createSession, loadParallelWasm, loadWasm, restoreSession } = require('flat-js-next/embed')

if (!isMainThread) {
    let session, arena
    const inbox = []
    parentPort.on('message', async ({ id, op, data }) => {
        try {
            const result = await run(op, data)
            parentPort.postMessage({ id, result })
        } catch (error) {
            parentPort.postMessage({ id, error: error.stack, code: error.code })
        }
    })
    async function run(op, data) {
        switch (op) {
            case 'start':
                arena = data.parallel.memory
                session = createSession({ ...data, now: () => 42 })
                session.injectSharedReceiver('receive', () => inbox.shift())
                return session.evaluateSync('Date.now()')
            case 'sender': {
                const { name, recipient } = data
                session.injectSharedSender(name, recipient, parcel => parentPort.postMessage({ parcel }))
                return
            }
            case 'enqueue': inbox.push(data); return
            case 'eval': return session.evaluate(data)
            case 'sync': return session.evaluateSync(data)
            case 'nested': {
                session.injectHostFunction('outer')
                session.onHostCall(({ callId }) => session.resolveHostCall(callId, session.evaluateSync(data)))
                return session.evaluateSync('host__outer()')
            }
            case 'memory': return session.memoryUsed
            case 'snapshot': return session.snapshot({ portable: data })
            case 'abort': {
                const controller = new AbortController()
                const result = session.evaluate(data, { signal: controller.signal })
                setTimeout(() => controller.abort(), 20)
                return result
            }
            case 'queuedAbort': {
                const controller = new AbortController()
                const pending = session.evaluate(data, { signal: controller.signal })
                const aborted = assert.rejects(pending, { code: 'aborted' })
                setTimeout(() => controller.abort(), 20)
                assert.throws(() => session.evaluateSync('42'), /busy/)
                await aborted
                return session.closed
            }
            case 'close': session.close(); return
            case 'abandon': {
                // Simulate a worker disappearing inside a metadata critical section.
                const words = new Int32Array(arena.buffer)
                if (data !== undefined) assert.equal(Atomics.compareExchange(words, data / 4, 0, 1), 0)
                process.exit(1)
                break
            }
            case 'stall': return Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0)
            case 'throwingSender': {
                const { name, recipient, size } = data
                session.injectSharedSender(name, recipient, () => { throw new Error('x'.repeat(size)) })
                return
            }
            case 'stalledModule': {
                session = createSession({
                    ...data,
                    modules: {
                        load: () => {
                            parentPort.postMessage({ started: true })
                            return new Promise(() => {})
                        },
                    },
                })
                return session.evaluateModule('import "never";', { url: 'main.js' })
            }
            default: throw Error(op)
        }
    }
} else {
    const wasm = loadParallelWasm()
    const scenario = (name, body, options) => test(name, { timeout: 30000 }, async t => {
        const group = new ParallelGroup(wasm, options)
        t.after(() => group.close())
        const agent = async options => {
            const worker = new Worker(__filename)
            t.after(() => worker.terminate())
            const init = group.add(worker, options)
            const parcels = []
            const pending = new Map()
            worker.on('message', ({ id, parcel, error, result, code }) => {
                if (parcel) return parcels.push(parcel)
                const outcome = pending.get(id)
                pending.delete(id)
                if (error) outcome.reject(Object.assign(Error(error), { code }))
                else outcome.resolve(result)
            })
            let next = 0
            const call = (op, data) => new Promise((resolve, reject) => {
                const id = ++next
                pending.set(id, { resolve, reject })
                worker.postMessage({ id, op, data })
            })
            assert.throws(() => createSession(init), /dedicated worker/)
            assert.throws(() => restoreSession(new Uint8Array(), init), /parallel session/)
            assert.equal(await call('start', { ...init, limits: options?.limits, globals: options?.globals }), 42)
            return {
                call, parcels, id: init.parallel.agent, eval: code => call('eval', code),
                sync: code => call('sync', code), close: () => call('close'),
                sender: (name, to) => call('sender', { name, recipient: to.id }),
                enqueue: parcel => call('enqueue', parcel),
            }
        }
        await body(group, agent, t)
    })

    test('ordinary and parallel modules have separate memory contracts', () => {
        assert.deepEqual(WebAssembly.Module.imports(loadWasm()), [])
        assert.deepEqual(WebAssembly.Module.imports(wasm).map(i => i.name), ['memory', 'shared'])
        assert.throws(() => createSession({ wasm }), /attachment/)
        assert.throws(() => new ParallelGroup(loadWasm()), /parallel flat-js/)
        assert.throws(() => new ParallelGroup(wasm, { pages: 2 }), /pages/)
        const ordinary = createSession()
        try {
            assert.equal(ordinary.evaluateSync('new SharedArrayBuffer(4).byteLength'), 4)
            assert.throws(() => ordinary.injectSharedReceiver('recv', () => {}), /parallel/)
        } finally { ordinary.close() }
    })

    scenario('creator exits, receivers share bytes and grow, independent heaps reclaim the last pin', async (group, agent) => {
        const a = await agent(), b = await agent(), c = await agent()
        await a.sender('toB', b)
        await a.sender('toC', c)
        await a.sync('globalThis.buf = new SharedArrayBuffer(16,{maxByteLength:1024}); new Int32Array(buf)[1]=41; host__toB(buf); host__toC(buf)')
        await a.close()
        await b.enqueue(a.parcels[0])
        await c.enqueue(a.parcels[1])
        const consume = 'globalThis.buf=host__receive(); globalThis.view=new Int32Array(buf); view[1]'
        assert.equal(await b.sync(consume), 41)
        assert.equal(await c.sync(consume), 41)
        await b.sync('buf.grow(24)')
        assert.equal(await c.sync('view.length'), 6)
        assert.equal(await c.sync('view[5]'), 0)
        const waiting = c.sync('Atomics.wait(view,0,0,3000)')
        assert.equal(await b.sync('view[1]++; let n=0; while (!n) n=Atomics.notify(view,0); n'), 1)
        assert.equal(await waiting, 'ok')
        assert.equal(await c.sync('view[1]'), 42)
        assert.deepEqual(await group.stats(), { live: 24, reserved: 1024, capacity: 254 * 65536 })
        await b.close()
        await c.close()
        assert.equal((await group.stats()).reserved, 0)
    })

    scenario('same-agent and remote promises, mismatch, deadline and repeated slot reuse', async (group, agent) => {
        const a = await agent(), b = await agent()
        await a.sender('send', b)
        await a.sync('globalThis.x=new Int32Array(new SharedArrayBuffer(8)); host__send(x.buffer)')
        await b.enqueue(a.parcels.shift())
        await b.sync('globalThis.x=new Int32Array(host__receive());0')
        assert.equal(await a.sync('Atomics.wait(x,0,3)'), 'not-equal')
        assert.equal(await a.sync('Atomics.wait(x,0,0,5)'), 'timed-out')
        assert.equal(await a.call('nested','Atomics.wait(x,0,0,5)'), 'timed-out')
        assert.equal(await a.eval('Atomics.waitAsync(x,0,0,5).value'), 'timed-out')
        assert.deepEqual(await a.eval('(()=>{ const order=[]; const p=Atomics.waitAsync(x,0,0).value.then(()=>order.push(1)); Atomics.notify(x,0); return Promise.resolve().then(()=>{order.push(2);return order}) })()'), [1,2])
        for (let i = 0; i < 8; i++) {
            await a.sync('globalThis.p=Atomics.waitAsync(x,0,0,5000).value;0')
            const done = a.eval('p')
            assert.equal(await b.sync('Atomics.notify(new BigInt64Array(x.buffer),0,1)'), 1)
            assert.equal(await done, 'ok')
        }
        await a.sync('globalThis.p=Atomics.waitAsync(x,0,0).value;0')
        await a.close()
        assert.equal(await b.sync('Atomics.notify(x,0)'), 0)
        await b.close()
        assert.equal((await group.stats()).reserved, 0)
    })

    scenario('mixed sync and async waits at one byte offset use FIFO and retain memory during GC', async (group, agent) => {
        const a = await agent(), b = await agent()
        await a.sender('send', b)
        await a.sync('globalThis.x=new Int32Array(new SharedArrayBuffer(16),8);host__send(x.buffer)')
        await b.enqueue(a.parcels[0])
        await b.sync('globalThis.y=new BigInt64Array(host__receive());0')
        await a.sync('globalThis.first=Atomics.waitAsync(x,0,0,5000).value;0')
        const second = a.sync('Atomics.wait(x,0,0,5000)')
        assert.equal(await b.sync('Atomics.notify(y,0,1)'), 0)
        assert.equal(await b.sync('Atomics.notify(y,1,1)'), 1)
        assert.equal(await b.sync('let n=0;while(!n)n=Atomics.notify(y,1);n'), 1)
        assert.equal(await second, 'ok')
        assert.equal(await a.eval('first'), 'ok')
        await a.sync('globalThis.pending=Atomics.waitAsync(x,0,0).value;x=null;for(let i=0;i<2000;i++)new SharedArrayBuffer(1);0')
        assert.equal(await b.sync('Atomics.notify(y,1)'), 1)
        assert.equal(await a.eval('pending'), 'ok')
        await a.close()
        await b.close()
        assert.equal((await group.stats()).reserved, 0)
    })

    scenario('a late join does not reinitialize live allocations', async (group, agent) => {
        const a = await agent()
        await a.sync('globalThis.x=new Int32Array(new SharedArrayBuffer(4)); x[0]=151')
        const b = await agent()
        await a.sender('send', b)
        await a.sync('host__send(x.buffer)')
        await b.enqueue(a.parcels.shift())
        assert.equal(await b.sync('new Int32Array(host__receive())[0]'), 151)
        assert.equal((await group.stats()).reserved, 4)
        await a.close()
        await b.close()
    })

    scenario('parcels are single use, scoped and released, and aliases share one quota charge', async (group, agent) => {
        const a = await agent(), b = await agent(), c = await agent()
        await a.sender('send', b)
        await a.sync('globalThis.buf=new SharedArrayBuffer(16,{maxByteLength:1048576});host__send(buf);host__send(buf);host__send(buf)')
        const [first, second, third] = a.parcels
        await assert.rejects(group.release({ ...third, group: 'stale' }), /another group/)
        await group.release(third)
        for (const [target, parcel] of [[b, third], [c, first], [b, { ...first, group: 'other' }]]) {
            await target.enqueue(parcel)
            await assert.rejects(target.sync('host__receive()'), /parcel/)
        }
        const before = await b.call('memory')
        await b.enqueue(first)
        await b.sync('globalThis.b1=host__receive();0')
        await b.enqueue(first)
        await assert.rejects(b.sync('host__receive()'), /parcel/)
        await b.enqueue(second)
        assert.equal(await b.sync('globalThis.b2=host__receive(); new Uint8Array(b2)[3]=17;new Uint8Array(b1)[3]'), 17)
        const used = await b.call('memory') - before
        assert(used > 1000000 && used < 1500000, 'alias charge was ' + used)
        await Promise.all([a.close(), b.close(), c.close()])
        assert.equal((await group.stats()).reserved, 0)
    })

    scenario('concurrent integer RMW, BigInt and distinct private state', async (group, agent) => {
        const a = await agent(), b = await agent()
        await a.sender('send', b)
        await a.sync('globalThis.buf=new SharedArrayBuffer(32);globalThis.local=1;host__send(buf)')
        await b.enqueue(a.parcels[0])
        await b.sync('globalThis.buf=host__receive();globalThis.local=2;0')
        const increment = '(()=>{const a=new Int32Array(buf), b=new BigUint64Array(buf); for(let i=0;i<5000;i++){Atomics.add(a,0,1);Atomics.add(b,1,1n)}return local})()'
        assert.deepEqual(await Promise.all([a.sync(increment), b.sync(increment)]), [1,2])
        assert.deepEqual(await a.sync('[new Int32Array(buf)[0],Number(new BigUint64Array(buf)[1])]'), [10000,10000])
        await a.close()
        await b.close()
    })

    scenario('aligned ordinary reads never mix halves from racing writes', async (_, agent) => {
        const a = await agent(), b = await agent()
        await a.sender('send', b)
        await a.sync('globalThis.buf=new SharedArrayBuffer(48);host__send(buf)')
        await b.enqueue(a.parcels[0])
        await b.sync('globalThis.buf=host__receive();0')
        const start = `
            const state = new Int32Array(buf,0,2), i = new Uint32Array(buf,8), f = new Float64Array(buf,16)
            Atomics.add(state,0,1)
            Atomics.notify(state,0)
            if (Atomics.load(state,0) === 1) Atomics.wait(state,0,1,5000)
            if (Atomics.load(state,0) !== 2) throw Error('Workers missed the barrier')
        `
        const [writes, reads] = await Promise.all([
            a.sync(start + `
                for(let k=0;k<50000;k++) {
                    i[0] = k&1 ? 0x11223344 : 0xaabbccdd
                    f[0] = k&1 ? 1.23456789 : -9.87654321
                }
                Atomics.store(state,1,1)`),
            b.sync(start + `
                let count = 0
                for(let k=0;k<50000;k++) {
                    const n = i[0], x = f[0]
                    if(n !== 0 && n !== 0x11223344 && n !== 0xaabbccdd) throw Error('Torn integer')
                    if(x !== 0 && x !== 1.23456789 && x !== -9.87654321) throw Error('Torn float')
                    count++
                }
                count`),
        ])
        assert.deepEqual([writes, reads], [1, 50000])
        await a.close()
        await b.close()
    })

    scenario('growth races never erase already published writes', async (_, agent) => {
        const a = await agent(), b = await agent()
        await a.sender('send', b)
        await a.sync('globalThis.buf=new SharedArrayBuffer(4,{maxByteLength:16384});host__send(buf)')
        await b.enqueue(a.parcels[0])
        await b.sync('globalThis.buf=host__receive();0')
        const grow = `
            const words = new Uint32Array(buf)
            for(let i=1;i<4096;i++){
                try { buf.grow((i+1)*4) } catch(e) { if(!(e instanceof RangeError) || words.length <= i) throw e }
                Atomics.add(words,i,1)
            }
            words.length`
        assert.deepEqual(await Promise.all([a.sync(grow), b.sync(grow)]), [4096, 4096])
        assert.equal(await a.sync('words.subarray(1).every(value=>value===2)'), true)
        await a.close()
        await b.close()
    })

    scenario('snapshot refusal and nonblocking agent', async (_, agent) => {
        const a = await agent({ canBlock: false })
        await assert.rejects(a.sync('Atomics.wait(new Int32Array(new SharedArrayBuffer(4)),0,0,0)'), /TypeError/)
        await assert.rejects(a.call('snapshot', false), /snapshotted/)
        await assert.rejects(a.call('snapshot', true), /snapshotted/)
        await a.close()
    })

    scenario('garbage collection retries exhausted descriptors, extents are zeroed on reuse', async (group, agent) => {
        const a = await agent()
        assert.equal(await a.sync('for(let i=0;i<2200;i++)new SharedArrayBuffer(1); 123'), 123)
        assert.equal(await a.sync('(()=>{for(let i=0;i<5;i++){ const v=new Int32Array(new SharedArrayBuffer(8*1024*1024)); if(v[0])return false; v[0]=123 } return true})()'), true)
        await assert.rejects(a.sync('new SharedArrayBuffer(0,{maxByteLength:16777216})'), /RangeError/)
        await a.close()
        assert.equal((await group.stats()).reserved, 0)
    })

    scenario('failed imports and quota rejection roll back the parcel pin', async (group, agent) => {
        const a = await agent(), b = await agent({limits:{memoryBytes:16*1024*1024}})
        await a.sender('send', b)
        await a.sync('host__send(new SharedArrayBuffer(4,{maxByteLength:12*1024*1024}))')
        await a.close()
        await b.enqueue(a.parcels.shift())
        await assert.rejects(b.sync('host__receive()'), /parcel/)
        assert.equal((await group.stats()).reserved, 0)
        await assert.rejects(b.sync('new SharedArrayBuffer(4,{maxByteLength:12*1024*1024})'), /RangeError/)
        assert.equal((await group.stats()).reserved, 0)
        await b.close()
    })

    scenario('an aliased set whose temporary copy exceeds quota fails before writing', async (_, agent) => {
        const a = await agent({ limits: { memoryBytes: 24 * 1024 * 1024 } })
        await a.sync('globalThis.x = new Uint8Array(new SharedArrayBuffer(9 * 1024 * 1024)); x[0] = 123')
        assert.equal(await a.sync('try { x.set(x) } catch(e) { e.name }'), 'RangeError')
        assert.equal(await a.sync('x[0]'), 123)
        await a.close()
    })

    scenario('abort, close, time limit and coordinator cancellation wake suspended agents', async (group, agent) => {
        const wait = 'Atomics.wait(new Int32Array(new SharedArrayBuffer(4)),0,0)'
        const a = await agent(), b = await agent(), c = await agent({limits:{timeMs:100}}), d = await agent()
        await assert.rejects(a.call('abort',wait), { code:'aborted' })
        const closing = assert.rejects(b.eval(wait), { code:'closed' })
        await delay(20)
        await b.close()
        await closing
        await assert.rejects(c.sync(wait), { code:'time' })
        const parked = assert.rejects(d.sync(wait), { code:'aborted' })
        await delay(20)
        await group.cancel(d.id)
        await parked
        assert.equal((await group.stats()).reserved, 0)
    })

    scenario('a sync evaluation behind a queued async wait leaves its abort timer runnable', async (_, agent) => {
        const a = await agent()
        assert.equal(await a.call('queuedAbort', 'Atomics.wait(new Int32Array(new SharedArrayBuffer(4)),0,0,3000)'), true)
    })

    // Lock offsets in arena.rs. A failed worker cannot be relied on to unlock either one.
    for (const [lock, offset] of [['ALLOC', 12], ['QUEUE', 16]]) {
        scenario('abrupt worker loss with ' + lock + ' held fails the whole group', async (group, agent) => {
            const a = await agent(), b = await agent()
            await b.sync('globalThis.x = new Int32Array(new SharedArrayBuffer(4)); Atomics.waitAsync(x,0,0);0')
            void a.call('abandon', offset)
            for (let i=0; i<100 && !group.closed; i++) await delay(10)
            assert.match(group.failure?.message ?? '', /without closing/)
            await assert.rejects(group.stats(), /without closing/)
        })
    }

    scenario('the coordinator can abort a synchronously blocked guest through its signal', async (group, agent) => {
        const controller = new AbortController()
        const a = await agent({ signal: controller.signal })
        const waiting = assert.rejects(a.sync('Atomics.wait(new Int32Array(new SharedArrayBuffer(4)),0,0,5000)'), { code:'aborted' })
        await delay(25)
        controller.abort()
        await waiting
        assert.equal((await group.stats()).reserved, 0)
    })

    scenario('watchdog detects a silent worker while allowing a VM to park', async (group, agent) => {
        const a = await agent()
        assert.equal(await a.sync('Atomics.wait(new Int32Array(new SharedArrayBuffer(4)),0,0,3500)'), 'timed-out')
        void a.call('stall')
        for (let i=0; i<100 && !group.closed; i++) await delay(50)
        assert.match(group.failure?.message ?? '', /stopped reporting progress/)
    }, { watchdogMs: 3000 })

    scenario('reusing a closed worker does not throw or get killed by the old group', async (group, _, t) => {
        const worker = new Worker(__filename)
        t.after(() => worker.terminate())
        const send = (op, data) => new Promise((resolve, reject) => {
            const onMsg = ({ error, result, code }) => {
                worker.off('message', onMsg)
                if (error) reject(Object.assign(Error(error), { code }))
                else resolve(result)
            }
            worker.on('message', onMsg)
            worker.postMessage({ id: 1, op, data })
        })
        const init1 = group.add(worker)
        assert.equal(await send('start', init1), 42)
        await send('close')
        // Immediate re-registration in the same group succeeds
        const init2 = group.add(worker)
        assert.equal(await send('start', init2), 42)
        await send('close')
        // Moving to a second group and closing the first keeps the worker alive
        const groupB = new ParallelGroup(wasm)
        t.after(() => groupB.close())
        const initB = groupB.add(worker)
        assert.equal(await send('start', initB), 42)
        group.close()
        assert.equal(await send('sync', '21 * 2'), 42)
        await send('close')
    })

    scenario('cancelling an unattached registration releases its parcels without failing the group', async (group, agent, t) => {
        const a = await agent()
        const unused = new Worker(__filename)
        t.after(() => unused.terminate())
        const init = group.add(unused)
        await a.sender('send', { id: init.parallel.agent })
        await a.sync('host__send(new SharedArrayBuffer(1024))')
        assert.equal((await group.stats()).reserved, 1024)
        await group.cancel(init.parallel.agent)
        assert.equal(group.closed, false)
        assert.equal(await a.sync('1 + 1'), 2)
        await a.close()
        assert.equal((await group.stats()).reserved, 0)
    })

    scenario('failed startup stops heartbeat and allows worker reuse', async (group, _, t) => {
        const worker = new Worker(__filename)
        t.after(() => worker.terminate())
        const send = (op, data) => new Promise((resolve, reject) => {
            const onMsg = ({ error, result, code }) => {
                worker.off('message', onMsg)
                if (error) reject(Object.assign(Error(error), { code }))
                else resolve(result)
            }
            worker.on('message', onMsg)
            worker.postMessage({ id: 1, op, data })
        })
        const badInit = group.add(worker)
        await assert.rejects(send('start', { ...badInit, timeZone: 'Invalid/Zone' }), /Unknown time zone/)
        const okInit = group.add(worker)
        assert.equal(await send('start', okInit), 42)
        await send('close')
    })

    scenario('large sender callback error is caught by guest without detaching memory', async (_, agent) => {
        const a = await agent(), b = await agent()
        await a.call('throwingSender', { name: 'boom', recipient: b.id, size: 200_000 })
        assert.equal(await a.sync('try { host__boom(new SharedArrayBuffer(16)); "no" } catch (e) { e.message.length }'), 200_000)
        await a.close()
        await b.close()
    })

    scenario('receiver runs GC to reclaim unreachable SAB before rejecting a second parcel', async (group, agent) => {
        const a = await agent(), b = await agent({ limits: { memoryBytes: 16 * 1024 * 1024 } })
        await a.sender('send', b)
        await a.sync('host__send(new SharedArrayBuffer(7 * 1024 * 1024))')
        await a.sync('host__send(new SharedArrayBuffer(7 * 1024 * 1024))')
        await b.enqueue(a.parcels.shift())
        assert.equal(await b.sync('host__receive().byteLength'), 7 * 1024 * 1024)
        await b.enqueue(a.parcels.shift())
        assert.equal(await b.sync('host__receive().byteLength'), 7 * 1024 * 1024)
        await a.close()
        await b.close()
    }, { pages: 512 })

    scenario('synchronous wait does not prematurely expire a pending waitAsync in the same script', async (_, agent) => {
        const a = await agent()
        const result = await a.eval(`(() => {
            const x = new Int32Array(new SharedArrayBuffer(8))
            const p = Atomics.waitAsync(x, 0, 0, 5).value
            Atomics.wait(x, 1, 0, 50)
            const n = Atomics.notify(x, 0)
            return p.then(v => [n, v])
        })()`)
        assert.deepEqual(result, [1, 'ok'])
        await a.close()
    })

    scenario('cancelling a session rejects a stalled evaluateModule', async (group, _, t) => {
        const worker = new Worker(__filename)
        t.after(() => worker.terminate())
        const init = group.add(worker)
        let markStarted
        const started = new Promise(resolve => { markStarted = resolve })
        const pending = new Promise((resolve, reject) => {
            worker.on('message', msg => {
                if (msg.started) return markStarted()
                if (msg.error) reject(Object.assign(Error(msg.error), { code: msg.code }))
                else resolve(msg.result)
            })
        })
        worker.postMessage({ id: 1, op: 'stalledModule', data: init })
        await started
        await group.cancel(init.parallel.agent)
        await assert.rejects(pending, { code: 'aborted' })
    })

    scenario('TextDecoder decodes SharedArrayBuffer directly and ordinary same-length grow succeeds under quota', async (_, agent) => {
        const a = await agent({ globals: ['encoding', 'structuredClone'] })
        assert.equal(await a.sync('const b = new SharedArrayBuffer(2); new Uint8Array(b).set([65, 66]); new TextDecoder().decode(b)'), 'AB')
        // DataView brand check on null-prototype DataView and spoofed prototype
        assert.equal(await a.sync(`(() => {
            const sab = new SharedArrayBuffer(4);
            new Uint8Array(sab).set([65, 66, 67, 68]);
            const dv = new DataView(sab);
            Object.setPrototypeOf(dv, null);
            const ok = new TextDecoder().decode(dv);
            const fake = Object.create(DataView.prototype);
            Object.defineProperties(fake, { buffer: { get() { return sab } }, byteOffset: { get() { return 0 } }, byteLength: { get() { return 4 } } });
            let threw = false;
            try { new TextDecoder().decode(fake) } catch (e) { threw = e instanceof TypeError }
            return ok === 'ABCD' && threw;
        })()`), true)
        // structuredClone preserves SAB backing with fresh identity, length-tracking, and null/Object.prototype brand checks
        assert.deepEqual(await a.sync(`(() => {
            const sab = new SharedArrayBuffer(4, { maxByteLength: 16 });
            const cSab = structuredClone(sab);
            const cU8 = structuredClone(new Uint8Array(sab));
            const cDv = structuredClone(new DataView(sab));
            sab.grow(8);
            const u8Null = new Uint8Array(sab); Object.setPrototypeOf(u8Null, null);
            const dvNull = new DataView(sab); Object.setPrototypeOf(dvNull, null);
            const sabObj = new SharedArrayBuffer(4); Object.setPrototypeOf(sabObj, Object.prototype);
            return [
                cSab !== sab,
                cU8.length,
                cDv.byteLength,
                structuredClone(u8Null) instanceof Uint8Array,
                structuredClone(dvNull) instanceof DataView,
                structuredClone(sabObj) instanceof SharedArrayBuffer,
            ];
        })()`), [true, 8, 8, true, true, true])
        // RevalidateAtomicAccess throws TypeError on shrink, and SAB ctor validates byteLength <= maxByteLength before OrdinaryCreateFromConstructor (ES2025+)
        assert.deepEqual(await a.sync(`(() => {
            const ab = new ArrayBuffer(16, { maxByteLength: 16 });
            let err1;
            try { Atomics.load(new Int32Array(ab), { valueOf() { ab.resize(4); return 2 } }) } catch (e) { err1 = e.name }
            const log = [];
            const F = new Proxy(function () {}, { get(t, k) { if (k === 'prototype') { log.push('proto'); return SharedArrayBuffer.prototype } return t[k] } });
            try { Reflect.construct(SharedArrayBuffer, [8, { maxByteLength: 4 }], F) } catch (e) { log.push(e.name) }
            return [err1, log];
        })()`), ['TypeError', ['RangeError']])
        await a.close()
        const plain = createSession({ globals: ['encoding', 'structuredClone'], limits: { memoryBytes: 24 * 1024 * 1024 } })
        try {
            assert.equal(plain.evaluateSync('const b = new SharedArrayBuffer(2); new Uint8Array(b).set([65, 66]); new TextDecoder().decode(b)'), 'AB')
            assert.equal(plain.evaluateSync('const s = new SharedArrayBuffer(10 << 20, { maxByteLength: 11 << 20 }); s.grow(s.byteLength); s.byteLength'), 10 << 20)
        } finally {
            plain.close()
        }
    })

    scenario('synchronous Atomics.wait with timeout <= 0 never enqueues or wakes on concurrent notify', async (_, agent) => {
        const a = await agent(), b = await agent()
        await a.sender('send', b)
        await a.sync('globalThis.ia = new Int32Array(new SharedArrayBuffer(8)); host__send(ia.buffer)')
        await b.enqueue(a.parcels.shift())
        await b.sync('globalThis.ia = new Int32Array(host__receive())')
        const [okCount, woke] = await Promise.all([
            a.eval(`(() => { let ok = 0; for (let i = 0; i < 500; i++) if (Atomics.wait(ia, 0, 0, 0) === 'ok') ok++; return ok })()`),
            b.eval(`(() => { let n = 0; for (let i = 0; i < 5000; i++) n += Atomics.notify(ia, 0, 1); return n })()`),
        ])
        assert.deepEqual([okCount, woke], [0, 0])
        await a.close()
        await b.close()
    })
}
