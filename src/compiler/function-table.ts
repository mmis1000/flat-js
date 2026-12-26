/** Names for the functions of the built-ins, so that snapshots can refer to them in other builds. */
import * as ts from 'typescript'

import type { Functions, ParentMap, Scopes } from './analysis'
import { findRuntimeScopes, slotNames } from './runtime-scopes'

export interface FunctionPlace {
    node: ts.Node
    /** Offsets of the function and of its body */
    entry: number
    body: number
}

const oneLine = (text: string) => text.replace(/\s+/g, ' ')

function hashOf(text: string): string {
    let hash = 0x811c9dc5
    for (let i = 0; i < text.length; i++) hash = Math.imul(hash ^ text.charCodeAt(i), 0x01000193)
    return (hash >>> 0).toString(16)
}

/** What the source calls a function, or '' */
function ownName(node: ts.Node): string {
    const { parent } = node
    const kind = ts.isGetAccessor(node) ? 'get ' : ts.isSetAccessor(node) ? 'set ' : ''
    const owner = ts.isClassElement(node) && ts.isClassLike(parent) ? (parent.name?.text ?? ownName(parent)) + '.' : ''
    if (ts.isConstructorDeclaration(node)) return owner + 'constructor'
    const name = (node as { name?: ts.Node }).name
        ?? ((ts.isVariableDeclaration(parent) || ts.isPropertyAssignment(parent)) && parent.initializer === node ? parent.name : undefined)
    if (name) return owner + kind + oneLine(name.getText())
    return ts.isBinaryExpression(parent) && parent.right === node ? oneLine(parent.left.getText()) : ''
}

/**
 * Two lists of lines with fields that are separated by tabs, and an empty line between them. A scope has the line number of
 * the scope around it, or -1, and the names of its variables in the order of
 * their slots, or `?` if it is one that the compiler makes. A function has its offsets, the line number of the
 * function around it, or -1, the one of the scope it is made in, or -1, and its label.
 *
 * A label is unique among the functions within the same one. If the source has no unique name, it contains a hash of
 * the text of the function. Then it only stands for a function that did not change, and so do those within it.
 * So functions around others should have a name.
 */
export function describeFunctions(places: FunctionPlace[], scopes: Scopes, parentMap: ParentMap, functions: Functions): string {
    const runtimeScopes = findRuntimeScopes(scopes, parentMap, functions)
    const byNode = new Map(places.map((place, i) => [place.node, i]))
    const scopeNumbers = new Map<ts.Node, number>()
    const scopeLines: string[] = []
    const addScope = (outer: number, names: string[]) => scopeLines.push([outer, ...names].join('\t')) - 1
    /** The line of the scope in which the code of a node runs */
    const scopeAt = (node: ts.Node | undefined): number => {
        if (!node) return -1
        let number = scopeNumbers.get(node)
        if (number !== undefined) return number
        number = scopeAt(runtimeScopes.evaluatedIn(node) ?? parentMap.get(node)?.node)
        for (let i = runtimeScopes.countHidden(node); i > 0; i--) number = addScope(number, ['?'])
        if (runtimeScopes.isScope(node)) number = addScope(number, slotNames(scopes, node))
        scopeNumbers.set(node, number)
        return number
    }
    const parentOf = (node: ts.Node): number => {
        for (let at = node.parent; at; at = at.parent) {
            const i = byNode.get(at)
            if (i !== undefined) return i
        }
        return -1
    }

    const labels = places.map(({ node }) => ts.isSourceFile(node) ? 'program' : ownName(node))
    const parents = places.map(({ node }) => parentOf(node))
    const count = (list: string[]) => {
        const counts = new Map<string, number>()
        for (const key of list) counts.set(key, (counts.get(key) ?? 0) + 1)
        return counts
    }
    const keys = () => labels.map((label, i) => `${parents[i]} ${label}`)
    const named = count(keys())
    keys().forEach((key, i) => {
        if (labels[i] === '' || named.get(key)! > 1) labels[i] += `~${hashOf(oneLine(places[i].node.getText()))}`
    })
    // The same text twice
    const seen = new Map<string, number>()
    keys().forEach((key, i) => {
        const n = seen.get(key) ?? 0
        seen.set(key, n + 1)
        if (n > 0) labels[i] += `#${n}`
    })
    const lines = places.map(({ node, entry, body }, i) => [entry, body, parents[i], scopeAt(parentMap.get(node)?.node), labels[i]].join('\t'))
    return `${scopeLines.join('\n')}\n\n${lines.join('\n')}\n`
}
