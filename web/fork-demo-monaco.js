// Keep the worker entry point within the demo's service worker scope.
// The editor bundles are shared with the other pages.
importScripts(self.name === 'typescript' || self.name === 'javascript' ? './ts.worker.js' : './editor.worker.js')
