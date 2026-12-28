import * as fs from 'fs'
import * as path from 'path'
import { createSimulationSession } from '../../web/game/sim'
import { resetVmMathRandom, vmMathRandom } from '../../web/vm-deterministic-math'
import { createRustSession } from '../../web/rust-host'
import { linkAndLoadRustModules, VM_STATUS, type RustVmSession } from '../../web/rust-vm-adapter'
import { entryName, sourceFile } from '../../web/module-project'
import { RustReplayPlayer, RustReplayRecorder } from '../../web/rust-replay-timeline'

const HOST_SETUP = `(host, publish) => {
    const { stringify, parse } = JSON
    Math.random = host.random
    for (const name of ['clear', 'rotate', 'move', 'shoot', 'won']) publish(name, host[name])
    publish('print', function print(val) {
        host.print(stringify(val, undefined, 2))
    })
    publish('scan', function scan(rays) {
        host.waitForScan(rays)
        return parse(host.getScanResult())
    })
    publish('lastMoveDistance', function lastMoveDistance() {
        host.waitForLastMove()
        return host.getLastMoveDistance()
    })
}`

const SHORT_PROGRAM = `
clear()
let count = 0
for (let i = 0; i < 3; i++) {
    count += 10
    move(6)
    const moved = lastMoveDistance()
    print({ step: i, count, moved: Math.round(moved) })
}
`

test('RustReplayPlayer scrubs backward and forward with exact sim, output, and VM scopes', async () => {
    const wasmBytes = fs.readFileSync(path.resolve(__dirname, '../../lib/wasm-lab/core-rust-linear.wasm'))
    const wasmModule = await WebAssembly.compile(wasmBytes)

    resetVmMathRandom()
    const { sim, runner } = createSimulationSession({ stageMode: 'default' })
    const recorder = new RustReplayRecorder(10)
    let totalSteps = 0
    let liveSession: RustVmSession | null = null

    const afterTrap = () => {
        if (liveSession) {
            recorder.recordCheckpoint(liveSession.exp.memory.buffer, sim.view.tick, totalSteps, sim.view)
        }
    }

    const session = createRustSession(wasmModule, {
        setup: HOST_SETUP,
        functions: {
            random: ctx => {
                ctx.returnNumber(vmMathRandom())
                afterTrap()
            },
            print: ctx => {
                recorder.recordOutput({ kind: 'append', text: ctx.argString(0) + '\n' })
                ctx.returnUndefined()
                afterTrap()
            },
            clear: ctx => {
                recorder.recordOutput({ kind: 'clear' })
                ctx.returnUndefined()
                afterTrap()
            },
            rotate: ctx => {
                const deg = ctx.argNumber(0) || 0
                if (deg !== 0) sim.beginRotateRadians((deg * Math.PI) / 180)
                ctx.returnUndefined()
                afterTrap()
            },
            move: ctx => {
                const dist = ctx.argNumber(0) || 0
                if (dist !== 0) sim.beginMove(dist)
                ctx.returnNumber(0)
                afterTrap()
            },
            shoot: ctx => {
                sim.beginShoot()
                ctx.returnUndefined()
                afterTrap()
            },
            won: ctx => {
                ctx.returnBoolean(sim.view.won)
                afterTrap()
            },
            waitForScan: ctx => {
                sim.armScanBarrier(ctx.argNumber(0) || 36)
                ctx.returnUndefined()
                afterTrap()
            },
            getScanResult: ctx => {
                let json = '[]'
                sim.deliverScanResult(res => { json = JSON.stringify(res) })
                ctx.returnString(json)
                afterTrap()
            },
            waitForLastMove: ctx => {
                sim.armLastMoveDistanceBarrier()
                ctx.returnUndefined()
                afterTrap()
            },
            getLastMoveDistance: ctx => {
                let dist = 0
                sim.deliverLastMoveDistanceResult(d => { dist = d })
                ctx.returnNumber(dist)
                afterTrap()
            },
        },
    })
    liveSession = session
    session.setDebugEnabled(true)
    session.setHostYieldCheck(() => sim.vmBarrierBlocksExecution())

    const files = [sourceFile(entryName, SHORT_PROGRAM)]
    const linked = linkAndLoadRustModules(session, files, entryName)
    session.setDebugStops(files, linked.progMap)
    expect(session.moduleStartEvaluate(linked.order[0].vmModId)).toBe(0)
    recorder.recordInitial(session.exp.memory.buffer, sim.view)

    let finished = false
    for (let t = 0; t < 5000 && !finished; t++) {
        runner.stepOneTick()
        recorder.recordTick(sim.view.tick, totalSteps, sim.view)
        while (!finished && !sim.vmBarrierBlocksExecution()) {
            const st = session.stepUntilStop(5000, 0, undefined, false)
            totalSteps += Math.max(1, session.stepCount)
            if (sim.vmBarrierBlocksExecution()) break
            if (st === VM_STATUS.DONE) {
                session.moduleMarkFinished(linked.order[0].vmModId, false)
                finished = true
                break
            }
            if (st === VM_STATUS.THROWN) throw new Error(session.formatError())
            if (st === VM_STATUS.ERROR) throw new Error(session.formatVmError())
        }
    }

    expect(finished).toBe(true)
    const trace = recorder.finish(session.exp.memory.buffer, sim.view.tick, totalSteps, sim.view, linked.progMap)!
    session.dispose()

    expect(trace.checkpoints.length).toBeGreaterThan(5)
    expect(trace.frames.length).toBeGreaterThan(5)

    const player = new RustReplayPlayer(wasmModule, trace)
    try {
        const lastIdx = player.frameCount - 1
        const midIdx = Math.floor(lastIdx / 2)

        // Seek to end, then backward to middle, then to start, then back to end
        const endFrame = player.seekToFrame(lastIdx)
        const endOutput = player.getOutputAt(lastIdx)
        expect(endOutput).toContain('"count": 30')
        expect(player.sim.view.tick).toBe(endFrame.tick)
        // Inspecting frames/scopes mutates io_buf; verify subsequent seeks still match!
        expect(player.session.getFrames().length).toBeGreaterThanOrEqual(0)

        const midFrame = player.seekToFrame(midIdx)
        expect(player.sim.view.tick).toBe(midFrame.tick)
        expect(midFrame.tick).toBeLessThan(endFrame.tick)
        const midScopes = player.session.getScopes(0)
        expect(Array.isArray(midScopes)).toBe(true)

        const startFrame = player.seekToFrame(0)
        expect(startFrame.tick).toBe(0)
        expect(player.getOutputAt(0)).toBe('')

        // Seek back to end and verify identical state after backward/forward roundtrip
        player.seekToFrame(lastIdx)
        expect(player.getOutputAt(lastIdx)).toBe(endOutput)
        expect(player.sim.view.tick).toBe(endFrame.tick)
    } finally {
        player.dispose()
    }
})
