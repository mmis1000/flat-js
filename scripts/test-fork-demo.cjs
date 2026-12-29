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

async function check(browser, url, fallback) {
    const context = await browser.newContext({
        serviceWorkers: fallback ? 'block' : 'allow',
        viewport: { width: 1440, height: 900 },
    })
    if (fallback) await context.addInitScript(() => Object.defineProperty(navigator, 'serviceWorker', { value: undefined }))
    const page = await context.newPage()
    page.setDefaultTimeout(15000)
    const errors = []
    page.on('requestfailed', req => console.log('request failed', req.url(), req.failure()?.errorText))
    page.on('pageerror', error => errors.push(error.message))
    page.on('console', msg => {
        if (msg.type() === 'error') console.log('console', msg.text().slice(0, 200))
    })
    const panes = page.locator('.vm-pane')
    const button = (name, parent = page) => parent.getByRole('button', { name, exact: true })
    const preset = name => page.locator('.snippet-select').selectOption(name)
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
            await preset('basic-fork')
            await preset('shared-fork')
            await button('Run').click()
            await panes.nth(1).getByText('Waiting on Atomics', { exact: true }).waitFor()
            await panes.first().getByText('Parent private 11', { exact: false }).waitFor()
            await button('Submit', panes.first()).click()
            await panes.nth(1).locator('.question-input').waitFor()
            await panes.first().getByText('Async resolved in parent', { exact: false }).waitFor()
            assert.match(await panes.first().locator('pre.result').innerText(), /Woken 1/)
            assert.match(
                await panes.nth(1).locator('pre.result').innerText(),
                /Async notifications 1\s+Child wake ok\s+Child private 12\s+Shared count 2/
            )
            const workers = []
            for (const worker of page.workers()) {
                if ((await worker.evaluate(() => self.name)) === 'flat-js fork') workers.push(worker)
            }
            assert.equal(workers.length, 2)
            const closed = workers[0].waitForEvent('close')
            await button('Close', panes.first()).click()
            await closed
            await button('Submit').click()
            await page.locator('.state-done').waitFor()
            const output = await panes.first().locator('pre.result').innerText()
            assert.match(output, /Child continued 3\s+Fresh count 100/)
            assert.doesNotMatch(output, /Async resolved/)
            assert.equal(await panes.count(), 1)
        } else assert.equal(await page.locator('option[value=shared-fork]').count(), 0)

        await preset('basic-fork')
        await button('Run and pause').click()
        const pc = await page.locator('.frame-pc').first().innerText()
        await button('Step').click()
        await page.waitForFunction(
            pc =>
                document.querySelector('.question-input') ||
                (document.querySelector('.state-paused .frame-pc')?.innerText ?? pc) !== pc,
            pc
        )
        if (await button('Resume').isVisible()) await button('Resume').click()
        await page.locator('.question-input').waitFor()
        await button('Fork here').click()
        await page.locator('.question-input').nth(1).waitFor()
        await page.locator('.question-input').first().fill('Ada')
        await button('Submit', panes.first()).click()
        await page.getByText(/hi Ada, spawned child/).waitFor()
        await page.getByText(/hi Ada, I'm the clone/).waitFor()
        await preset('fork-loop')
        await button('Run').click()
        await page.locator('.state-paused').nth(3).waitFor()
        const paths = await page.locator('pre.result').allTextContents()
        assert.equal(new Set(paths).size, 4)
        assert(paths.every(p => p.includes('timeline: root')))

        await edit('debugger; let x=1; debugger; console.log("continued",x)')
        await button('Run and pause').click()
        const firstStop = await page.locator('.frame-pc').first().innerText()
        await button('Resume').click()
        await page.waitForFunction(pc => (document.querySelector('.state-paused .frame-pc')?.innerText ?? pc) !== pc, firstStop)
        await button('Resume').click()
        await page.locator('.state-done').waitFor()
        assert.match(await page.locator('pre.result').innerText(), /continued 1/)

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

async function main() {
    const server = createServer(async (req, res) => {
        const name = new URL(req.url, 'http://localhost').pathname.slice('/flat-js/'.length)
        if (process.argv.includes('--headers')) {
            res.setHeader('Cross-Origin-Opener-Policy', 'same-origin')
            res.setHeader('Cross-Origin-Embedder-Policy', 'require-corp')
        }
        if (req.url === '/favicon.ico') return res.writeHead(204).end()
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
    const url = 'http://127.0.0.1:' + server.address().port + '/flat-js/fork-demo.html'
    let browser
    try {
        browser = await chromium.launch()
        await check(browser, url, false)
        if (process.argv.includes('--headers')) await unavailableModule(browser, url)
        else await check(browser, url, true)
    } finally {
        await browser?.close()
        server.close()
    }
}
main().catch(error => {
    console.error(error)
    process.exitCode = 1
})
