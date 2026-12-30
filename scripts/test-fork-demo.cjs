'use strict'

// Exercise the production webpack output at a repository subpath, including
// GitHub Pages-style responses without server-provided isolation headers.
const { chromium } = require(process.env.PLAYWRIGHT_CORE || 'playwright-core')
const { createServer } = require('node:http')
const { once } = require('node:events')
const { readFile } = require('node:fs/promises')
const assert = require('node:assert/strict')
const path = require('node:path')
const root = path.resolve(__dirname, '../dist-web')
const types = {
    '.js': 'text/javascript',
    '.css': 'text/css',
    '.html': 'text/html',
    '.wasm': 'application/wasm',
    '.ttf': 'font/ttf',
}

async function check(browser, url, fallback, scoped = false) {
    const context = await browser.newContext({
        serviceWorkers: fallback ? 'block' : 'allow',
        viewport: { width: 1440, height: 900 },
    })
    if (fallback) await context.addInitScript(() => Object.defineProperty(navigator, 'serviceWorker', { value: undefined }))
    const page = await context.newPage()
    page.setDefaultTimeout(15000)
    const errors = []
    const isolatedWorkers = new Set()
    if (scoped)
        page.on('response', response => {
            const path = new URL(response.url()).pathname
            if (response.fromServiceWorker() && response.headers()['cross-origin-embedder-policy'] === 'require-corp') {
                if (path.endsWith('/fork-demo-monaco.js')) isolatedWorkers.add('editor')
                if (path.includes('/fork-demo-pane.')) isolatedWorkers.add('vm')
            }
        })
    page.on('requestfailed', req => console.log('request failed', req.url(), req.failure()?.errorText))
    page.on('pageerror', error => errors.push(error.message))
    page.on('console', msg => {
        if (msg.type() === 'error') console.log('console', msg.text().slice(0, 200))
    })
    const panes = page.locator('.vm-pane')
    const button = (name, parent = page) => parent.getByRole('button', { name, exact: true })
    const preset = name => page.locator('.snippet-select').selectOption(name)
    const saved = () => page.locator('.fork-toolbar[data-save="saved"]').waitFor()
    const reload = async () => {
        await saved()
        await page.reload({ waitUntil: 'domcontentloaded' })
        await saved()
        assert.equal(await page.locator('.save-problem').count(), 0)
        assert.equal(await page.locator('.restore-problem').count(), 0)
    }
    const edit = async source => {
        await preset('basic-fork')
        await page.locator('.monaco-editor .view-lines').first().click()
        await page.keyboard.press('Control+a')
        await page.keyboard.insertText(source)
    }
    try {
        await page.goto(url, { waitUntil: 'domcontentloaded' })
        await page.getByText(fallback ? 'Private copies' : 'Shared workers', { exact: true }).waitFor()
        assert.equal(await page.evaluate(() => crossOriginIsolated), !fallback)
        if (!fallback) {
            await page.setViewportSize({ width: 1280, height: 720 })
            await preset('basic-fork')
            await preset('shared-fork')
            const parent = panes.first()
            const child = panes.nth(1)
            const input = parent.locator('.question-input')
            const message = 'Hello from the parent — 你好 👋 "quoted"'
            await button('Run').click()
            await child.getByText('Waiting on Atomics', { exact: true }).waitFor()
            await input.fill('x'.repeat(1025))
            await button('Submit', parent).click()
            await parent
                .locator('.question-prompt')
                .getByText(/Message too long/)
                .waitFor()
            await input.fill(message)
            if (!scoped) {
                await saved()
                const other = await context.newPage()
                try {
                    await other.goto(url)
                    await other.locator('.state-idle').waitFor()
                    await other.locator('.snippet-select').selectOption('basic-fork')
                    await other.locator('.fork-toolbar[data-save="saved"]').waitFor()
                } finally {
                    await other.close()
                }
            }
            for (let attempt = 0; attempt < 2; attempt++) {
                await reload()
                assert.equal(await input.inputValue(), message)
                assert.equal(await input.evaluate(el => el.selectionStart), message.length)
                assert.match(await parent.locator('.question-prompt').innerText(), /Message too long/)
                assert.equal(await child.locator('.status-blocked').count(), 1)
                assert.equal(await panes.count(), 2)
            }
            assert.equal(await child.locator('.status-blocked').count(), 1)
            assert.doesNotMatch(await child.locator('pre.result').innerText(), /Child received/)
            await button('Submit', parent).click()
            await page.locator('.state-done').nth(1).waitFor()
            const sent = await parent.locator('pre.result').innerText()
            assert(sent.includes('Parent sent “' + message + '”'))
            assert(sent.includes('Parent got a delivery receipt.'))
            const received = await child.locator('pre.result').innerText()
            assert(received.includes('Your message woke the child.'))
            assert(received.includes('Child received “' + message + '”'))
            assert.equal(sent.match(/delivery receipt/g).length, 1)
            assert.equal(received.match(/Child is waiting/g).length, 1)
            assert.equal(received.match(/Child received/g).length, 1)
            assert.doesNotMatch(received, /delivery receipt/)
            assert.equal(await child.locator('.question-input').count(), 0)
            assert(await child.locator('.result-pane').evaluate(el => el.scrollTop + el.clientHeight >= el.scrollHeight - 1))
            await reload()
            assert.deepEqual(await page.locator('pre.result').allInnerTexts(), [sent, received])
            await button('Reset').click()
            await reload()
            assert.equal(await panes.count(), 1)
            assert.equal(await page.locator('.state-idle').count(), 1)
            assert.equal(await page.locator('pre.result').textContent(), '')

            // Hold the child before its wait. The published length survives an early notify,
            // even when the user submits an empty string.
            await page.setViewportSize({ width: 1440, height: 900 })
            await preset('basic-fork')
            await preset('shared-fork')
            await page
                .locator('.view-line')
                .filter({ hasText: 'Atomics.wait(' })
                .click({ position: { x: 40, y: 8 } })
            await page.locator('.line-numbers.active-line-number').click()
            await page.locator('.breakpoint-glyph').first().waitFor()
            await button('Run').click()
            await button('Resume', child).waitFor()
            await reload()
            await child.locator('.breakpoint-glyph').first().waitFor()
            await button('Submit', parent).click()
            await parent.locator('pre.result').filter({ hasText: 'Parent sent “”' }).waitFor()
            await button('Resume', child).click()
            await page.locator('.state-done').nth(1).waitFor()
            assert.match(await child.locator('pre.result').innerText(), /Your message was already waiting\.\s+Child received “”/)
            assert((await parent.locator('pre.result').innerText()).includes('Parent got a delivery receipt.'))

            // Cloning a prompt creates two possible senders. The first submission owns the slot.
            await preset('basic-fork')
            await preset('shared-fork')
            await button('Run').click()
            await child.getByText('Waiting on Atomics', { exact: true }).waitFor()
            await button('Fork here', parent).click()
            const clone = panes.nth(1)
            const receiver = panes.nth(2)
            const full = '🌕'.repeat(512)
            await clone.locator('.question-input').fill(full)
            await reload()
            assert.equal(await clone.locator('.question-input').inputValue(), full)
            assert.equal(await parent.locator('.question-input').inputValue(), '')
            assert.match(await clone.locator('.pane-title').first().innerText(), /PID #3\s+from #1/)
            await button('Submit', clone).click()
            await receiver.locator('.status-done').waitFor()
            await reload()
            await input.fill('second message')
            await button('Submit', parent).click()
            await parent.locator('pre.result').filter({ hasText: 'Another pane already sent' }).waitFor()
            const delivered = await receiver.locator('pre.result').textContent()
            assert(delivered.includes('Child received “' + full + '”'))
            assert.doesNotMatch(delivered, /second message/)

            // A same-sized allocation must leave the child's inherited extent intact
            // after the parent has released all its pins.
            await edit(`const inherited = new Int32Array(new SharedArrayBuffer(4))
let privateValue = 10
if (fork() === 0) {
    privateValue += 2
    Atomics.add(inherited, 0, 1)
    debugger
    const fresh = new Int32Array(new SharedArrayBuffer(4))
    fresh[0] = 100
    console.log(privateValue, Atomics.add(inherited, 0, 1) + 1, fresh[0])
} else {
    privateValue++
    Atomics.add(inherited, 0, 1)
    console.log(privateValue)
}`)
            const workers = []
            const track = worker => {
                if (worker.url().includes('/fork-demo-pane.')) workers.push(worker)
            }
            page.on('worker', track)
            await button('Run').click()
            await button('Resume', child).waitFor()
            await parent.locator('.status-done').waitFor()
            assert.equal((await parent.locator('pre.result').innerText()).trim(), '11')
            page.off('worker', track)
            assert.equal(workers.length, 2)
            const closed = workers[0].waitForEvent('close')
            await button('Close', parent).click()
            await closed
            await reload()
            assert.match(await panes.first().locator('.pane-title').first().innerText(), /PID #2\s+from #1/)
            await button('Resume').click()
            await page.locator('.state-done').waitFor()
            assert.equal((await panes.first().locator('pre.result').innerText()).trim(), '12 3 100')
            if (scoped) {
                assert.deepEqual(isolatedWorkers, new Set(['editor', 'vm']))
                await verifyScope(page, url)
            } else {
                // Both wait clocks should exclude time away, and retain the time already spent waiting.
                await edit(`const a = new Int32Array(new SharedArrayBuffer(4))
if (fork() === 0) console.log("sync", Atomics.wait(a, 0, 0, 4000))
else Atomics.waitAsync(a, 0, 0, 4000).value.then(v => console.log("async", v))`)
                await button('Run').click()
                await page.locator('.state-blocked').nth(1).waitFor()
                await saved()
                await page.waitForTimeout(1800)
                await page.goto(new URL('other.html', url).href)
                await page.waitForTimeout(2500)
                await page.goto(url, { waitUntil: 'domcontentloaded' })
                await page.locator('.state-blocked').nth(1).waitFor()
                const start = Date.now()
                await page.locator('.state-done').nth(1).waitFor()
                const elapsed = Date.now() - start
                assert(elapsed > 800 && elapsed < 3300, 'Remaining wait time was ' + elapsed + ' ms')
                assert.deepEqual(await page.locator('pre.result').allTextContents(), ['async timed-out\n', 'sync timed-out\n'])
            }
        } else assert.equal(await page.locator('option[value=shared-fork]').count(), 0)

        await preset('basic-fork')
        await button('Run and pause').click()
        const pc = await page.locator('.frame-pc').first().innerText()
        await reload()
        assert.equal(await page.locator('.frame-pc').first().innerText(), pc)
        await button('Step').click()
        await page.waitForFunction(
            pc =>
                document.querySelector('.question-input') ||
                (document.querySelector('.state-paused .frame-pc')?.innerText ?? pc) !== pc,
            pc
        )
        if (await button('Resume').isVisible()) await button('Resume').click()
        await page.locator('.question-input').waitFor()
        await page.locator('.question-input').fill('Ada')
        await reload()
        assert.equal(await page.locator('.question-input').inputValue(), 'Ada')
        await button('Fork here').click()
        await page.locator('.question-input').nth(1).waitFor()
        await reload()
        assert.equal(await page.locator('.question-input').first().inputValue(), 'Ada')
        await button('Submit', panes.first()).click()
        await page.getByText(/hi Ada, spawned child/).waitFor()
        await page.getByText(/hi Ada, I'm the clone/).waitFor()
        await preset('fork-loop')
        await button('Run').click()
        await page.locator('.state-paused').nth(3).waitFor()
        const paths = await page.locator('pre.result').allTextContents()
        await reload()
        assert.deepEqual(await page.locator('pre.result').allTextContents(), paths)
        assert.equal(await page.locator('.state-paused').count(), 4)
        assert.equal(new Set(paths).size, 4)
        assert(paths.every(p => p.includes('timeline: root')))

        await edit('debugger; let x=1; debugger; console.log("continued",x)')
        await button('Run and pause').click()
        const firstStop = await page.locator('.frame-pc').first().innerText()
        await reload()
        assert.equal(await page.locator('.frame-pc').first().innerText(), firstStop)
        await button('Resume').click()
        await page.waitForFunction(pc => (document.querySelector('.state-paused .frame-pc')?.innerText ?? pc) !== pc, firstStop)
        await reload()
        await button('Resume').click()
        await page.locator('.state-done').waitFor()
        assert.match(await page.locator('pre.result').innerText(), /continued 1/)

        await edit('console.log("stopped"); debugger; console.log("moving"); while (true) {}')
        await reload()
        await button('Run').click()
        await button('Resume').waitFor()
        await button('Hide debug').click()
        await saved()
        await button('Resume').click()
        await page.locator('pre.result').filter({ hasText: 'moving' }).waitFor()
        await page.reload({ waitUntil: 'domcontentloaded' })
        await button('Resume').waitFor()
        await button('Show debug').waitFor()
        assert.equal(await page.locator('pre.result').textContent(), 'stopped\n')
        await saved()
        await incompatibleImage(page)
        await page.reload({ waitUntil: 'domcontentloaded' })
        await page.locator('.restore-problem').waitFor()
        assert.equal(await page.locator('pre.result').textContent(), 'stopped\n')
        await page.locator('.view-line').filter({ hasText: 'moving' }).first().waitFor()
        await button('Reset').click()
        await reload()
        await button('Run').waitFor()

        if (!fallback) {
            await edit(
                'try { while (fork()) {} } catch (e) { Promise.resolve().then(()=>fork()).catch(e=>console.log("caught",e.message)) }'
            )
            await button('Run').click()
            await page.locator('.state-done').nth(7).waitFor()
            assert.match(await panes.first().locator('pre.result').innerText(), /caught Fork limit reached/)
            assert.equal(await panes.count(), 8)
        }
        assert.deepEqual(errors, [])
        console.log(fallback ? 'Private copies' : 'Isolated workers', 'passed fork demo')
    } catch (error) {
        console.error(errors, (await page.locator('body').innerText()).slice(-1300))
        throw error
    } finally {
        await context.close()
    }
}

async function incompatibleImage(page) {
    await page.evaluate(async () => {
        const db = await new Promise((resolve, reject) => {
            const req = indexedDB.open('flat-js-rust-fork')
            req.onsuccess = () => resolve(req.result)
            req.onerror = () => reject(req.error)
        })
        const tab = sessionStorage.getItem('flat-js-rust-fork-tab')
        const tx = db.transaction('images', 'readwrite')
        const store = tx.objectStore('images')
        const req = store.get(tab)
        req.onsuccess = () => {
            const image = req.result
            if (image.group) image.group.build = 'different-build'
            else image.private.get(1).bytes[0] ^= 1
            store.put(image, tab)
        }
        await new Promise((resolve, reject) => {
            tx.oncomplete = resolve
            tx.onabort = () => reject(tx.error)
        })
        db.close()
    })
}

async function verifyScope(page, url) {
    const scope = new URL('fork-demo', url).href
    await page.waitForFunction(async expected => {
        const registrations = await navigator.serviceWorker.getRegistrations()
        return (
            registrations.length === 1 &&
            registrations[0].scope === expected &&
            registrations[0].active &&
            registrations[0].active === navigator.serviceWorker.controller
        )
    }, scope)
    assert(await page.evaluate(() => crossOriginIsolated && typeof SharedArrayBuffer === 'function'))
}

async function checkMigration(browser, url, useLegacyScript) {
    const page = await browser.newPage()
    page.setDefaultTimeout(15000)
    const sibling = new URL('other.html', url).href
    try {
        // Simulate a browser with the old registration at the repository root.
        useLegacyScript(true)
        await page.goto(sibling)
        await page.evaluate(async () => {
            await navigator.serviceWorker.register('./fork-isolation.js')
            await navigator.serviceWorker.ready
        })
        useLegacyScript(false)
        await page.goto(url, { waitUntil: 'domcontentloaded' })
        await page.getByText('Shared workers', { exact: true }).waitFor()
        await verifyScope(page, url)
        const response = await page.goto(url + '.html?revisit', { waitUntil: 'domcontentloaded' })
        assert(response.fromServiceWorker())
        assert.equal(response.headers()['cross-origin-opener-policy'], 'same-origin')
        assert.equal(response.headers()['cross-origin-embedder-policy'], 'require-corp')
        await verifyScope(page, url)
        await page.goto(sibling)
        assert(await page.evaluate(() => !crossOriginIsolated && !navigator.serviceWorker.controller))
        console.log('Scoped service worker passed migration, both URLs and sibling page checks')
    } finally {
        useLegacyScript(false)
        await page.context().close()
    }
}

async function unavailableModule(browser, url) {
    const page = await browser.newPage()
    try {
        await page.addInitScript(() => {
            WebAssembly.compileStreaming = async source => {
                await source
                throw new WebAssembly.CompileError('Multiple memories unsupported')
            }
        })
        await page.goto(url)
        await page.getByText('Shared workers', { exact: true }).waitFor()
        await page.getByRole('button', { name: 'Run', exact: true }).click()
        await page.getByText('Private copies', { exact: true }).waitFor()
        await page.locator('.question-input').waitFor()
        assert.equal(await page.locator('option[value=shared-fork]').count(), 0)
        assert.match(await page.locator('.question-prompt').innerText(), /your name/)
        console.log('Unsupported parallel Wasm passed first-run fallback')
    } finally {
        await page.context().close()
    }
}

async function unavailableStorage(browser, url) {
    const page = await browser.newPage()
    try {
        await page.addInitScript(() => {
            Object.defineProperty(window, 'indexedDB', { get() { throw new Error('Storage disabled') } })
        })
        await page.goto(url)
        assert.match(await page.locator('.save-problem').getAttribute('title'), /Storage disabled/)
        await page.getByRole('button', { name: 'Run', exact: true }).click()
        await page.locator('.question-input').fill('unsaved')
        await page.getByRole('button', { name: 'Submit', exact: true }).click()
        await page.locator('.state-done').nth(1).waitFor()
        assert.match(await page.locator('pre.result').nth(1).textContent(), /Child received “unsaved”/)
        console.log('Storage disabled passed shared messaging')
    } finally {
        await page.context().close()
    }
}

async function failedWrite(browser, url) {
    const page = await browser.newPage()
    try {
        await page.goto(url)
        await page.getByRole('button', { name: 'Run', exact: true }).click()
        await page.locator('.state-blocked').waitFor()
        await page.locator('.question-input').fill('keep this draft')
        await page.locator('.fork-toolbar[data-save="saved"]').waitFor()
        // Fail the image write after the new console and pane records were queued.
        await page.evaluate(() => {
            const put = IDBObjectStore.prototype.put
            IDBObjectStore.prototype.put = function (...args) {
                if (this.name === 'images') throw new DOMException('Storage full', 'QuotaExceededError')
                return put.apply(this, args)
            }
        })
        await page.getByRole('button', { name: 'Submit', exact: true }).click()
        await page.locator('.state-done').nth(1).waitFor()
        assert.match(await page.locator('.save-problem').getAttribute('title'), /Storage full/)
        await page.reload()
        await page.locator('.state-blocked').waitFor()
        assert.equal(await page.locator('.question-input').inputValue(), 'keep this draft')
        assert.doesNotMatch(await page.locator('pre.result').nth(1).textContent(), /Child received/)
        await page.getByRole('button', { name: 'Submit', exact: true }).click()
        await page.locator('.state-done').nth(1).waitFor()
        await page.locator('.fork-toolbar[data-save="saved"]').waitFor()
        console.log('Failed write preserved the last complete checkpoint')
    } finally {
        await page.context().close()
    }
}

async function main() {
    let legacy = false
    const server = createServer(async (req, res) => {
        const file = new URL(req.url, 'http://localhost').pathname.slice('/flat-js/'.length)
        const name = file === 'fork-demo' ? 'fork-demo.html' : file
        if (process.argv.includes('--headers')) {
            res.setHeader('Cross-Origin-Opener-Policy', 'same-origin')
            res.setHeader('Cross-Origin-Embedder-Policy', 'require-corp')
        }
        if (req.url === '/favicon.ico') return res.writeHead(204).end()
        if (name === 'other.html') return res.writeHead(200, { 'Content-Type': 'text/html' }).end('<title>Other page</title>')
        if (legacy && name === 'fork-isolation.js') {
            return res.writeHead(200, { 'Content-Type': 'text/javascript' }).end(`
                self.addEventListener('fetch', e => {
                    if (!new URL(e.request.url).pathname.endsWith('/fork-demo.html')) e.stopImmediatePropagation()
                })
                importScripts('./coi-serviceworker.js')
            `)
        }
        try {
            if (!name || name !== path.basename(name)) throw Error('Bad asset name')
            const content = await readFile(path.join(root, name))
            res.writeHead(200, { 'Content-Type': types[path.extname(name)] || 'application/octet-stream' })
            res.end(content)
        } catch {
            res.writeHead(404).end()
        }
    })
    server.listen(0, '127.0.0.1')
    await once(server, 'listening')
    const url = 'http://127.0.0.1:' + server.address().port + '/flat-js/fork-demo'
    let browser
    try {
        browser = await chromium.launch()
        const headers = process.argv.includes('--headers')
        await check(browser, url, false, !headers)
        if (headers) {
            await unavailableModule(browser, url)
            await unavailableStorage(browser, url)
            await failedWrite(browser, url)
        } else {
            await checkMigration(browser, url, enabled => {
                legacy = enabled
            })
            await check(browser, url + '.html', true)
        }
    } finally {
        await browser?.close()
        server.close()
    }
}
main().catch(error => {
    console.error(error)
    process.exitCode = 1
})
