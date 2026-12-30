import type { ParallelSnapshot } from '../src/embed/parallel'
import type { Expansion } from './components/rust-debugger-expansion'
import type { PaneCheckpoint, PaneState, PrivateImage } from './fork-pane'

export interface SavedPane {
    pid: number
    parentPid: number | null
    agent?: number
    code: string
    breakpoints: number[]
    state: PaneState
    output: string
    showDebug: boolean
    debugExpansion: Expansion
    selectedFrameIndex: number
    pendingQuestion: { prompt: string; draft: string } | null
    snapshotKb: number | null
}

export interface ForkView {
    preset: string
    nextPid: number
    panes: SavedPane[]
}

export type ForkMachines = { group: ParallelSnapshot } | { private: Map<number, PrivateImage> }

const DATABASE = 'flat-js-rust-fork'
const TAB = DATABASE + '-tab'
const CLOCK = DATABASE + '-clock'
const KEEP_MS = 30 * 24 * 60 * 60 * 1000
const VERSION = 1
type Stored = ForkView & { version: number; time: number; checkpoint: number }

/** Check that the workers at the barrier still match the prompts and stops on screen. */
export function checkPanes(view: ForkView, machines?: ForkMachines) {
    const active = view.panes.filter(p => p.state !== 'idle' && p.state !== 'error')
    const shared = machines && 'group' in machines
    const count = machines ? ('group' in machines ? machines.group.agents.length : machines.private.size) : 0
    if (count !== active.length) throw new Error('The saved worker list is incomplete')
    const ids = new Set<number>()
    for (const pane of active) {
        const id = shared ? pane.agent : pane.pid
        if (id === undefined || ids.has(id)) throw new Error('Invalid saved pane ID')
        ids.add(id)
        const host = machines && 'group' in machines
            ? machines.group.agents.find(worker => worker.agent === id)?.host as PaneCheckpoint | undefined
            : machines?.private.get(id)?.host
        if (!host || host.state !== pane.state || host.prompt !== pane.pendingQuestion?.prompt ||
            !Number.isFinite(host.waitClock) || !host.info || (host.state === 'blocked' && !shared)) {
            throw new Error('The saved pane and VM disagree')
        }
    }
}

function request<T>(req: IDBRequest<T>): Promise<T> {
    return new Promise((resolve, reject) => {
        req.onsuccess = () => resolve(req.result)
        req.onerror = () => reject(req.error)
    })
}

/** One small view record and one potentially large machine image per tab. */
export class ForkStorage {
    private readonly tab: string
    private checkpoint = 0
    private capturedAt = 0

    private constructor(private readonly db: IDBDatabase) {
        this.tab = sessionStorage.getItem(TAB) ?? crypto.getRandomValues(new Uint32Array(4)).join('-')
        sessionStorage.setItem(TAB, this.tab)
    }

    static async open() {
        const req = indexedDB.open(DATABASE, 1)
        req.onupgradeneeded = () => {
            req.result.createObjectStore('tabs')
            req.result.createObjectStore('images')
        }
        return new ForkStorage(await request(req))
    }

    async load() {
        const tx = this.db.transaction(['tabs', 'images'], 'readwrite')
        const tabs = tx.objectStore('tabs')
        const images = tx.objectStore('images')
        const view = request<Stored | undefined>(tabs.get(this.tab))
        const image = request<ForkMachines | undefined>(images.get(this.tab))
        const cursor = tabs.openCursor()
        cursor.onsuccess = () => {
            const entry = cursor.result
            if (!entry) return
            if (entry.key !== this.tab && entry.value.time < Date.now() - KEEP_MS) {
                images.delete(entry.key)
                entry.delete()
            }
            entry.continue()
        }
        const [saved, machines] = await Promise.all([view, image])
        if (!saved) return
        this.checkpoint = saved.checkpoint
        const clock = JSON.parse(sessionStorage.getItem(CLOCK) ?? 'null')
        const elapsed = clock?.checkpoint === saved.checkpoint && Number.isFinite(clock.elapsed) ? clock.elapsed : 0
        return { saved, machines, elapsed, compatible: saved.version === VERSION }
    }

    resumed(elapsed: number) {
        this.capturedAt = performance.now() - elapsed
    }

    /** Save just the elapsed time at page exit, excluding time away and the next worker startup. */
    leave() {
        if (this.checkpoint) {
            sessionStorage.setItem(CLOCK, JSON.stringify({ checkpoint: this.checkpoint, elapsed: performance.now() - this.capturedAt }))
        }
    }

    /** undefined keeps the last image for text edits. null retires it on reset. */
    async save(view: ForkView, machines?: ForkMachines | null, capturedAt = performance.now()) {
        const checkpoint = machines === undefined ? this.checkpoint : machines ? Date.now() : 0
        const tx = this.db.transaction(machines === undefined ? ['tabs'] : ['tabs', 'images'], 'readwrite')
        try {
            tx.objectStore('tabs').put({ ...view, version: VERSION, checkpoint, time: Date.now() } satisfies Stored, this.tab)
            if (machines) tx.objectStore('images').put(machines, this.tab)
            else if (machines === null) tx.objectStore('images').delete(this.tab)
        } catch (error) {
            tx.abort()
            throw error
        }
        await new Promise<void>((resolve, reject) => {
            tx.oncomplete = () => resolve()
            tx.onabort = () => reject(tx.error)
        })
        this.checkpoint = checkpoint
        if (machines !== undefined) this.capturedAt = capturedAt
    }
}
