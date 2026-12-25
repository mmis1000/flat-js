// The guest side of the embedding API. It runs before any user code and returns two functions:
//   [dispatch(message, lastResult, lastError), loadModule(specifier, type, referrer, realm)]
//
// User code may replace every built-in, so this file keeps the ones it uses. It avoids spread, destructuring
// and `for-of`, which would call replaceable iterators.
(function () {
    'use strict'

    const host = globalThis.__flatjs_host
    delete globalThis.__flatjs_host
    const markHTMLDDA = globalThis.__flatjs_mark_htmldda
    delete globalThis.__flatjs_mark_htmldda
    const createUncheckedProxy = globalThis.__flatjs_unchecked_proxy
    delete globalThis.__flatjs_unchecked_proxy
    const textTools = globalThis.__flatjs_text
    delete globalThis.__flatjs_text

    const { apply, ownKeys, getOwnPropertyDescriptor, getPrototypeOf } = Reflect
    const { create, defineProperty } = Object
    const { parse, stringify } = JSON
    const ArrayCtor = Array, isArray = Array.isArray, StringCtor = String, NumberCtor = Number, BigIntCtor = BigInt
    const fromCharCode = String.fromCharCode
    const TypeErrorCtor = TypeError, RangeErrorCtor = RangeError, ErrorCtor = Error
    const DateCtor = Date, MapCtor = Map, SetCtor = Set, RegExpCtor = RegExp, PromiseCtor = Promise
    const ArrayBufferCtor = ArrayBuffer, Bytes = Uint8Array, DataViewCtor = DataView
    const ObjectProto = Object.prototype, ErrorProto = Error.prototype
    const symIterator = Symbol.iterator, symTag = Symbol.toStringTag
    const is = Object.is
    const globalObject = globalThis

    // An object like `document.all` has the type 'undefined'
    const isCallable = (value) => typeof value === 'function' || typeof value === 'undefined' && value !== undefined && callableHTMLDDA(value) // checked
    const callableHTMLDDA = (value) => {
        try { apply(functionToString, value, []); return true } catch (_) { return false }
    }
    const functionToString = Function.prototype.toString
    const isObject = (value) => value !== null && (typeof value === 'object' || typeof value === 'function' || typeof value === 'undefined' && value !== undefined) // checked

    const uncurry = (f) => (self, a, b) => apply(f, self, b === undefined ? [a] : [a, b])
    const getter = (proto, key) => {
        const get = getOwnPropertyDescriptor(proto, key).get
        return (self) => apply(get, self, [])
    }
    const TypedArrayProto = getPrototypeOf(Bytes.prototype)
    const isPrototypeOf = uncurry(ObjectProto.isPrototypeOf)
    const charCodeAt = uncurry(String.prototype.charCodeAt), slice = uncurry(String.prototype.slice)
    const indexOf = uncurry(String.prototype.indexOf), lower = uncurry(String.prototype.toLowerCase)
    const symToString = uncurry(Symbol.prototype.toString)
    const dateValue = uncurry(Date.prototype.getTime)
    const mapSize = getter(Map.prototype, 'size'), mapEach = uncurry(Map.prototype.forEach)
    const mapGet = uncurry(Map.prototype.get), mapSet = uncurry(Map.prototype.set), mapHas = uncurry(Map.prototype.has)
    const setSize = getter(Set.prototype, 'size'), setEach = uncurry(Set.prototype.forEach), setAdd = uncurry(Set.prototype.add)
    const bufferLength = getter(ArrayBuffer.prototype, 'byteLength')
    const viewTag = getter(TypedArrayProto, symTag), viewBuffer = getter(TypedArrayProto, 'buffer')
    const setBytes = uncurry(TypedArrayProto.set)
    const dataViewBuffer = getter(DataView.prototype, 'buffer')
    const { copyBytes, bytesToText, received, keepForModule } = textTools
    const viewOffset = getter(TypedArrayProto, 'byteOffset'), viewBytes = getter(TypedArrayProto, 'byteLength')
    const regexpSource = getter(RegExp.prototype, 'source'), regexpFlags = getter(RegExp.prototype, 'flags')
    const promiseThen = uncurry(Promise.prototype.then)
    const sort = uncurry(Array.prototype.sort)

    const typedArrays = create(null)
    const viewNames = ['Int8Array', 'Uint8Array', 'Uint8ClampedArray', 'Int16Array', 'Uint16Array', 'Int32Array',
        'Uint32Array', 'Float16Array', 'Float32Array', 'Float64Array', 'BigInt64Array', 'BigUint64Array']
    for (let i = 0; i < viewNames.length; i++) typedArrays[viewNames[i]] = globalThis[viewNames[i]]

    const push = (list, value) => define(list, list.length, value)
    const define = (target, key, value) =>
        defineProperty(target, key, { __proto__: null, value, writable: true, enumerable: true, configurable: true })
    const defineHidden = (target, key, value) =>
        defineProperty(target, key, { __proto__: null, value, writable: true, enumerable: false, configurable: true })
    const errorText = (value) => {
        try { return StringCtor(value) } catch (_) { return 'unknown error' }
    }

    // --- Values as JSON text. Anything that JSON lacks is an array that starts with a tag. ---

    const MAX_DEPTH = 200

    /** 'Map', 'Set', 'Date', 'RegExp', 'ArrayBuffer', 'DataView', the name of a typed array, 'Error', or 'Object' */
    function kindOf(value) {
        const proto = getPrototypeOf(value)
        if (proto === ObjectProto || proto === null) return 'Object'
        const tag = viewTag(value)
        if (tag !== undefined) return tag
        if (isPrototypeOf(ErrorProto, value)) return 'Error'
        try { mapSize(value); return 'Map' } catch (_) {}
        try { setSize(value); return 'Set' } catch (_) {}
        try { dateValue(value); return 'Date' } catch (_) {}
        try { bufferLength(value); return 'ArrayBuffer' } catch (_) {}
        try { dataViewBuffer(value); return 'DataView' } catch (_) {}
        try { if (proto !== RegExpCtor.prototype) return 'Object'; regexpFlags(value); return 'RegExp' } catch (_) {}
        return 'Object'
    }

    /**
     * How a value is written. With `describe`, what cannot be passed becomes a description. Otherwise it is an error.
     * Bytes are collected in `parcels` and sent next to the text, or without `parcels` they are part of it.
     */
    const newWriter = (describe, parcels) => ({ __proto__: null, describe, parcels, parents: [] })

    function copyOf(value) {
        const bytes = copyBytes(value)
        if (bytes === undefined) throw new RangeErrorCtor('Out of memory')
        return bytes
    }

    function encodeBytes(kind, value, writer) {
        if (writer.parcels === undefined) return '["b","' + kind + '",' + stringify(checkLength(bytesToText(value))) + ']'
        push(writer.parcels, copyOf(value))
        return '["b","' + kind + '",' + (writer.parcels.length - 1) + ']'
    }

    function encodeList(tag, values, writer) {
        let out = '["' + tag + '"'
        for (let i = 0; i < values.length; i++) out += ',' + encode(values[i], writer)
        return out + ']'
    }

    function encode(value, writer) {
        const describe = writer.describe, parents = writer.parents
        switch (typeof value) {
            case 'undefined': return '["u"]'
            case 'boolean': return value ? 'true' : 'false'
            case 'string': return stringify(value)
            case 'bigint': return '["i","' + StringCtor(value) + '"]'
            case 'number':
                if (value !== value || value === Infinity || value === -Infinity || is(value, -0)) {
                    return '["n","' + (is(value, -0) ? '-0' : StringCtor(value)) + '"]'
                }
                return StringCtor(value)
            case 'function':
                if (describe) return '["f",' + stringify('[Function: ' + (errorText(value.name) || 'anonymous') + ']') + ']'
                throw new TypeErrorCtor('Functions cannot be passed to the host')
            case 'symbol':
                if (describe) return '["f",' + stringify(symToString(value)) + ']'
                throw new TypeErrorCtor('Symbols cannot be passed to the host')
        }
        if (value === null) return 'null'
        for (let i = 0; i < parents.length; i++) {
            if (parents[i] === value) {
                if (describe) return '["f","[Circular]"]'
                throw new TypeErrorCtor('Circular structures cannot be passed to the host')
            }
        }
        if (parents.length >= MAX_DEPTH) {
            if (describe) return '["f","[Object]"]'
            throw new RangeErrorCtor('The value is nested too deeply for the host')
        }
        push(parents, value)
        const out = encodeObject(value, writer)
        parents.length--
        return out
    }

    function encodeObject(value, writer) {
        if (isArray(value)) return encodeList('a', value, writer)
        const kind = kindOf(value)
        const parts = []
        switch (kind) {
            case 'Object': {
                const keys = ownKeys(value)
                for (let i = 0; i < keys.length; i++) {
                    const key = keys[i]
                    if (typeof key !== 'string') continue
                    const own = getOwnPropertyDescriptor(value, key)
                    if (own === undefined || !own.enumerable) continue
                    push(parts, key)
                    push(parts, value[key])
                }
                return encodeList('o', parts, writer)
            }
            case 'Map':
                mapEach(value, (item, key) => { push(parts, key); push(parts, item) })
                return encodeList('m', parts, writer)
            case 'Set':
                setEach(value, (item) => { push(parts, item) })
                return encodeList('s', parts, writer)
            case 'Date': return '["d",' + encode(dateValue(value), writer) + ']'
            case 'RegExp': return '["r",' + stringify(regexpSource(value)) + ',' + stringify(regexpFlags(value)) + ']'
            case 'Error': {
                const text = (key) => (typeof value[key] === 'string' ? stringify(value[key]) : '""')
                const cause = getOwnPropertyDescriptor(value, 'cause')
                return '["e",' + text('name') + ',' + text('message') + ',' + text('stack')
                    + (cause === undefined ? '' : ',' + encode(value.cause, writer)) + ']'
            }
            default: return encodeBytes(kind, value, writer)
        }
    }

    const fromBuffer = (kind, buffer) => (
        kind === 'ArrayBuffer' ? buffer : kind === 'DataView' ? new DataViewCtor(buffer) : new typedArrays[kind](buffer))

    function decode(node) {
        if (!isArray(node)) return node
        const list = []
        switch (node[0]) {
            case 'u': return undefined
            case 'n': return node[1] === '-0' ? -0 : NumberCtor(node[1])
            case 'i': return BigIntCtor(node[1])
            case 'a':
                for (let i = 1; i < node.length; i++) push(list, decode(node[i]))
                return list
            case 'o': {
                const out = {}
                for (let i = 1; i < node.length; i += 2) define(out, node[i], decode(node[i + 1]))
                return out
            }
            case 'm': {
                const out = new MapCtor()
                for (let i = 1; i < node.length; i += 2) mapSet(out, decode(node[i]), decode(node[i + 1]))
                return out
            }
            case 's': {
                const out = new SetCtor()
                for (let i = 1; i < node.length; i++) setAdd(out, decode(node[i]))
                return out
            }
            case 'd': return new DateCtor(decode(node[1]))
            case 'r': return new RegExpCtor(node[1], node[2])
            case 'e': return makeError(node[1], node[2], node.length > 4 ? { __proto__: null, cause: decode(node[4]) } : undefined)
            case 'b': {
                const bytes = received(node[2])
                return node[1] === 'Uint8Array' ? bytes : fromBuffer(node[1], viewBuffer(bytes))
            }
        }
        throw new TypeErrorCtor('Malformed value from the host')
    }

    const errorClasses = { __proto__: null, Error, TypeError, RangeError, SyntaxError, ReferenceError, EvalError, URIError }
    function makeError(name, message, options) {
        const known = errorClasses[name]
        const error = options === undefined ? new (known || ErrorCtor)(message) : new (known || ErrorCtor)(message, options)
        if (known === undefined && name !== '') defineHidden(error, 'name', name)
        return error
    }

    /** Send a message, and return the decoded answer if there is one. An answer is [ok, value]. */
    function send(text, parcels) {
        const message = [text]
        if (parcels !== undefined) for (let i = 0; i < parcels.length; i++) push(message, parcels[i])
        const answer = apply(host, undefined, message)
        if (answer === undefined) return undefined
        const pair = parse(answer)
        if (pair[0]) return decode(pair[1])
        throw decode(pair[1])
    }

    // --- Host functions ---

    let nextId = 1
    const pending = create(null)
    function waitForHost(id) {
        return new PromiseCtor((resolve, reject) => { pending[id] = { __proto__: null, resolve, reject } })
    }

    /** Define a global, or with `exported` a function that a module of the host exports under this name. */
    function defineHostFunction(name, deferred, exported) {
        const key = exported === undefined ? name : exported
        const call = { __proto__: null, [key](...args) {
            const id = nextId++
            const writer = newWriter(false, [])
            const message = '["call",' + stringify(name) + ',' + id + ',' + deferred + ',' + encodeList('a', args, writer) + ']'
            if (!deferred) return send(message, writer.parcels)
            const promise = waitForHost(id)
            send(message, writer.parcels)
            return promise
        } }[key]
        if (exported === undefined) defineHidden(globalObject, 'host__' + name, call)
        else keepForModule(name, call)
    }

    // --- Modules ---

    const readyModules = create(null)
    function loadModule(specifier, type, referrer, realm) {
        const ready = realm === 0 ? readyModules[specifier] : undefined
        if (ready !== undefined) {
            delete readyModules[specifier]
            return new PromiseCtor((resolve) => { resolve(ready) })
        }
        const id = nextId++
        const promise = waitForHost(id)
        send('["import",' + id + ',' + stringify(specifier) + ',' + stringify(type === undefined ? '' : type) + ',' + stringify(referrer) + ',' + realm + ']')
        return promise
    }

    // --- Messages from the host ---

    const timers = create(null)

    /** `__host__` of privileged scripts. It inherits nothing, so user code cannot intercept what they store. */
    const privateState = create(null)
    /** Makes an object behave like `document.all`: `typeof` says 'undefined', it is falsy, and `== null` is true. */
    defineHidden(privateState, 'markHTMLDDA', markHTMLDDA)
    /** A proxy whose traps may contradict the target, so that it can stand for a frozen object it has no copy of. */
    defineHidden(privateState, 'createUncheckedProxy', createUncheckedProxy)

    /** The result of a run for the host. A promise is reported once it settles. */
    function report(id, value) {
        try {
            promiseThen(value,
                (result) => { settle(id, true, result) },
                (error) => { settle(id, false, error) })
            return '["p"]'
        } catch (_) {}
        const writer = newWriter(false, [])
        const text = encodeResult(value, writer)
        if (writer.parcels.length === 0) return text
        // The answer of the dispatcher has no room for bytes
        send('["settled",' + id + ',true,' + text + ']', writer.parcels)
        return '["p"]'
    }
    function settle(id, ok, value) {
        const writer = newWriter(!ok, [])
        send('["settled",' + id + ',' + ok + ',' + (ok ? encodeResult(value, writer) : encode(value, writer)) + ']', writer.parcels)
    }
    function encodeResult(value, writer) {
        try { return encode(value, writer) } catch (_) { return '["u"]' }
    }

    function dispatch(text, lastResult, lastError) {
        const message = parse(text)
        const id = message[1]
        switch (message[0]) {
            case 'result': return report(id, lastResult)
            case 'error': return encode(lastError, newWriter(true, undefined))
            case 'inject': return defineHostFunction(id, message[2], message[3])
            case 'settle': {
                const entry = pending[id]
                delete pending[id]
                if (entry === undefined) return
                const value = decode(message[3])
                const finish = message[2] ? entry.resolve : entry.reject
                finish(value)
                return
            }
            case 'module': {
                const token = 'flat-js:module/' + id
                readyModules[token] = id
                return import(token)
            }
            case 'fire': {
                const timer = timers[id]
                if (timer === undefined) return
                if (!timer.repeat) delete timers[id]
                apply(timer.callback, globalObject, timer.args)
                return
            }
            case 'bind': {
                const names = ['__args__', decode(message[2])]
                if (message[1]) { push(names, '__host__'); push(names, privateState) }
                return names
            }
            case 'globals':
                for (let i = 1; i < message.length; i++) installers[message[i]]()
                return
        }
    }

    // --- Optional globals ---

    const installers = {
        __proto__: null,
        console() {
            const console = {}
            const print = (level, values) => {
                const writer = newWriter(true, [])
                send('["console","' + level + '",' + encodeList('a', values, writer) + ']', writer.parcels)
            }
            const levels = ['debug', 'log', 'info', 'warn', 'error', 'trace']
            for (let i = 0; i < levels.length; i++) {
                const level = levels[i]
                defineHidden(console, level, { __proto__: null, [level](...args) {
                    print(level, args)
                } }[level])
            }
            defineHidden(console, 'assert', function assert(ok, ...args) {
                if (ok) return
                const text = ['Assertion failed']
                for (let i = 0; i < args.length; i++) push(text, args[i])
                print('error', text)
            })
            defineHidden(globalObject, 'console', console)
        },
        timers() {
            const add = (callback, delay, args, repeat) => {
                if (!isCallable(callback)) throw new TypeErrorCtor('The callback must be a function')
                const id = nextId++
                const ms = NumberCtor(delay)
                timers[id] = { __proto__: null, callback, args, repeat }
                send('["timer",' + id + ',' + (ms > 0 && ms < 2147483648 ? ms : 0) + ',' + repeat + ']')
                return id
            }
            const remove = (value) => {
                const id = NumberCtor(value)
                if (timers[id] === undefined) return
                delete timers[id]
                send('["clear",' + id + ']')
            }
            defineHidden(globalObject, 'setTimeout', function setTimeout(callback, delay, ...args) { return add(callback, delay, args, false) })
            defineHidden(globalObject, 'setInterval', function setInterval(callback, delay, ...args) { return add(callback, delay, args, true) })
            defineHidden(globalObject, 'clearTimeout', function clearTimeout(id) { remove(id) })
            defineHidden(globalObject, 'clearInterval', function clearInterval(id) { remove(id) })
        },
        queueMicrotask() {
            const settled = new PromiseCtor((resolve) => { resolve() })
            defineHidden(globalObject, 'queueMicrotask', function queueMicrotask(callback) {
                if (!isCallable(callback)) throw new TypeErrorCtor('The callback must be a function')
                promiseThen(settled, () => { callback() })
            })
        },
        structuredClone() {
            defineHidden(globalObject, 'structuredClone', function structuredClone(value) {
                if (arguments.length === 0) throw new TypeErrorCtor('structuredClone needs a value')
                return clone(value, new MapCtor(), 0)
            })
        },
        encoding() {
            defineHidden(globalObject, 'TextEncoder', TextEncoder)
            defineHidden(globalObject, 'TextDecoder', TextDecoder)
            defineHidden(globalObject, 'btoa', btoa)
            defineHidden(globalObject, 'atob', atob)
        },
        url() {
            defineHidden(globalObject, 'URL', URL)
            defineHidden(globalObject, 'URLSearchParams', URLSearchParams)
        },
    }

    function clone(value, seen, depth) {
        if (isCallable(value) || typeof value === 'symbol') {
            throw makeError('DataCloneError', errorText(typeof value === 'symbol' ? symToString(value) : value) + ' could not be cloned.')
        }
        if (!isObject(value)) return value
        if (mapHas(seen, value)) return mapGet(seen, value)
        if (depth > 1000) throw new RangeErrorCtor('The value is nested too deeply')
        const keep = (copy) => { mapSet(seen, value, copy); return copy }
        const each = (item) => clone(item, seen, depth + 1)
        const kind = isArray(value) ? 'Array' : kindOf(value)
        switch (kind) {
            case 'Array': case 'Object': {
                const out = keep(kind === 'Array' ? new ArrayCtor(value.length) : {})
                const keys = ownKeys(value)
                for (let i = 0; i < keys.length; i++) {
                    if (typeof keys[i] !== 'string') continue
                    const own = getOwnPropertyDescriptor(value, keys[i])
                    if (own !== undefined && own.enumerable) define(out, keys[i], each(value[keys[i]]))
                }
                return out
            }
            case 'Map': {
                const out = keep(new MapCtor())
                mapEach(value, (item, key) => { mapSet(out, each(key), each(item)) })
                return out
            }
            case 'Set': {
                const out = keep(new SetCtor())
                setEach(value, (item) => { setAdd(out, each(item)) })
                return out
            }
            case 'Date': return keep(new DateCtor(dateValue(value)))
            case 'RegExp': return keep(new RegExpCtor(regexpSource(value), regexpFlags(value)))
            case 'Error': {
                const out = keep(makeError(errorText(value.name), errorText(value.message)))
                if (typeof value.stack === 'string') defineHidden(out, 'stack', value.stack)
                if (getOwnPropertyDescriptor(value, 'cause') !== undefined) defineHidden(out, 'cause', each(value.cause))
                return out
            }
            default: return keep(fromBuffer(kind, viewBuffer(copyOf(value))))
        }
    }

    // --- Text encoding ---

    const utf8 = textTools.encode, utf8Into = textTools.encodeInto, fromUtf8 = textTools.decode
    const toBase64 = textTools.toBase64, fromBase64 = textTools.fromBase64
    /** A native function returns undefined for a result that is too long. */
    const checkLength = (text) => {
        if (text === undefined) throw new RangeErrorCtor('Invalid string length')
        return text
    }

    class TextEncoder {
        get encoding() { return 'utf-8' }
        encode(text = '') { return utf8(StringCtor(text)) }
        encodeInto(source, target) {
            const text = StringCtor(source)
            if (viewTag(target) !== 'Uint8Array') throw new TypeErrorCtor('The target must be a Uint8Array')
            const pair = utf8Into(text, target)
            return { read: pair[0], written: pair[1] }
        }
    }

    class TextDecoder {
        #fatal
        #ignoreBOM
        #started = false
        /** Bytes of a character that is not complete yet */
        #rest = undefined
        constructor(label = 'utf-8', options = undefined) {
            const name = lower(StringCtor(label))
            if (name !== 'utf-8' && name !== 'utf8' && name !== 'unicode-1-1-utf-8') {
                throw new RangeErrorCtor('The encoding "' + label + '" is not supported')
            }
            this.#fatal = !!(options && options.fatal)
            this.#ignoreBOM = !!(options && options.ignoreBOM)
        }
        get encoding() { return 'utf-8' }
        get fatal() { return this.#fatal }
        get ignoreBOM() { return this.#ignoreBOM }
        decode(input = undefined, options = undefined) {
            const stream = !!(options && options.stream)
            let bytes
            if (input === undefined) bytes = new Bytes(0)
            else if (viewTag(input) !== undefined) bytes = new Bytes(viewBuffer(input), viewOffset(input), viewBytes(input))
            else if (isPrototypeOf(DataViewCtor.prototype, input)) bytes = new Bytes(input.buffer, input.byteOffset, input.byteLength)
            else bytes = new Bytes(input, 0, bufferLength(input))
            if (this.#rest !== undefined) {
                const restLength = viewBytes(this.#rest), joined = new Bytes(restLength + viewBytes(bytes))
                setBytes(joined, this.#rest)
                setBytes(joined, bytes, restLength)
                bytes = joined
                this.#rest = undefined
            }
            const result = fromUtf8(bytes, this.#fatal, stream)
            if (result === null) {
                this.#started = false
                throw new TypeErrorCtor('The encoded data is not valid UTF-8')
            }
            let text = checkLength(result[0])
            if (text !== '' && !this.#started) {
                this.#started = true
                if (!this.#ignoreBOM && charCodeAt(text, 0) === 0xFEFF) text = slice(text, 1, text.length)
            }
            if (result[1] > 0) this.#rest = copyBytes(bytes, viewBytes(bytes) - result[1])
            if (!stream) this.#started = false
            return text
        }
    }

    function btoa(value) {
        const text = toBase64(StringCtor(value))
        if (text === null) throw makeError('InvalidCharacterError', 'The string contains characters outside of the Latin1 range')
        return checkLength(text)
    }
    function atob(value) {
        const text = fromBase64(StringCtor(value))
        if (text === null) throw makeError('InvalidCharacterError', 'The string is not correctly encoded')
        return text
    }

    // --- URLs. The host parses them; the parameters are kept here. ---

    const HEX = '0123456789ABCDEF'
    function encodeForm(text) {
        const bytes = utf8(text), length = viewBytes(bytes)
        let out = ''
        for (let i = 0; i < length; i++) {
            const b = bytes[i]
            if (b === 32) out += '+'
            else if (b >= 48 && b <= 57 || b >= 65 && b <= 90 || b >= 97 && b <= 122 || b === 42 || b === 45 || b === 46 || b === 95) out += fromCharCode(b)
            else out += '%' + HEX[b >> 4] + HEX[b & 15]
        }
        return out
    }
    const formDecoder = new TextDecoder('utf-8', { ignoreBOM: true })
    const decodeUtf8 = uncurry(TextDecoder.prototype.decode)
    const hexDigit = (text, i) => (i < text.length ? indexOf(HEX, fromCharCode(charCodeAt(text, i) & (charCodeAt(text, i) > 96 ? 223 : 255))) : -1)
    function decodeForm(text) {
        const raw = utf8(text), length = viewBytes(raw), bytes = new Bytes(length)
        if (indexOf(text, '%') < 0 && indexOf(text, '+') < 0) return decodeUtf8(formDecoder, raw)
        const ascii = (i) => (i < length ? fromCharCode(raw[i]) : '')
        let count = 0
        for (let i = 0; i < length; i++) {
            const high = raw[i] === 37 ? hexDigit(ascii(i + 1), 0) : -1, low = high < 0 ? -1 : hexDigit(ascii(i + 2), 0)
            if (low >= 0) { bytes[count++] = high << 4 | low; i += 2 }
            else bytes[count++] = raw[i] === 43 ? 32 : raw[i]
        }
        return decodeUtf8(formDecoder, copyBytes(bytes, 0, count))
    }

    let setParams, linkParams
    class URLSearchParams {
        /** [name, value] pairs */
        #pairs = []
        #changed = undefined
        static {
            setParams = (params, query) => { params.#pairs = URLSearchParams.#parse(query) }
            linkParams = (params, changed) => { params.#changed = changed }
        }
        static #parse(query) {
            const pairs = []
            let start = query[0] === '?' ? 1 : 0
            while (start <= query.length) {
                let end = indexOf(query, '&', start)
                if (end < 0) end = query.length
                if (end > start) {
                    const part = slice(query, start, end), at = indexOf(part, '=')
                    push(pairs, at < 0 ? [decodeForm(part), ''] : [decodeForm(slice(part, 0, at)), decodeForm(slice(part, at + 1, part.length))])
                }
                start = end + 1
            }
            return pairs
        }
        constructor(init = '') {
            const iterator = isObject(init) ? init[symIterator] : undefined
            if (!isObject(init)) {
                this.#pairs = URLSearchParams.#parse(StringCtor(init))
            } else if (iterator !== undefined && iterator !== null) {
                for (const item of init) { // observable
                    const pair = []
                    for (const part of item) push(pair, StringCtor(part)) // observable
                    if (pair.length !== 2) throw new TypeErrorCtor('Each query pair must have a name and a value')
                    push(this.#pairs, pair)
                }
            } else {
                const keys = ownKeys(init)
                for (let i = 0; i < keys.length; i++) {
                    const own = getOwnPropertyDescriptor(init, keys[i])
                    if (typeof keys[i] === 'string' && own.enumerable) push(this.#pairs, [keys[i], StringCtor(init[keys[i]])])
                }
            }
        }
        #update() {
            if (this.#changed !== undefined) this.#changed(this.#serialize())
        }
        #serialize() {
            let out = ''
            for (let i = 0; i < this.#pairs.length; i++) {
                out += (i ? '&' : '') + encodeForm(this.#pairs[i][0]) + '=' + encodeForm(this.#pairs[i][1])
            }
            return out
        }
        #filter(keep) {
            const kept = []
            for (let i = 0; i < this.#pairs.length; i++) if (keep(this.#pairs[i])) push(kept, this.#pairs[i])
            this.#pairs = kept
        }
        get size() { return this.#pairs.length }
        append(name, value) {
            push(this.#pairs, [StringCtor(name), StringCtor(value)])
            this.#update()
        }
        delete(name, value = undefined) {
            const key = StringCtor(name), text = value === undefined ? undefined : StringCtor(value)
            this.#filter((pair) => pair[0] !== key || text !== undefined && pair[1] !== text)
            this.#update()
        }
        get(name) {
            const key = StringCtor(name)
            for (let i = 0; i < this.#pairs.length; i++) if (this.#pairs[i][0] === key) return this.#pairs[i][1]
            return null
        }
        getAll(name) {
            const key = StringCtor(name), out = []
            for (let i = 0; i < this.#pairs.length; i++) if (this.#pairs[i][0] === key) push(out, this.#pairs[i][1])
            return out
        }
        has(name, value = undefined) {
            const key = StringCtor(name)
            for (let i = 0; i < this.#pairs.length; i++) {
                if (this.#pairs[i][0] === key && (value === undefined || this.#pairs[i][1] === StringCtor(value))) return true
            }
            return false
        }
        set(name, value) {
            const key = StringCtor(name), text = StringCtor(value)
            let found = false
            this.#filter((pair) => {
                if (pair[0] !== key) return true
                if (found) return false
                found = true
                pair[1] = text
                return true
            })
            if (!found) push(this.#pairs, [key, text])
            this.#update()
        }
        sort() {
            sort(this.#pairs, (a, b) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0))
            this.#update()
        }
        forEach(callback, self = undefined) {
            for (let i = 0; i < this.#pairs.length; i++) apply(callback, self, [this.#pairs[i][1], this.#pairs[i][0], this])
        }
        *entries() {
            for (let i = 0; i < this.#pairs.length; i++) yield [this.#pairs[i][0], this.#pairs[i][1]]
        }
        *keys() {
            for (let i = 0; i < this.#pairs.length; i++) yield this.#pairs[i][0]
        }
        *values() {
            for (let i = 0; i < this.#pairs.length; i++) yield this.#pairs[i][1]
        }
        toString() { return this.#serialize() }
        get [symTag]() { return 'URLSearchParams' }
    }
    defineHidden(URLSearchParams.prototype, symIterator, URLSearchParams.prototype.entries)

    const parseUrl = (input, base) =>
        send('["url",' + stringify(StringCtor(input)) + (base === undefined ? '' : ',' + stringify(StringCtor(base))) + ']')
    const changeUrl = (href, part, value) => send('["url-set",' + stringify(href) + ',"' + part + '",' + stringify(StringCtor(value)) + ']')
    class URL {
        #parts
        #params
        constructor(input, base = undefined) {
            const parts = parseUrl(input, base)
            if (parts === null) throw new TypeErrorCtor('Invalid URL')
            this.#parts = parts
            this.#params = new URLSearchParams(parts.search)
            linkParams(this.#params, (query) => { this.#parts = changeUrl(this.#parts.href, 'search', query) })
        }
        static canParse(input, base = undefined) { return parseUrl(input, base) !== null }
        static parse(input, base = undefined) { return parseUrl(input, base) === null ? null : new URL(input, base) }
        #set(part, value) {
            const parts = changeUrl(this.#parts.href, part, value)
            if (parts === null) throw new TypeErrorCtor('Invalid URL')
            this.#parts = parts
            setParams(this.#params, parts.search)
        }
        get href() { return this.#parts.href }
        set href(value) { this.#set('href', value) }
        get origin() { return this.#parts.origin }
        get protocol() { return this.#parts.protocol }
        set protocol(value) { this.#set('protocol', value) }
        get username() { return this.#parts.username }
        set username(value) { this.#set('username', value) }
        get password() { return this.#parts.password }
        set password(value) { this.#set('password', value) }
        get host() { return this.#parts.host }
        set host(value) { this.#set('host', value) }
        get hostname() { return this.#parts.hostname }
        set hostname(value) { this.#set('hostname', value) }
        get port() { return this.#parts.port }
        set port(value) { this.#set('port', value) }
        get pathname() { return this.#parts.pathname }
        set pathname(value) { this.#set('pathname', value) }
        get search() { return this.#parts.search }
        set search(value) { this.#set('search', value) }
        get hash() { return this.#parts.hash }
        set hash(value) { this.#set('hash', value) }
        get searchParams() { return this.#params }
        toString() { return this.#parts.href }
        toJSON() { return this.#parts.href }
        get [symTag]() { return 'URL' }
    }

    return [dispatch, loadModule]
})()
