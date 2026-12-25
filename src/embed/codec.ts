/**
 * Values that cross between host and guest, as JSON. What JSON lacks is an array that starts with a tag; see
 * `guest/kernel.js` for the other side. Bytes travel next to the text, which has their index. Everything that comes from the guest is untrusted.
 */
export type Encoded = null | boolean | number | string | Encoded[]

/** An encoded value, or a message, with the bytes that it refers to */
export interface Parcel<T = Encoded> {
    node: T
    bytes: Uint8Array[]
}

const MAX_DEPTH = 200

const typedArrays: Record<string, { new (buffer: ArrayBuffer): ArrayBufferView }> = {
    Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array,
    Float32Array, Float64Array, BigInt64Array, BigUint64Array, DataView,
}
const Float16 = (globalThis as { Float16Array?: { new (buffer: ArrayBuffer): ArrayBufferView } }).Float16Array
if (Float16) typedArrays.Float16Array = Float16

const errorClasses: Record<string, ErrorConstructor> = {
    Error, TypeError, RangeError, SyntaxError, ReferenceError, EvalError, URIError,
}

/** For bytes in JSON: a character for each */
export function bytesToText(bytes: Uint8Array): string {
    let out = ''
    for (let i = 0; i < bytes.length; i += 8192) out += String.fromCharCode(...bytes.subarray(i, i + 8192))
    return out
}

export function textToBytes(text: string): Uint8Array<ArrayBuffer> {
    const bytes = new Uint8Array(text.length)
    for (let i = 0; i < text.length; i++) bytes[i] = text.charCodeAt(i)
    return bytes
}

export function encode(value: unknown): Parcel {
    const bytes: Uint8Array[] = []
    return { node: encodeValue(value, bytes, []), bytes }
}

function encodeValue(value: unknown, bytes: Uint8Array[], parents: unknown[]): Encoded {
    switch (typeof value) {
        case 'undefined': return ['u']
        case 'boolean':
        case 'string': return value
        case 'number': return Number.isFinite(value) && !Object.is(value, -0) ? value : ['n', Object.is(value, -0) ? '-0' : String(value)]
        case 'bigint': return ['i', String(value)]
        case 'function': throw new TypeError('Functions cannot be passed to the guest')
        case 'symbol': throw new TypeError('Symbols cannot be passed to the guest')
    }
    if (value === null) return null
    if (parents.includes(value)) throw new TypeError('Circular structures cannot be passed to the guest')
    if (parents.length >= MAX_DEPTH) throw new RangeError('The value is nested too deeply for the guest')
    const inner = [...parents, value]
    const each = (item: unknown) => encodeValue(item, bytes, inner)
    if (Array.isArray(value)) return ['a', ...Array.from(value, each)]
    if (value instanceof Date) return ['d', each(value.getTime())]
    if (value instanceof RegExp) return ['r', value.source, value.flags]
    if (value instanceof Map) return ['m', ...[...value].flatMap(([k, v]) => [each(k), each(v)])]
    if (value instanceof Set) return ['s', ...[...value].map(each)]
    if (value instanceof ArrayBuffer) return ['b', 'ArrayBuffer', bytes.push(new Uint8Array(value.slice(0))) - 1]
    if (ArrayBuffer.isView(value)) {
        // Subclasses such as Node's Buffer arrive as the class they extend
        const name = Object.keys(typedArrays).find(key => value instanceof typedArrays[key])
        if (!name) throw new TypeError('This kind of buffer view cannot be passed to the guest')
        return ['b', name, bytes.push(new Uint8Array(value.buffer, value.byteOffset, value.byteLength).slice()) - 1]
    }
    if (value instanceof Error) {
        // The host's stack is none of the guest's business
        return ['e', String(value.name), String(value.message), '', ...(value.cause === undefined ? [] : [each(value.cause)])]
    }
    return ['o', ...Object.entries(value as object).flatMap(([k, v]) => [k, each(v)])]
}

/** An error that guest code threw. `name`, `message` and `stack` are the guest's. */
export class GuestError extends Error {
    /** What was thrown, if it was not an error */
    readonly value: unknown
    constructor(name: string, message: string, stack: string, value?: unknown, cause?: unknown) {
        super(message)
        define(this, 'name', name)
        this.value = value
        if (cause !== undefined) define(this, 'cause', cause)
        define(this, 'stack', stack || `${name}: ${message}`)
    }
}

function define(target: object, key: string, value: unknown) {
    Object.defineProperty(target, key, { value, writable: true, enumerable: false, configurable: true })
}

export function decode({ node, bytes }: Parcel): unknown {
    return decodeValue(node, bytes, 0)
}

function decodeValue(node: Encoded, bytes: Uint8Array[], depth: number): unknown {
    if (!Array.isArray(node)) return node
    if (depth > MAX_DEPTH + 10) throw new RangeError('The value from the guest is nested too deeply')
    const each = (item: Encoded) => decodeValue(item, bytes, depth + 1)
    const text = (item: Encoded | undefined) => {
        if (typeof item !== 'string') throw new TypeError('Malformed value from the guest')
        return item
    }
    const rest = node.slice(1)
    switch (node[0]) {
        case 'u': return undefined
        case 'n': return Number(text(node[1]))
        case 'i': return BigInt(text(node[1]))
        case 'f': return text(node[1])
        case 'a': return rest.map(each)
        case 'o': {
            const out = {}
            for (let i = 0; i + 1 < rest.length; i += 2) {
                Object.defineProperty(out, text(rest[i]), { value: each(rest[i + 1]), writable: true, enumerable: true, configurable: true })
            }
            return out
        }
        case 'm': {
            const out = new Map()
            for (let i = 0; i + 1 < rest.length; i += 2) out.set(each(rest[i]), each(rest[i + 1]))
            return out
        }
        case 's': return new Set(rest.map(each))
        case 'd': return new Date(Number(each(node[1])))
        case 'r':
            try {
                return new RegExp(text(node[1]), text(node[2]))
            } catch {
                // The guest may have newer syntax than the host
                return `/${node[1]}/${node[2]}`
            }
        case 'b': {
            const kind = text(node[1])
            // A thrown value has them as text
            const data = typeof node[2] === 'number' ? bytes[node[2]]?.slice() : textToBytes(text(node[2]))
            if (!data) throw new TypeError('Malformed value from the guest')
            const buffer = data.buffer as ArrayBuffer
            if (kind === 'ArrayBuffer') return buffer
            if (!Object.hasOwn(typedArrays, kind)) throw new TypeError('Malformed value from the guest')
            return new typedArrays[kind](buffer)
        }
        case 'e': {
            const name = text(node[1])
            const error = new (Object.hasOwn(errorClasses, name) ? errorClasses[name] : Error)(text(node[2]))
            if (error.name !== name) define(error, 'name', name)
            define(error, 'stack', text(node[3]) || `${name}: ${error.message}`)
            if (node.length > 4) define(error, 'cause', each(node[4]))
            return error
        }
    }
    throw new TypeError('Malformed value from the guest')
}

/** What a run threw, as an error for the host */
export function decodeThrown(parcel: Parcel): GuestError {
    const value = decode(parcel)
    if (value instanceof Error) {
        return new GuestError(value.name, value.message, value.stack ?? '', undefined, value.cause)
    }
    let message: string
    try { message = String(value) } catch { message = 'The guest threw an object' }
    return new GuestError('Error', message, '', value)
}
