/** The host's side of the bridge, on top of `flat-js-next/embed`. */
const createEndpoint = require('./endpoint')

/**
 * Connect a session with objects of the host. Call it before untrusted code runs.
 *
 * Returns the `globalThis` of the guest as `guest`, so `bridge.guest.document = document` gives the guest the real
 * document. The guest can then reach everything that is reachable from it, also the page's `Function`.
 *
 * @param session a session of `flat-js-next/embed`
 * @param options.compiler the `compiler` of `flat-js-next/embed`
 * @param options.onHostCall gets the calls of your own host functions
 */
module.exports = function createBridge(session, { compiler, onHostCall }) {
    // This runs for every call from the host to the guest, so compile it once
    const code = compiler.script('__host__.bridge.receive(__args__[0])', 'bridge')
    const local = createEndpoint({ __proto__: null }, message => session.evaluateSync(code, { privileged: true, args: [message] }))

    session.injectHostFunction('bridge')
    session.onHostCall(call => {
        if (call.name !== 'bridge') return onHostCall?.(call)
        session.resolveHostCall(call.callId, local.receive(call.args[0]))
    })
    session.evaluateSync(`(() => {
        const send = globalThis.host__bridge
        delete globalThis.host__bridge
        __host__.bridge = (${createEndpoint})(globalThis, send, __host__.createUncheckedProxy, __host__.markHTMLDDA)
    })()`, { privileged: true, name: 'bridge' })

    return {
        guest: local.remoteRoot,
        sizes: () => ({ host: local.sizes(), guest: session.evaluateSync('__host__.bridge.sizes()', { privileged: true }) }),
    }
}
