import 'coi-serviceworker/coi-serviceworker.js'
import serviceWorkerUrl from './fork-isolation.js'

export function paneWorker() {
    return new Worker(new URL('./fork-pane.worker.ts', import.meta.url), { name: 'flat-js fork' })
}

// Static hosts such as GitHub Pages cannot configure response headers.
// The scope must also include the VM and Monaco worker entry scripts.
export async function isolateForkPage() {
    if (globalThis.crossOriginIsolated !== false || !isSecureContext) return
    try {
        const sw = navigator.serviceWorker
        if (!sw || sw.controller) return
        sw.addEventListener(
            'controllerchange',
            () => {
                if (sw.controller) location.reload()
            },
            { once: true }
        )
        await sw.register(serviceWorkerUrl)
    } catch {
        // The local, private-image demo remains available when registration is disabled.
    }
}
