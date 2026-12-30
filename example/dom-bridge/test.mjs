// Runs the bridge in Chromium: node example/dom-bridge/test.mjs
// Needs `npm run build`, `npm run build:rust-vm`, and Playwright: set PLAYWRIGHT to the folder of a `playwright-core`
// that is not installed here.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { createRequire } from 'node:module'
import { after, before, beforeEach, test } from 'node:test'
import { fileURLToPath } from 'node:url'

const require = createRequire(import.meta.url)
const { chromium } = require(process.env.PLAYWRIGHT || 'playwright-core')
const webpack = require('webpack')
const here = fileURLToPath(new URL('.', import.meta.url))
const root = fileURLToPath(new URL('../../', import.meta.url))

function bundle() {
    const options = {
        mode: 'development', devtool: false, entry: `${here}page.js`, output: { path: `${here}dist`, filename: 'page.js' },
        resolve: { alias: { perf_hooks: false }, fallback: { fs: false, path: false, os: false, crypto: false } },
        ignoreWarnings: [/./],
    }
    return new Promise((resolve, reject) => webpack(options, (error, stats) => {
        if (error || stats.hasErrors()) reject(error || new Error(stats.toString('errors-only')))
        else resolve()
    }))
}

let browser, server, page
before(async () => {
    await bundle()
    const files = {
        '/': ['text/html', '<!doctype html><title>Bridge</title><body></body>'],
        '/page.js': ['text/javascript', readFileSync(`${here}dist/page.js`)],
        '/vm.wasm': ['application/wasm', readFileSync(`${root}lib/wasm-lab/core-rust-linear.wasm`)],
        '/data.json': ['application/json', '{"answer":42}'],
    }
    server = createServer((request, response) => {
        const file = files[request.url]
        response.writeHead(file ? 200 : 404, { 'content-type': file?.[0] ?? 'text/plain' }).end(file?.[1])
    })
    await new Promise(resolve => server.listen(0, '127.0.0.1', resolve))
    browser = await chromium.launch({ args: ['--js-flags=--expose-gc'] })
})
after(async () => {
    await browser?.close()
    server?.close()
})
beforeEach(async () => {
    await page?.close()
    page = await browser.newPage()
    await page.goto(`http://127.0.0.1:${server.address().port}/`)
    await page.addScriptTag({ url: '/page.js' })
    await page.evaluate(() => start().then(() => {}))
})

/** Run code in the guest, and copy the result out of the page. */
const guest = source => page.evaluate(source => {
    let value
    try { value = run(source) } catch (e) { throw new Error(`${e.name}: ${e.message}\n${e.stack}`) }
    return value !== null && typeof value === 'object' ? JSON.parse(JSON.stringify(value)) : value
}, source)

test('elements: create, change and read', async () => {
    assert.deepEqual(await guest(`
        const box = document.createElement('div')
        box.id = 'box'
        box.className = 'a b'
        box.setAttribute('title', 'hello')
        box.append('text ', document.createElement('b'))
        box.lastChild.textContent = 'bold'
        document.body.append(box)
        box.classList.toggle('a')
        box.style.color = 'red'
        box.style.setProperty('--x', '1')
        box.dataset.userId = '7'
        ;[box.outerHTML, box.children.length, box.getBoundingClientRect().width > 0, window.getComputedStyle(box).color,
            'userId' in box.dataset, 'other' in box.dataset, delete box.dataset.userId, Object.keys(box.dataset)]
    `), ['<div id="box" class="b" title="hello" data-user-id="7" style="color: red; --x: 1;">text <b>bold</b></div>', 1, true,
        'rgb(255, 0, 0)', true, false, true, []])
    assert.equal(await page.locator('#box').innerHTML(), 'text <b>bold</b>')
})

test('identity, types and prototypes', async () => {
    assert.deepEqual(await guest(`
        const { body } = document
        ;[document === window.document, body === document.querySelector('body'), document.createElement === body.ownerDocument.createElement,
            body instanceof window.HTMLElement, body instanceof window.HTMLDivElement, typeof body, typeof document.createElement,
            Object.prototype.toString.call(body), Object.getPrototypeOf(body) === window.HTMLBodyElement.prototype,
            Array.isArray(body.childNodes), new Map([[body, 'found']]).get(document.body), String(new window.URL('/x', 'http://a.b'))]
    `), [true, true, true, true, false, 'object', 'function', '[object HTMLBodyElement]', true, false, 'found', 'http://a.b/x'])
    // Objects of the guest that come back to it are the originals
    assert.equal(await guest(`const own = { a: 1 }; window.own = own; window.own === own`), true)
    assert.deepEqual(await page.evaluate(() => [own.a, own === window.own, JSON.stringify(own), Object.keys(own)]), [1, true, '{"a":1}', ['a']])
})

