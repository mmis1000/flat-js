# DOM bridge

A prototype that gives scripts in the [Rust VM](../../README.md#embedding-and-sandboxing) the real objects of a page, so that this runs in a session as it does on the page:

```js
const button = document.createElement('button')
button.addEventListener('click', event => { event.target.textContent = 'Clicked' })
document.body.append(button)
```

It is not part of the package. It uses only the public embedding API: one sync host function, `evaluateSync` from inside of it, and `__host__.createUncheckedProxy`.

```js
const session = createSession({ wasm })
const { guest } = createBridge(session, { compiler }) // guest is the globalThis of the session
guest.document = document
guest.eval('document.title') // returns live objects, and throws the original errors
```

**It gives no protection.** Who has `document` can reach the `window`, and with it `Function` and `fetch` of the page. For untrusted code, filter in `perform` of `endpoint.js`, which sees every operation.

## How it works

`endpoint.js` is one end of the bridge, and both sides run it. An object that crosses becomes a number, and the other side makes a proxy for it whose traps send each operation back. So the page can use objects of the guest too: listeners, option objects, classes for `customElements.define`. The same object always gives the same proxy, and a proxy that goes back arrives as the original.

- The guest uses unchecked proxies. The page has to use normal ones, whose results are checked against the target, so the target there follows the real object where a check needs it.
- Each side holds the proxies weakly. When one is collected, the other side is told how often it was sent, and forgets the object once every one of these is accounted for.
- Guest code can replace built-ins, so `endpoint.js` keeps the ones it uses.

## Limits

- Each operation is a call of its own, about 20 µs for a property and 50 µs for a method on the machine where it was written. Loops over many nodes are slow.
- Built-ins that look inside of an object do not accept a proxy, as with any membrane. A `Uint8Array`, `Date` or `Map` of the guest does not work as an argument of a DOM method, and the other way round. Create it with `window.Uint8Array` and the like instead.
- `TypeError` of the page is not that of the guest, as between two frames. Compare with `window.TypeError`.
- Promise jobs of the guest wait until the outermost guest code is done, also when a listener runs inside of `element.click()`.
- Cycles through both sides are never collected. A listener that can see its own element is enough, and functions keep all variables around them, not only those they use.
- Calls between the two sides can nest 64 deep.
- An error of the page that nothing catches in `session.evaluateSync` is hard to read. `guest.eval` throws the original.
- The session must not be in the middle of an `evaluate` when an event arrives, so use `evaluateSync` or `guest.eval`.

## Test

`npm run build && npm run build:rust-vm`, then `node example/dom-bridge/test.mjs`. It needs `playwright-core`, which is not a dependency here. Set `PLAYWRIGHT` to a folder that has it.
