'use strict'

// Test262's agent host in dedicated Node workers. A fresh arena per case keeps
// even a failed test (or a child terminated mid-operation) isolated.
const { Worker, MessageChannel, receiveMessageOnPort, threadId } = require('node:worker_threads')
const { performance } = require('node:perf_hooks')

function attach({ module, agent, arena }, closing) {
    const pages = WebAssembly.Module.customSections(module, 'flat-js-pages')[0]
    const memory = new WebAssembly.Memory({ initial: new DataView(pages).getUint32(0, true) })
    if (!agent) {
        const shared = new WebAssembly.Memory({ initial: 256, maximum: 256, shared: true })
        arena = { shared, id: threadId, reports: new Int32Array(new SharedArrayBuffer(4)) }
    }
    const exp = new WebAssembly.Instance(module, { env: { memory, shared: arena.shared } }).exports
    if (!agent && exp.vm_arena_init(arena.id) !== 1) throw Error('Arena initialization failed')
    if (exp.vm_arena_attach(arena.id, agent || 1) !== 1) throw Error('Agent attachment failed')
    return { exp, arena, closing }
}

// Both sides can be inside a synchronous guest operation. Use a MessagePort
// for payloads and a sequence number per direction to avoid lost wakeups.
function send(peer, message) {
    peer.port.postMessage(message)
    const index = 1 - peer.read
    Atomics.add(peer.signal, index, 1)
    Atomics.notify(peer.signal, index)
}

function receive(peer, block) {
    for (;;) {
        const version = Atomics.load(peer.signal, peer.read)
        const packet = receiveMessageOnPort(peer.port)
        if (packet?.message.error) throw Error(packet.message.error)
        if (packet || !block) return packet?.message
        Atomics.wait(peer.signal, peer.read, version)
    }
}

function runAgent(data, runOne) {
    try {
        const result = runOne({ contents: data.source, attrs: { flags: {} } })
        if (!result.ok) send(data.parent, { error: result.error })
    } catch (error) {
        send(data.parent, { error: String(error) })
    } finally {
        data.parent.port.close()
    }
}

function createCluster({ exp, arena, closing }, h, text, reply, data) {
    const children = []
    // A later agent's port may drain first. Keep report order independent of
    // port enumeration, including when broadcasts and reports interleave.
    const reports = new Map()
    let nextReport = 0
    const words = new Int32Array(arena.shared.buffer)
    const sleeper = new Int32Array(new SharedArrayBuffer(4))
    let broadcastValue
    let leaving = false

    function awaitSignal(peer, name) {
        for (;;) {
            const packet = receive(peer, true)
            if (packet[name]) return
            if (packet.report === undefined) throw Error('Unexpected message from agent')
            reports.set(packet.order, packet.report)
        }
    }
    function collect() {
        for (const child of children) {
            for (let packet; (packet = receive(child, false));) {
                if (packet.report !== undefined) reports.set(packet.order, packet.report)
                if (packet.leaving) child.leaving = true
            }
        }
    }
    function start(source) {
        if (data.parent) throw Error('Only the main Test262 agent can start another agent')
        const agent = children.length + 2
        const { port1, port2 } = new MessageChannel()
        const signal = new Int32Array(new SharedArrayBuffer(8))
        const worker = new Worker(require.resolve('./test262-rust.cjs'), {
            workerData: { compare: data.compare, compiler: data.compiler, module: data.module, arena, agent, source, parent: { port: port2, signal, read: 1 } },
            transferList: [port2],
        })
        const child = { agent, worker, port: port1, signal, read: 0 }
        children.push(child)
        awaitSignal(child, 'ready')
    }
    function broadcast() {
        collect()
        const recipients = children.filter(child => !child.leaving)
        const value = text(h, 2)
        for (const child of recipients) {
            const parcel = exp.vm_send_shared(h, 1, child.agent)
            if (parcel <= 0) throw Error('Cannot export shared buffer')
            send(child, { parcel, value })
        }
        for (const child of recipients) awaitSignal(child, 'received')
    }
    function call() {
        const op = Number(exp.vm_host_call_arg_bits(h, 0) & 0xffff_ffffn)
        switch (op) {
            case 0: start(text(h, 1)); break
            case 1: broadcast(); break
            case 2: {
                const packet = receive(data.parent, true)
                broadcastValue = packet.value
                if (exp.vm_host_return_shared(h, packet.parcel) !== 0) throw Error('Cannot import shared buffer')
                send(data.parent, { received: true })
                return
            }
            case 3: send(data.parent, { report: text(h, 1), order: Atomics.add(arena.reports, 0, 1) }); break
            case 4: {
                collect()
                const report = reports.get(nextReport)
                if (report === undefined) return exp.vm_host_return_bits(h, 0xfff8_0002_0000_0000n)
                reports.delete(nextReport++)
                return reply(h, report)
            }
            case 5: Atomics.wait(sleeper, 0, 0, Number(text(h, 1))); break
            case 6: return exp.vm_host_return_f64(h, performance.now())
            case 7: return reply(h, broadcastValue)
            case 8:
                leaving = true
                send(data.parent, { leaving: true })
                break
            default: throw Error('Unknown Test262 agent operation')
        }
        reply(h)
    }
    return {
        call,
        ready() { if (data.parent) send(data.parent, { ready: true }) },
        readClock: () => exp.vm_host_call_argc(h) === 1 ? performance.now() : Date.now(),
        runOthers(reason) {
            collect()
            if (reason === 'tick') {
                exp.vm_expire_waits(h, performance.now())
                return false
            }
            if (!reason || leaving) return false
            const sync = reason === 'wait'
            if (sync) {
                exp.vm_expire_sync_wait(performance.now())
            } else {
                exp.vm_expire_waits(h, performance.now())
                if (exp.vm_has_ended_waits(h)) return true
            }
            const address = sync ? exp.vm_sync_address() : exp.vm_wait_address(h, 0)
            if (address < 0) return !!exp.vm_has_ended_waits(h)
            // A synchronous wait suspends this agent even if another promise
            // resolves. When draining, any one of several waits may settle.
            let timeout = (sync ? exp.vm_sync_deadline() : exp.vm_wait_deadline(h)) - performance.now()
            if (!sync && exp.vm_wait_address(h, 1) >= 0) timeout = Math.min(1, timeout)
            Atomics.wait(words, address / 4, 1, timeout)
            if (sync) exp.vm_expire_sync_wait(performance.now())
            else exp.vm_expire_waits(h, performance.now())
            return true
        },
        dispose() {
            let childError
            try { collect() } catch (err) { childError = err }
            for (const child of children) {
                child.port.close()
                closing.push(child.worker.terminate())
            }
            if (childError) throw childError
        },
    }
}

module.exports = { attach, runAgent, createCluster }
