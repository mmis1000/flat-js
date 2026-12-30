'use strict'

const { isDeepStrictEqual } = require('node:util')
const { getProgramSource, getProgramFunctionSpans } = require('../lib/compiler/shared')

/** Run both compilers. The caller always receives the candidate's result or error. */
function compareCompiler(candidate, reference, report) {
    return function compare(source, options) {
        let actual, expected, failure, original
        try { expected = reference(source, options) } catch (e) { original = e }
        try { actual = candidate(source, options) } catch (e) { failure = e }
        if (failure || original) {
            if (failure?.name !== original?.name) report(`Compiler errors differ: ${failure?.name} versus ${original?.name}`)
            if (failure) throw failure
            return actual
        }
        const words = actual.program ?? actual[0]
        const ref = expected.program ?? expected[0]
        const diff = (a, b) => {
            const common = Math.min(a.length, b.length)
            for (let i = 0; i < common; i++) if (!Object.is(a[i], b[i])) return i
            return a.length === b.length ? -1 : common
        }
        const pc = diff(words, ref)
        if (pc >= 0) report(`Bytecode differs at word ${pc} (${words[pc]} versus ${ref[pc]})`)
        else if (getProgramSource(words) !== getProgramSource(ref)) report('Program source differs')
        else if (!isDeepStrictEqual(getProgramFunctionSpans(words), getProgramFunctionSpans(ref))) report('Function spans differ')
        else if (actual.program ? !isDeepStrictEqual(actual, expected) : !isDeepStrictEqual(actual[1], expected[1])) {
            report('Module or debug metadata differs')
        }
        return actual
    }
}
module.exports = { compareCompiler }

/** Compare all scenarios, including the phase of a negative test and failures shared with the reference. */
if (require.main === module) {
    const fs = require('node:fs')
    const assert = require('node:assert/strict')
    function load(file) {
        const rows = new Map()
        for (const line of fs.readFileSync(file, 'utf8').split('\n')) {
            if (!line.trim()) continue
            const [path, scenario, passed, phase, error] = JSON.parse(line)
            const key = JSON.stringify([path.replaceAll('\\', '/'), scenario])
            assert(!rows.has(key), 'Duplicate scenario ' + key)
            rows.set(key, { passed, phase, error })
        }
        assert(rows.size > 0, 'Empty report ' + file)
        return rows
    }
    const [expected, actual] = process.argv.slice(2).map(load)
    if (!expected || !actual) throw Error('Pass the two Test262 report paths')
    let differences = 0, passed = 0
    for (const key of new Set([...expected.keys(), ...actual.keys()])) {
        const a = expected.get(key), b = actual.get(key)
        if (b?.passed) passed++
        if (!isDeepStrictEqual(a, b) && differences++ < 20) console.error(key, a, b)
    }
    console.log(`${actual.size} scenarios, ${passed} passed, ${differences} differences`)
    if (differences) process.exitCode = 1
}
