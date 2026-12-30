// The application and its dedicated workers need COEP on their entry responses.
// Let the browser handle unrelated pages and subresources normally.
const demo = new URL('fork-demo', self.location.href)
self.addEventListener('fetch', event => {
    const url = new URL(event.request.url)
    const page = url.pathname === demo.pathname || url.pathname === demo.pathname + '.html'
    const worker = event.request.destination === 'worker' && url.pathname.startsWith(demo.pathname + '-')
    if (url.origin !== demo.origin || !(page || worker)) event.stopImmediatePropagation()
})
importScripts('./coi-serviceworker.js')
