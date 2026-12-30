/**
 * One end of an object bridge. The same function runs on both sides: the host calls it, and the guest runs its source
 * text. So it may only use its parameters and the standard built-ins.
 *
 * Primitives are copied. Of an object, function or unique symbol only a number is sent, and the other side makes a
 * proxy for it whose traps send every operation back. The same object always gives the same proxy, and a proxy that is
 * sent back arrives as the original.
 *
 * Messages are JSON text, since a string crosses faster than a list does. Values are primitives, or arrays:
 *   ["new", id, kind, description]   an object of the sender
 *   ["yours", id]                    an object of the receiver
 *   ["well-known", name], ["registered", key]   symbols that both sides have
 *   ["undefined"], ["number", text], ["bigint", text]   what JSON lacks
 *
 * Guest code can replace all built-ins, so this file keeps the ones it uses, and avoids spread, destructuring of
 * arrays, `for-of` and assignments to array elements.
 *
 * @param root what the other side gets as `remoteRoot`
 * @param send delivers a text to `receive` of the other side, and returns what that returns
 * @param createUncheckedProxy as in `__host__`. Without it the proxies obey the rules that `Proxy` checks.
 * @param markHTMLDDA as in `__host__`
 */
module.exports = function createEndpoint(root, send, createUncheckedProxy, markHTMLDDA) {
    'use strict'

    const {
        apply, construct, get, set, has, deleteProperty, defineProperty, getOwnPropertyDescriptor, ownKeys,
        getPrototypeOf, setPrototypeOf, isExtensible, preventExtensions,
    } = Reflect
    const { isArray } = Array, { hasOwn, is } = Object, ProxyCtor = Proxy, WeakRefCtor = WeakRef, TypeErrorCtor = TypeError
    const { parse, stringify } = JSON, StringCtor = String, NumberCtor = Number, BigIntCtor = BigInt
    const symbolFor = Symbol.for, keyFor = Symbol.keyFor
    const uncurry = f => (self, ...args) => apply(f, self, args)
    const bind = uncurry(Function.prototype.bind), then = uncurry(Promise.prototype.then)
    const deref = uncurry(WeakRef.prototype.deref), register = uncurry(FinalizationRegistry.prototype.register)
    const weakGet = uncurry(WeakMap.prototype.get), weakSet = uncurry(WeakMap.prototype.set), weakDelete = uncurry(WeakMap.prototype.delete)
    const descriptionOf = uncurry(getOwnPropertyDescriptor(Symbol.prototype, 'description').get)
    const resolved = Promise.resolve()

    const push = (list, value) => {
        defineProperty(list, list.length, { __proto__: null, value, writable: true, enumerable: true, configurable: true })
    }
    const decodeList = list => {
        const out = []
        for (let i = 0; i < list.length; i++) push(out, decode(list[i]))
        return out
    }
    const encodeList = list => {
        let out = '['
        for (let i = 0; i < list.length; i++) out += (i === 0 ? '' : ',') + encode(list[i])
        return out + ']'
    }

    const wellKnown = { __proto__: null }
    {
        const names = ownKeys(Symbol)
        for (let i = 0; i < names.length; i++) {
            const symbol = Symbol[names[i]]
            if (typeof symbol === 'symbol') { wellKnown[names[i]] = symbol; wellKnown[symbol] = names[i] }
        }
    }

    // --- Objects of this side ---

    /** id -> { value, sent }, where `sent` counts how often the other side got the id and has not given it back */
    const mine = { __proto__: null, 0: { value: root, sent: Infinity } }
    const myIds = new WeakMap()
    weakSet(myIds, root, 0)
    let nextId = 1

    function isConstructor(f) {
        try {
            // Runs neither the function nor a getter of it
            new (new ProxyCtor(f, { __proto__: null, construct: () => ({}) }))()
            return true
        } catch { return false }
    }

    function kindOf(value) {
        switch (typeof value) {
            case 'function': return isConstructor(value) ? 'constructor' : 'function'
            case 'symbol': return 'symbol'
            case 'undefined': return 'htmldda'
        }
        return isArray(value) ? 'array' : 'object'
    }

    /** The value as JSON text */
    function encode(value) {
        if (value === null) return 'null'
        switch (typeof value) {
            case 'string': return stringify(value)
            case 'boolean': return value ? 'true' : 'false'
            case 'number':
                if (value - value === 0 && !is(value, -0)) return StringCtor(value)
                return '["number","' + (is(value, -0) ? '-0' : StringCtor(value)) + '"]'
            case 'bigint': return '["bigint","' + StringCtor(value) + '"]'
            // `document.all` has this type, but is not undefined
            case 'undefined': if (value === undefined) return '["undefined"]'; break
            case 'symbol': {
                const key = keyFor(value)
                if (key !== undefined) return '["registered",' + stringify(key) + ']'
                if (wellKnown[value] !== undefined) return '["well-known","' + wellKnown[value] + '"]'
            }
        }
        const theirId = weakGet(theirIds, value)
        if (theirId !== undefined) return '["yours",' + theirId + ']'
        let id = weakGet(myIds, value)
        if (id === undefined) {
            id = nextId++
            weakSet(myIds, value, id)
            mine[id] = { value, sent: 0 }
        }
        mine[id].sent++
        const kind = kindOf(value)
        return '["new",' + id + ',"' + kind + '"' + (kind === 'symbol' ? ',' + encode(descriptionOf(value)) : '') + ']'
    }

    function decode(node) {
        if (!isArray(node)) return node
        switch (node[0]) {
            case 'new': return proxyFor(node[1], node[2], decode(node[3]))
            case 'yours': return find(node[1])
            case 'well-known': return wellKnown[node[1]]
            case 'registered': return symbolFor(node[1])
            case 'undefined': return undefined
            case 'number': return NumberCtor(node[1])
            case 'bigint': return BigIntCtor(node[1])
        }
        throw new TypeErrorCtor('Malformed value from the other side')
    }

    function find(id) {
        const entry = mine[id]
        if (entry === undefined) throw new TypeErrorCtor('The other side used an object that it does not have')
        return entry.value
    }

    const FIELDS = ['value', 'writable', 'get', 'set', 'enumerable', 'configurable']
    /** Only the fields that are there, since a missing one means "do not change" */
    function encodeDescriptor(descriptor) {
        if (descriptor === undefined) return 'null'
        let out = ''
        for (let i = 0; i < FIELDS.length; i++) {
            if (hasOwn(descriptor, FIELDS[i])) out += (out === '' ? '"' : ',"') + FIELDS[i] + '",' + encode(descriptor[FIELDS[i]])
        }
        return '[' + out + ']'
    }
    function decodeDescriptor(node) {
        if (node === null) return undefined
        const out = { __proto__: null }
        for (let i = 0; i < node.length; i += 2) out[node[i]] = decode(node[i + 1])
        return out
    }

    /** Do what a trap of the other side asks for. */
    function perform(message) {
        const type = message[0], a = message[2], b = message[3], c = message[4]
        if (type === 'drop') {
            for (let i = 1; i < message.length; i += 2) {
                const entry = mine[message[i]]
                if (entry === undefined || (entry.sent -= message[i + 1]) > 0) continue
                delete mine[message[i]]
                weakDelete(myIds, entry.value)
            }
            return 'null'
        }
        const object = find(message[1])
        switch (type) {
            // Without a receiver it is the object itself
            case 'get': return encode(get(object, decode(a), message.length > 3 ? decode(b) : object))
            case 'set': return encode(set(object, decode(a), decode(b), message.length > 4 ? decode(c) : object))
            case 'has': return encode(has(object, decode(a)))
            case 'delete': return encode(deleteProperty(object, decode(a)))
            case 'define': return encode(defineProperty(object, decode(a), decodeDescriptor(b)))
            case 'describe': return encodeDescriptor(getOwnPropertyDescriptor(object, decode(a)))
            case 'keys': return encodeList(ownKeys(object))
            case 'getPrototype': return encode(getPrototypeOf(object))
            case 'setPrototype': return encode(setPrototypeOf(object, decode(a)))
            case 'isExtensible': return encode(isExtensible(object))
            case 'preventExtensions': return encode(preventExtensions(object))
            case 'call': return encode(apply(object, decode(a), decodeList(b)))
            case 'construct': return encode(construct(object, decodeList(a), decode(b)))
        }
        throw new TypeErrorCtor('Malformed message from the other side')
    }

    function receive(text) {
        try {
            return '[true,' + perform(parse(text)) + ']'
        } catch (error) {
            return '[false,' + encode(error) + ']'
        }
    }

    // --- Objects of the other side ---

    /** id -> { id, ref, received } */
    const theirs = { __proto__: null }
    /** The id for a proxy, and for the target of a proxy */
    const theirIds = new WeakMap(), targetIds = new WeakMap()

    let dropped = []
    const registry = new FinalizationRegistry(entry => {
        if (theirs[entry.id] === entry) delete theirs[entry.id]
        push(dropped, entry.id)
        push(dropped, entry.received)
        if (dropped.length === 2) then(resolved, sendDropped)
    })
    function sendDropped() {
        let message = '["drop"'
        for (let i = 0; i < dropped.length; i++) message += ',' + dropped[i]
        try {
            send(message + ']')
            dropped = []
        } catch { /* The other side is busy. They are sent along with the next ones. */ }
    }

    /** `rest` is JSON text that starts with a comma, or empty. */
    function request(type, target, rest) {
        const answer = parse(send('["' + type + '",' + idOf(target) + rest + ']'))
        if (answer[0]) return answer[1]
        throw decode(answer[1])
    }

    function proxyFor(id, kind, description) {
        const known = theirs[id]
        if (known !== undefined) {
            const value = deref(known.ref)
            if (value !== undefined) {
                known.received++
                return value
            }
        }
        const value = kind === 'symbol' ? Symbol(description) : createProxy(id, kind)
        const entry = { __proto__: null, id, ref: new WeakRefCtor(value), received: 1 }
        theirs[id] = entry
        weakSet(theirIds, value, id)
        register(registry, value, entry)
        return value
    }

    function createProxy(id, kind) {
        // `Array.isArray`, `typeof` and whether `new` works depend on the target. A bound function has no `prototype`.
        const target = kind === 'array' ? []
            : kind === 'constructor' ? bind(function () {})
            : kind === 'function' || kind === 'htmldda' ? () => {}
            : {}
        if (typeof target === 'function') { delete target.name; delete target.length }
        weakSet(targetIds, target, id)
        if (createUncheckedProxy === undefined) return new ProxyCtor(target, checkedHandler)
        const proxy = createUncheckedProxy(target, handler)
        if (kind === 'htmldda') markHTMLDDA(proxy)
        return proxy
    }

    const idOf = target => weakGet(targetIds, target)
    /** Only a receiver other than the proxy itself is sent, such as an object that inherits from it. */
    const receiverFor = (target, receiver) => (weakGet(theirIds, receiver) === idOf(target) ? '' : ',' + encode(receiver))

    const handler = {
        __proto__: null,
        get: (target, key, receiver) => decode(request('get', target, ',' + encode(key) + receiverFor(target, receiver))),
        set: (target, key, value, receiver) => request('set', target, ',' + encode(key) + ',' + encode(value) + receiverFor(target, receiver)),
        has: (target, key) => request('has', target, ',' + encode(key)),
        deleteProperty: (target, key) => request('delete', target, ',' + encode(key)),
        defineProperty: (target, key, descriptor) => request('define', target, ',' + encode(key) + ',' + encodeDescriptor(descriptor)),
        getOwnPropertyDescriptor: (target, key) => decodeDescriptor(request('describe', target, ',' + encode(key))),
        ownKeys: target => decodeList(request('keys', target, '')),
        getPrototypeOf: target => decode(request('getPrototype', target, '')),
        setPrototypeOf: (target, proto) => request('setPrototype', target, ',' + encode(proto)),
        isExtensible: target => request('isExtensible', target, ''),
        preventExtensions: target => request('preventExtensions', target, ''),
        apply: (target, self, args) => decode(request('call', target, ',' + encode(self) + ',' + encodeList(args))),
        construct: (target, args, newTarget) => decode(request('construct', target, ',' + encodeList(args) + ',' + encode(newTarget))),
    }

    // --- For `Proxy`, which compares the results with the target. So the target has to follow the real object. ---

    /** Copy a property that the checks need to see, or remove one that is gone. */
    function follow(target, key, descriptor) {
        if (descriptor === undefined) deleteProperty(target, key)
        else if (!descriptor.configurable || !isExtensible(target)) defineProperty(target, key, descriptor)
        return descriptor
    }
    function followAll(target) {
        const keys = handler.ownKeys(target)
        for (let i = 0; i < keys.length; i++) defineProperty(target, keys[i], handler.getOwnPropertyDescriptor(target, keys[i]))
        setPrototypeOf(target, handler.getPrototypeOf(target))
        preventExtensions(target)
    }
    const checkedHandler = {
        __proto__: handler,
        has(target, key) {
            const found = handler.has(target, key)
            if (!found) deleteProperty(target, key)
            return found
        },
        deleteProperty: (target, key) => handler.deleteProperty(target, key) && deleteProperty(target, key),
        defineProperty(target, key, descriptor) {
            const done = handler.defineProperty(target, key, descriptor)
            if (done) follow(target, key, handler.getOwnPropertyDescriptor(target, key))
            return done
        },
        getOwnPropertyDescriptor: (target, key) => follow(target, key, handler.getOwnPropertyDescriptor(target, key)),
        ownKeys(target) {
            const keys = handler.ownKeys(target)
            if (!isExtensible(target)) {
                const old = ownKeys(target)
                for (let i = 0; i < old.length; i++) {
                    let found = false
                    for (let j = 0; j < keys.length; j++) if (is(keys[j], old[i])) found = true
                    if (!found) deleteProperty(target, old[i])
                }
            }
            return keys
        },
        isExtensible(target) {
            const result = handler.isExtensible(target)
            if (!result && isExtensible(target)) followAll(target)
            return result
        },
        preventExtensions(target) {
            const done = handler.preventExtensions(target)
            if (done && isExtensible(target)) followAll(target)
            return done
        },
    }

    return {
        __proto__: null,
        receive,
        remoteRoot: proxyFor(0, 'object'),
        /** How many objects each side keeps for the other, for tests */
        sizes: () => ({ mine: ownKeys(mine).length, theirs: ownKeys(theirs).length }),
    }
}
