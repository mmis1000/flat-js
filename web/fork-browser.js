import 'coi-serviceworker/coi-serviceworker.js'
import serviceWorkerUrl from './fork-isolation.js'
import editorWorkerUrl from './fork-demo-monaco.js'

export function paneWorker() {
    return new Worker(
        /* webpackEntryOptions: { filename: "fork-demo-pane.[contenthash:8].js" } */
        new URL('./fork-pane.worker.ts', import.meta.url),
        { name: 'flat-js fork' }
    )
}

// Both the document and dedicated worker entry scripts need isolation headers.
// The fork-demo prefix covers the extensionless Pages URL and fork-demo.html.
export async function isolateForkPage() {
    // The editor's worker starts inside the same scope, then imports the shared editor bundle.
    if (globalThis.crossOriginIsolated && globalThis.MonacoEnvironment) {
        globalThis.MonacoEnvironment.getWorker = (_, label) => new Worker(editorWorkerUrl, { name: label })
    }
    if (!globalThis.isSecureContext || typeof globalThis.crossOriginIsolated !== 'boolean') return
    try {
        const sw = navigator.serviceWorker
        if (!sw) return
        const script = new URL(serviceWorkerUrl, document.baseURI)
        const root = new URL('./', script)
        const scope = new URL('fork-demo', root)
        // Retire only the earlier registration for this script at the project root.
        const old = await sw.getRegistration(root.href)
        const migrating = old?.scope === root.href && old.active?.scriptURL === script.href
        if (!migrating && (crossOriginIsolated || sw.controller?.scriptURL === script.href)) return
        if (!crossOriginIsolated) {
            sw.addEventListener(
                'controllerchange',
                () => {
                    if (sw.controller?.scriptURL === script.href) location.reload()
                },
                { once: true }
            )
        }
        await sw.register(script.href, { scope: scope.href })
        if (migrating) await old.unregister()
    } catch {
        // The local, private-image demo remains available when registration is disabled.
    }
}