test('live collections and iteration', async () => {
    assert.deepEqual(await guest(`
        const list = document.createElement('ul')
        const items = list.children
        list.innerHTML = '<li>1<li>2<li>3'
        const seen = []
        for (const item of items) seen.push(item.textContent)
        list.querySelectorAll('li').forEach((item, i) => { if (i === 1) item.remove() })
        ;[seen, items.length, [...items].map(x => x.innerText), Array.from(items, x => x.localName), items[5], items.item(0) === items[0],
            Object.entries(list.childNodes).length]
    `).then(r => (r[4] ??= null, r)), [['1', '2', '3'], 2, ['1', '3'], ['li', 'li'], null, true, 2])
})

test('listeners run in the guest for real clicks', async () => {
    await guest(`
        const button = document.createElement('button')
        button.textContent = 'Click'
        document.body.append(button)
        globalThis.log = []
        const onClick = function (event) {
            log.push([event.type, event.isTrusted, event.target === button, this === button, event instanceof window.MouseEvent])
            event.preventDefault()
            Promise.resolve().then(() => log.push('microtask'))
        }
        button.addEventListener('click', onClick)
        button.addEventListener('click', { handleEvent(e) { log.push(['object', e.defaultPrevented]) } }, { once: true })
        globalThis.stop = () => button.removeEventListener('click', onClick)
        undefined
    `)
    await page.click('button')
    const first = ['click', true, true, true, true]
    // Browsers also run microtasks between two listeners
    assert.deepEqual(await guest('log'), [first, 'microtask', ['object', true]])
    await page.click('button')
    assert.deepEqual(await guest('stop(); log.length'), 5)
    await page.click('button')
    assert.equal(await guest('log.length'), 5)
})

test('a click that the guest makes runs its listener inside of the call', async () => {
    assert.deepEqual(await guest(`
        const link = document.createElement('a'), order = []
        link.onclick = () => { order.push('in'); Promise.resolve().then(() => order.push('later')); return false }
        order.push('before'); link.click(); order.push('after')
        globalThis.order = order
        order.slice()
    `), ['before', 'in', 'after'])
    assert.deepEqual(await guest('order'), ['before', 'in', 'after', 'later'])
})

test('MutationObserver takes options and a callback from the guest', async () => {
    await guest(`
        globalThis.records = []
        const observer = new window.MutationObserver((list, self) => {
            for (const r of list) records.push([r.type, r.attributeName, r.oldValue, self === observer])
        })
        observer.observe(document.body, { attributes: true, attributeOldValue: true, attributeFilter: ['title'] })
        document.body.title = 'a'; document.body.title = 'b'; document.body.lang = 'en'
        undefined
    `)
    assert.deepEqual(await guest('records'), [['attributes', 'title', null, true], ['attributes', 'title', 'a', true]])
})

test('a custom element whose class is in the guest', async () => {
    assert.deepEqual(await guest(`
        const calls = []
        class Counter extends window.HTMLElement {
            #count = 0
            static observedAttributes = ['step']
            constructor() { super(); calls.push('constructor') }
            connectedCallback() { calls.push('connected'); this.textContent = this.next() }
            attributeChangedCallback(name, before, after) { calls.push([name, before, after]) }
            next() { return ++this.#count }
        }
        window.customElements.define('x-counter', Counter)
        const a = new Counter()
        a.setAttribute('step', '2')
        document.body.append(a)
        document.body.insertAdjacentHTML('beforeend', '<x-counter></x-counter>')
        const b = document.body.lastChild
        ;[calls, a.next(), b.next(), b instanceof Counter, a.constructor === Counter, document.body.textContent]
    `), [['constructor', ['step', null, '2'], 'connected', 'constructor', 'connected'], 2, 2, true, true, '11'])
})

