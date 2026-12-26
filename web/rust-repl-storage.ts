/** What the Rust REPL page keeps, so that refreshing it continues where it was. Each tab has its own record. */
import type { Expansion } from './components/rust-debugger-expansion'
import type { SourceFile } from './module-project'

export interface SavedDebugger {
    /** The modules of the running program in the order of evaluation, and which one is running */
    modules: { id: string, vmModId: number }[]
    moduleIndex: number
    /** Where the code of each module comes from. Compiling again could give other positions after an update. */
    sections: [vmModId: number, section: { name: string, sourceMap: ([number, number, number, number] | undefined)[], internals: boolean[] }][]
    selectedFrameIndex: number
}

export interface SavedRepl {
    files: SourceFile[]
    active: string
    snippet: string
    output: string
    history: string[]
    /** Missing if nothing ran yet */
    vm?: Uint8Array
    /** Only while a program is paused */
    debug?: SavedDebugger
}

/** How the debugger pane looks */
export interface SavedPane {
    collapsed: boolean
    expansion: Expansion
}

const PANE_KEY = 'flat-js-rust-repl-pane'
const DATABASE = 'flat-js-rust-repl'
const STORE = 'tabs'
const TAB_KEY = 'flat-js-rust-repl-tab'
const KEEP_MS = 30 * 24 * 60 * 60 * 1000

type Stored = SavedRepl & { time: number }

const settled = <T>(request: IDBRequest<T>) => new Promise<T>((resolve, reject) => {
    request.onsuccess = () => resolve(request.result)
    request.onerror = () => reject(request.error)
})

let database: Promise<IDBDatabase> | undefined
function open(): Promise<IDBDatabase> {
    return database ??= new Promise((resolve, reject) => {
        const request = indexedDB.open(DATABASE, 1)
        request.onupgradeneeded = () => request.result.createObjectStore(STORE)
        request.onsuccess = () => resolve(request.result)
        request.onerror = () => reject(request.error)
    })
}

/** It survives a refresh, and other tabs have another one. */
function tabId(): string {
    let id = sessionStorage.getItem(TAB_KEY)
    if (!id) sessionStorage.setItem(TAB_KEY, id = crypto.randomUUID())
    return id
}

export function loadPane(): SavedPane {
    return JSON.parse(sessionStorage.getItem(PANE_KEY) ?? 'null') ?? { collapsed: false, expansion: {} }
}

/** This is done at once, while a record with a VM can be too large to write when the page closes. */
export function savePane(pane: SavedPane): void {
    sessionStorage.setItem(PANE_KEY, JSON.stringify(pane))
}

export async function loadRepl(): Promise<SavedRepl | undefined> {
    const store = (await open()).transaction(STORE, 'readwrite').objectStore(STORE)
    const saved: Promise<Stored | undefined> = settled(store.get(tabId()))
    const cursor = store.openCursor()
    cursor.onsuccess = () => {
        if (!cursor.result) return
        if (cursor.result.value.time < Date.now() - KEEP_MS) cursor.result.delete()
        cursor.result.continue()
    }
    return saved
}

export async function saveRepl(state: SavedRepl): Promise<void> {
    const transaction = (await open()).transaction(STORE, 'readwrite')
    transaction.objectStore(STORE).put({ ...state, time: Date.now() } satisfies Stored, tabId())
    await new Promise<void>((resolve, reject) => {
        transaction.oncomplete = () => resolve()
        transaction.onabort = () => reject(transaction.error)
    })
}
