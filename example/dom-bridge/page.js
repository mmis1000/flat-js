/** What the test page loads: a session whose guest has the page's `window` and `document`. */
const { createSession, compiler } = require('../../lib/embed')
const createBridge = require('./bridge')

window.start = async (options = {}) => {
    const wasm = await (window.wasm ??= WebAssembly.compileStreaming(fetch('/vm.wasm')))
    const errors = []
    const session = createSession({ wasm, globals: ['console', 'queueMicrotask'], onUnhandledError: e => errors.push(String(e)), ...options })
    const bridge = createBridge(session, { compiler })
    const { guest } = bridge
    guest.window = window
    guest.document = document
    // `eval` through the bridge returns live objects, and throws the original errors
    return Object.assign(window, { session, bridge, guest, errors, run: source => guest.eval(source) })
}