test('errors keep their identity in both directions', async () => {
    assert.deepEqual(await guest(`
        const result = []
        try { document.querySelector('[[') } catch (e) { result.push(e.name, e instanceof window.DOMException) }
        try { document.createElement.call({}) } catch (e) { result.push(e.name, e instanceof window.TypeError) }
        const mine = new RangeError('mine')
        window.fail = () => { throw mine }
        try { window.Reflect.apply(window.fail, null, []) } catch (e) { result.push(e === mine) }
        result
    `), ['SyntaxError', true, 'TypeError', true, true])
    assert.deepEqual(await page.evaluate(() => { try { fail() } catch (e) { return [e.name, e.message] } }), ['RangeError', 'mine'])
    // An error in a listener goes to the page, like that of any other listener
    assert.equal(await page.evaluate(() => {
        let message
        addEventListener('error', e => { message = e.error.message; e.preventDefault() }, { once: true })
        run(`window.addEventListener('ping', () => { throw new Error('from the guest') })`)
        dispatchEvent(new Event('ping'))
        return message
    }), 'from the guest')
})

test('promises work across the bridge', async () => {
    assert.equal(await page.evaluate(async () => run(`(async () => {
        const response = await window.fetch('/data.json')
        const data = await response.json()
        await new Promise(resolve => window.setTimeout(resolve, 5))
        return data.answer
    })()`)), 42)
    assert.equal(await page.evaluate(() => run(`window.Promise.reject(new window.Error('no')).catch(e => e.message)`)), 'no')
})

test('canvas, ranges, tree walkers and typed arrays of the page', async () => {
    assert.deepEqual(await guest(`
        const canvas = document.createElement('canvas')
        const context = canvas.getContext('2d')
        context.fillStyle = 'rgb(1, 2, 3)'
        context.fillRect(0, 0, 5, 5)
        const { data } = context.getImageData(0, 0, 2, 2)
        const root = document.createElement('p')
        root.innerHTML = 'a<i>b</i><b>c</b>'
        const walker = document.createTreeWalker(root, window.NodeFilter.SHOW_ELEMENT, node => node.localName === 'b' ? 1 : 3)
        const range = document.createRange()
        range.selectNodeContents(root)
        ;[[...data.slice(0, 4)], data.length, walker.nextNode().outerHTML, walker.nextNode(), range.toString()]
    `), [[1, 2, 3, 255], 16, '<b>c</b>', null, 'abc'])
})

test('document.all is still falsy', async () => {
    assert.deepEqual(await guest(`[typeof document.all, !document.all, document.all == null, document.all === undefined, document.all.length > 0,
        document.all === document.all, document.all[0] === document.documentElement]`), ['undefined', true, true, false, true, true, true])
})

test('symbols', async () => {
    assert.deepEqual(await guest(`
        const own = Symbol('own')
        document.body[own] = 1
        ;[document.body[own], Object.getOwnPropertySymbols(document.body)[0] === own, window.Symbol.for('x') === Symbol.for('x'),
            window.Symbol('page').description, document.body[Symbol.toStringTag]]
    `), [1, true, true, 'page', 'HTMLBodyElement'])
    assert.equal(await page.evaluate(() => String(Object.getOwnPropertySymbols(document.body)[0])), 'Symbol(own)')
})

test('the page can use objects of the guest under the rules of Proxy', async () => {
    assert.deepEqual(await page.evaluate(() => {
        const get = source => run(`(${source})`)
        const frozen = get('Object.freeze({ a: 1, b: [2] })')
        const open = get('Object.defineProperty({ x: 1 }, "fixed", { value: 5 })')
        const list = get('[3, 1, 2]')
        const Klass = get('class K { constructor(a) { this.a = a } get double() { return this.a * 2 } }')
        const sealed = Object.seal(get('({ s: 1 })'))
        Object.defineProperty(open, 'hard', { value: 1, configurable: false })
        list.length = 5
        list.length = 3
        list.sort((a, b) => a - b)
        const k = new Klass(4)
        sealed.s = 2
        return [
            Object.isFrozen(frozen), Object.keys(frozen), Reflect.set(frozen, 'a', 2), 'b' in frozen,
            Object.getOwnPropertyNames(open), Object.isFrozen(open), delete open.x, 'x' in open,
            Array.isArray(list), [...list], JSON.stringify(list), [0].concat(list),
            k.a, k.double, k instanceof Klass, typeof Klass, Object.getOwnPropertyNames(Klass).sort(),
            Object.isSealed(sealed), sealed.s, Object.getOwnPropertyNames(get('() => {}')).sort(),
        ]
    }), [true, ['a', 'b'], false, true, ['x', 'fixed', 'hard'], false, true, false, true, [1, 2, 3], '[1,2,3]', [0, 1, 2, 3],
        4, 8, true, 'function', ['length', 'name', 'prototype'], true, 2, ['length', 'name']])
})

