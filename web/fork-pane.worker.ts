import { ForkPane, type PaneCommand } from './fork-pane'

const pane = new ForkPane(event => {
    if (event.type === 'fork') {
        self.postMessage(event, { transfer: [event.image.bytes.buffer] })
    } else {
        self.postMessage(event)
    }
    if (event.type === 'closed') self.close()
})
self.onmessage = (event: MessageEvent<PaneCommand>) => pane.dispatch(event.data)
