import type { DebugInfo } from '../src/compiler'

export type SourceFile = { name: string, code: string, breakpoints: number[] }
export const sourceFile = (name: string, code = ''): SourceFile => ({ name, code, breakpoints: [] })
export const entryName = 'main.js'

export function resolveFile(specifier: string, referrer: string): string {
    const parts = specifier.startsWith('.') ? referrer.split('/').slice(0, -1) : []
    for (const part of specifier.split('/')) {
        if (part === '..') {
            if (!parts.length) throw new Error('Import outside the project in ' + referrer)
            parts.pop()
        } else if (part && part !== '.') parts.push(part)
    }
    return parts.join('/')
}

export type ProjectSection = { name: string, info: DebugInfo }
export type ProjectSections = Map<number[], ProjectSection>

export function arenaExample(): SourceFile[] {
    return [
        sourceFile(entryName, `import { takeTurn, turns } from './pilot.js'

// Step into takeTurn() to follow the imports.
clear()
while (!won()) {
    takeTurn()
    print({ turns })
}`),
        sourceFile('pilot.js', `import { targetAngle } from './radar.js'

export let turns = 0

export function takeTurn() {
    turns++
    const angle = targetAngle(scan(9))
    if (angle === null) {
        move(24)
        if (lastMoveDistance() < 23.5) rotate(Math.random() * 180 - 90)
    } else {
        rotate(angle)
        shoot()
        const side = Math.random() < 0.5 ? 90 : -90
        rotate(side)
        move(8)
        rotate(-side)
    }
}`),
        sourceFile('radar.js', `// Return the direction of the nearest visible target.
export function targetAngle(rays) {
    let closest = Infinity
    let angle = null
    for (let i = 0; i < rays.length; i++) {
        const hit = rays[i][0]
        if (hit?.type === 'target' && hit.distance < closest) {
            closest = hit.distance
            angle = 90 * i / (rays.length - 1) - 45
        }
    }
    return angle
}`),
    ]
}

export function snapshotExample(): SourceFile[] {
    return [
        sourceFile(entryName, `import { add, total } from './counter.js'

// Save at the pause, then load and continue.
add(2)
debugger
add(3)
log('Final total: ' + total)`),
        sourceFile('counter.js', `import { report } from './report.js'

export let total = 0

export function add(amount) {
    total += amount
    report(total)
}`),
        sourceFile('report.js', `export function report(value) {
    log('Counter: ' + value)
}`),
    ]
}

export function timerExample(): SourceFile[] {
    return [
        sourceFile(entryName, `import { run } from './timer.js'

run()`),
        sourceFile('timer.js', `import { record } from './events.js'

export async function run() {
    record('start')
    vmSleep(2).then(() => record('later timer'))
    await vmSleep(1)
    debugger
    record('first after restore')
}`),
        sourceFile('events.js', `const events = []

export function record(event) {
    events.push(event)
    log(events.join(' -> '))
}`),
    ]
}
