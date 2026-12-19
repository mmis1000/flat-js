import { getRealmIntrinsics, realmFunction, realmRecord, instanceInitializers, staticInitializers, privateFieldBrands } from './shared'

export type Decorators = [unknown, Function][]
type ElementKind = 'method' | 'getter' | 'setter' | 'field' | 'accessor'
type Decoration = {
    global: object
    pending: Decorators
    elements: Array<Array<() => void>>
    methods: Function[][]
    apply: () => Function
    finish: () => Function
    metadata: object | undefined
}
export const decorations = new WeakMap<Function, Decoration>()

const callableDecoratorResult = (value: unknown): Function => {
    if (typeof value !== 'function') throw new TypeError('Expected a function')
    return value
}

const invokeDecorator = (global: object, [receiver, decorator]: [unknown, Function], value: unknown, context: object, extras: Function[]) => {
    let active = true
    try {
        const argument = realmRecord(global, {
            ...context,
            addInitializer(fn: Function) {
                if (!active) throw new TypeError('Decorator has already returned')
                extras.push(callableDecoratorResult(fn))
            },
        })
        realmFunction(global, argument.addInitializer)
        return getRealmIntrinsics(global).apply(decorator, receiver, [value, argument])
    } finally {
        active = false
    }
}

export const beginDecorators = (global: object, ctor: Function, decorators: Decorators) => {
    let result = ctor
    const name = ctor.name
    const extras: Function[] = []
    const methods: Function[][] = [[], []]
    const elements: Decoration['elements'] = [[], [], [], []]
    const metadata = Symbol.metadata ? Object.create(Object.getPrototypeOf(ctor)?.[Symbol.metadata] ?? null) : undefined
    for (const [i, registry] of [instanceInitializers, staticInitializers].entries()) {
        const callbacks = methods[i]
        registry.set(ctor, [receiver => {
            for (const fn of callbacks) Reflect.apply(fn, receiver, [])
        }])
    }
    decorations.set(ctor, {
        global, metadata, methods, elements, pending: [],
        apply() {
            for (const group of elements) for (const apply of group) apply()
            for (const decorator of decorators) {
                const next = invokeDecorator(global, decorator, result, { kind: 'class', name, metadata }, extras)
                if (next !== undefined) result = callableDecoratorResult(next)
            }
            if (metadata) Object.defineProperty(result, Symbol.metadata, { value: metadata, writable: true, configurable: true })
            return result
        },
        finish() {
            decorations.delete(ctor)
            for (const fn of extras) Reflect.apply(fn, result, [])
            return result
        },
    })
}

export const decorateElement = (ctor: Function, name: PropertyKey, kind: ElementKind, isStatic: boolean,
    brand: WeakMap<object, unknown> | null, descriptor: PropertyDescriptor) => {
    const state = decorations.get(ctor)
    if (!state?.pending.length) return
    const decorators = state.pending
    state.pending = []
    const field = kind === 'field' || kind === 'accessor'
    const extras = field ? [] : state.methods[Number(isStatic)]
    const transforms: Function[] = []
    const access = {
        has(obj: object) {
            if (!brand) return name in obj
            if (Object(obj) !== obj) throw new TypeError('Expected an object')
            return brand.has(obj)
        },
        ...(kind === 'setter' ? {} : {
            get(obj: any) {
                if (!brand) return obj[name]
                if (!brand.has(obj)) throw new TypeError('Invalid private receiver')
                if (kind === 'field') return brand.get(obj)
                const member = privateFieldBrands.get(brand)!
                return kind === 'method' ? member.value : Reflect.apply(member.get!, obj, [])
            }
        }),
        ...(field || kind === 'setter' ? {
            set(obj: any, value: unknown) {
                if (!brand) obj[name] = value
                else if (!brand.has(obj)) throw new TypeError('Invalid private receiver')
                else if (kind === 'field') brand.set(obj, value)
                else Reflect.apply(privateFieldBrands.get(brand)!.set!, obj, [value])
            }
        } : {}),
    }
    const global = state.global
    for (const key of Object.keys(access)) realmFunction(global, Reflect.get(access, key))
    // Static and instance methods precede static and instance fields.
    state.elements[(field ? 2 : 0) + (isStatic ? 0 : 1)].push(() => {
        const key = kind === 'getter' ? 'get' : kind === 'setter' ? 'set' : 'value'
        for (const decorator of decorators) {
            const input = kind === 'accessor' ? realmRecord(global, { get: descriptor.get, set: descriptor.set }) : descriptor[key]
            const next = invokeDecorator(global, decorator, input, {
                kind, name, static: isStatic, private: !!brand, access: realmRecord(global, { ...access }), metadata: state.metadata,
            }, extras)
            if (next === undefined) continue
            if (kind === 'accessor') {
                if (next === null || typeof next !== 'object') throw new TypeError('Expected an accessor object')
                const { get, set, init } = next
                if (get !== undefined) descriptor.get = callableDecoratorResult(get) as () => unknown
                if (set !== undefined) descriptor.set = callableDecoratorResult(set) as (value: unknown) => void
                if (init !== undefined) transforms.unshift(callableDecoratorResult(init))
            } else if (field) transforms.unshift(callableDecoratorResult(next))
            else descriptor[key] = callableDecoratorResult(next)
        }
        if (!brand && kind !== 'field') Object.defineProperty(isStatic ? ctor : ctor.prototype, name, descriptor)
    })
    return { transforms, extras }
}
