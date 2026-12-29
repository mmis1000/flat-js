// The application and its dedicated workers need COEP on their entry responses.
// Let the browser handle unrelated pages and subresources normally.
self.addEventListener('fetch', event => {
    const page = new URL('fork-demo.html', self.registration.scope)
    const url = new URL(event.request.url)
    if (event.request.destination !== 'worker' && (url.origin !== page.origin || url.pathname !== page.pathname)) {
        event.stopImmediatePropagation()
    }
})
importScripts('./coi-serviceworker.js')