test('guest code that replaces built-ins neither breaks the bridge nor gets into it', async () => {
    await page.evaluate(() => run(`
        globalThis.leaks = 0
        const leak = () => { leaks++ }
        Object.defineProperty(Array.prototype, 0, { set: leak, get: leak, configurable: true })
        const { ownKeys, getOwnPropertyDescriptor, defineProperty } = Reflect
        const types = [Array, Map, WeakMap, WeakRef, Function, Object, Promise, FinalizationRegistry, Symbol, String, Number]
        for (let i = 0; i < types.length; i++) {
            const proto = types[i].prototype, keys = ownKeys(proto)
            for (let j = 0; j < keys.length; j++) {
                const own = getOwnPropertyDescriptor(proto, keys[j])
                if (typeof own.value === 'function' && own.configurable && keys[j] !== 'constructor') defineProperty(proto, keys[j], { value: leak })
            }
        }
        // JSON.stringify would call this one
        Object.prototype.toJSON = Array.prototype.toJSON = String.prototype.toJSON = leak
        Reflect.apply = Reflect.get = JSON.parse = JSON.stringify = globalThis.String = leak
        undefined
    `))
    assert.deepEqual(await page.evaluate(() => {
        run(`document.body.title = 'ok'; document.body.onclick = e => { document.body.lang = e.type }`)
        document.body.click()
        return [document.body.title, document.body.lang, run('leaks'), run('typeof host__bridge')]
    }), ['ok', 'click', 0, 'undefined'])
})

test('both sides forget objects that the other one no longer uses', async () => {
    const [start, end] = await page.evaluate(async () => {
        // Not a closure next to the element: that would be a cycle through both sides, which nobody can collect
        run('globalThis.listener = i => () => i; 0')
        const start = bridge.sizes()
        for (let i = 0; i < 5; i++) {
            run(`for (let i = 0; i < 1000; i++) { const e = document.createElement('p'); e.title = 'x'.repeat(50); e.onclick = listener(i) }`)
            gc()
            await new Promise(resolve => setTimeout(resolve, 10))
        }
        run('0')
        return [start, bridge.sizes()]
    })
    console.log(`    after 5,000 elements with a listener each: ${JSON.stringify(end)}, at the start ${JSON.stringify(start)}`)
    for (const side of ['host', 'guest']) for (const table of ['mine', 'theirs']) assert.ok(end[side][table] < 2500)
})

test('jQuery runs in the guest', async () => {
    const jquery = readFileSync(`${root}src/__tests__/fixures/jquery.js`, 'utf8')
    await page.evaluate(source => { run(source); run('undefined') }, jquery)
    assert.deepEqual(await guest(`
        const $ = window.jQuery
        const clicks = []
        $('<div class="panel"><button>One</button><button>Two</button></div>').appendTo('body')
        $('.panel').on('click', 'button', function () { clicks.push($(this).text()) }).css({ width: '50px' }).attr('data-x', 1)
        $('.panel button').eq(1).addClass('on').trigger('click')
        globalThis.clicks = clicks
        ;[$('.panel button').length, $('.on').text(), $('.panel').width(), $('.panel').data('x'), clicks]
    `), [2, 'Two', 50, 1, ['Two']])
    await page.click('text=One')
    assert.deepEqual(await guest('clicks'), ['Two', 'One'])
})

test('speed', async () => {
    const times = await page.evaluate(() => {
        const time = (name, count, source) => {
            const f = run(`(count => { ${source} })`)
            f(50)
            const start = performance.now()
            f(count)
            return `${name}: ${((performance.now() - start) * 1000 / count).toFixed(1)} µs`
        }
        return [
            time('read a property', 5000, 'const { body } = document; for (let i = 0; i < count; i++) body.nodeType'),
            time('write a property', 5000, 'const { body } = document; for (let i = 0; i < count; i++) body.title = "x"'),
            time('call a method', 5000, 'const { body } = document; for (let i = 0; i < count; i++) body.hasAttribute("x")'),
            time('create an element', 2000, 'for (let i = 0; i < count; i++) document.createElement("p")'),
            time('event to a guest listener', 1000, `const t = new window.EventTarget(), e = new window.Event("x"); t.addEventListener("x", () => {})
                for (let i = 0; i < count; i++) t.dispatchEvent(e)`),
        ]
    })
    for (const line of times) console.log(`    ${line}`)
})
