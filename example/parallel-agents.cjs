'use strict'

// Run from the project root after npm run build && npm run build:parallel.
const { Worker, isMainThread, parentPort } = require('node:worker_threads')
const { createSession, ParallelGroup, loadParallelWasm } = require('flat-js-next/embed')

if (isMainThread) {
    const group = new ParallelGroup(loadParallelWasm(), {
        onFailure(error) { console.error(error); process.exitCode = 1 },
    })
    const producer = new Worker(__filename)
    const consumer = new Worker(__filename)
    const source = group.add(producer)
    const target = group.add(consumer)

    producer.once('message', parcel => consumer.postMessage({ init: target, parcel }))
    consumer.once('message', value => {
        console.log('Consumer read', value)
        group.close()
    })
    producer.postMessage({ init: source, recipient: target.parallel.agent })
} else {
    parentPort.once('message', async ({ init, parcel, recipient }) => {
        const session = createSession(init)
        try {
            if (parcel) {
                session.injectSharedReceiver('take', () => parcel)
                const result = await session.evaluate(`
                    const data = new Int32Array(host__take())
                    if (Atomics.load(data, 0) === 0) Atomics.wait(data, 0, 0)
                    data[1]
                `)
                parentPort.postMessage(result)
            } else {
                session.injectSharedSender('send', recipient, token => parentPort.postMessage(token))
                session.evaluateSync(`
                    const data = new Int32Array(new SharedArrayBuffer(8))
                    host__send(data.buffer)
                    data[1] = 42
                    Atomics.store(data, 0, 1)
                    Atomics.notify(data, 0)
                `)
            }
        } finally {
            session.close()
        }
    })
}
