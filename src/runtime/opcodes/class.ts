import { beginDecorators, decorateElement, decorations, type Decorators } from '../decorators'
import { FunctionTypes, OpCode } from "../../compiler"
import { privateFieldBrands, staticInitializers, instanceInitializers, initializeInstanceFields, bindInfo, defaultClassConstructors, Fields, formatFunctionName, functionDescriptors, getRealmIntrinsics, getRealmObject, realmFunction, markVmOwned } from "../shared"
import { OpcodeContextField, type RuntimeOpcodeContext } from "./types"

const isClassVmConstructible = (fn: any) => {
    const bound = bindInfo.get(fn)
    if (bound) {
        return isClassVmConstructible(bound[Fields.function])
    }

    const descriptor = functionDescriptors.get(fn)
    if (!descriptor) {
        if (typeof fn !== 'function') {
            return false
        }
        try {
            new (new Proxy(fn, {
                construct() {
                    return {}
                }
            }))()
            return true
        } catch {
            return false
        }
    }

    switch (descriptor[Fields.type]) {
        case FunctionTypes.FunctionDeclaration:
        case FunctionTypes.FunctionExpression:
        case FunctionTypes.Constructor:
        case FunctionTypes.DerivedConstructor:
            return true
        default:
            return false
    }
}

const installPrivateMember = (ctor: Function, isStatic: boolean, brand: WeakMap<object, unknown>, member: PropertyDescriptor) => {
    privateFieldBrands.set(brand, member)
    const install = (instance: object) => {
        if (brand.has(instance) || !Object.isExtensible(instance)) throw new TypeError('Cannot add private method')
        brand.set(instance, undefined)
    }
    if (isStatic) install(ctor)
    else {
        const list = instanceInitializers.get(ctor) ?? []
        // Private methods and accessors are installed before the first field.
        list.unshift(install)
        instanceInitializers.set(ctor, list)
    }
}

const runStaticInitializers = (ctor: Function, receiver: Function) => {
    const initializers = staticInitializers.get(ctor)!
    staticInitializers.delete(ctor)
    for (const initialize of initializers) initialize(receiver)
}

export const handleClassOpcode = (command: OpCode, ctx: RuntimeOpcodeContext): void => {
    switch (command) {
        case OpCode.CollectDecorators: {
            const isClass = ctx[OpcodeContextField.popCurrentFrameStack]()
            let count = ctx[OpcodeContextField.popCurrentFrameStack]<number>()
            const decorators: Decorators = []
            while (count--) {
                const fn = ctx[OpcodeContextField.popCurrentFrameStack]<Function>()
                decorators.push([ctx[OpcodeContextField.popCurrentFrameStack](), fn])
            }
            if (isClass) ctx[OpcodeContextField.pushCurrentFrameStack](decorators)
            else decorations.get(ctx[OpcodeContextField.peak]<Function>(ctx[OpcodeContextField.currentFrameStack]))!.pending = decorators
            break
        }
        case OpCode.BeginDecorators: {
            const named = ctx[OpcodeContextField.popCurrentFrameStack]()
            const ctor = ctx[OpcodeContextField.popCurrentFrameStack]<Function>()
            const key = named && ctx[OpcodeContextField.popCurrentFrameStack]()
            beginDecorators(ctx[OpcodeContextField.currentFrame][Fields.globalThis], ctor, ctx[OpcodeContextField.popCurrentFrameStack]())
            if (named) ctx[OpcodeContextField.pushCurrentFrameStack](key)
            ctx[OpcodeContextField.pushCurrentFrameStack](ctor)
            break
        }
        case OpCode.ApplyDecorators:
            ctx[OpcodeContextField.pushCurrentFrameStack](
                decorations.get(ctx[OpcodeContextField.peak]<Function>(ctx[OpcodeContextField.currentFrameStack]))!.apply()
            )
            break
        case OpCode.FinishDecorators: {
            const result = ctx[OpcodeContextField.popCurrentFrameStack]<Function>()
            const ctor = ctx[OpcodeContextField.popCurrentFrameStack]<Function>()
            runStaticInitializers(ctor, result)
            ctx[OpcodeContextField.pushCurrentFrameStack](decorations.get(ctor)!.finish())
            break
        }
        case OpCode.ToString: {
            const val = ctx[OpcodeContextField.popCurrentFrameStack]()
            ctx[OpcodeContextField.pushCurrentFrameStack](`${val as any}`)
            break
        }
        case OpCode.CreatePrivateName: {
            const name = ctx[OpcodeContextField.popCurrentFrameStack]<string>()
            const scope = ctx[OpcodeContextField.findScope](ctx[OpcodeContextField.currentFrame], name)!
            const brand = new WeakMap<object, unknown>()
            privateFieldBrands.set(brand, null)
            ctx[OpcodeContextField.initializeBindingValue](scope, name, brand)
            break
        }
        case OpCode.DefineDecoratedMethod:
        case OpCode.DefinePrivateMethod: {
            const isStatic = !!ctx[OpcodeContextField.popCurrentFrameStack]()
            const fn = ctx[OpcodeContextField.popCurrentFrameStack]<any>()
            const name = ctx[OpcodeContextField.popCurrentFrameStack]<string>()
            const ctor = ctx[OpcodeContextField.peak]<Function>(ctx[OpcodeContextField.currentFrameStack])
            const brand: WeakMap<object, unknown> | null = command === OpCode.DefinePrivateMethod
                ? ctx[OpcodeContextField.getValue](ctx[OpcodeContextField.currentFrame], '[' + name + ']') : null
            const descriptor = functionDescriptors.get(fn)!
            descriptor[Fields.homeObject] = isStatic ? ctor : ctor.prototype
            const existing = brand && privateFieldBrands.get(brand)
            const member: PropertyDescriptor = existing ?? {}
            if (descriptor[Fields.type] === FunctionTypes.GetAccessor) member.get = fn
            else if (descriptor[Fields.type] === FunctionTypes.SetAccessor) member.set = fn
            else member.value = fn
            const kind = descriptor[Fields.type] === FunctionTypes.GetAccessor ? 'getter'
                : descriptor[Fields.type] === FunctionTypes.SetAccessor ? 'setter' : 'method'
            if (!brand) {
                member.configurable = true
                if (kind === 'method') member.writable = true
            }
            decorateElement(ctor, name, kind, isStatic, brand, member)
            if (!brand || existing) break
            installPrivateMember(ctor, isStatic, brand, member)
            break
        }
        case OpCode.DefineAutoAccessor:
        case OpCode.DefineClassField: {
            const isStatic = !!ctx[OpcodeContextField.popCurrentFrameStack]()
            const initializer = ctx[OpcodeContextField.popCurrentFrameStack]<Function>()
            const isPrivate = ctx[OpcodeContextField.popCurrentFrameStack]()
            const name = ctx[OpcodeContextField.popCurrentFrameStack]<PropertyKey>()
            const ctor = ctx[OpcodeContextField.peak]<Function>(ctx[OpcodeContextField.currentFrameStack])
            const brand: WeakMap<object, unknown> | null = isPrivate
                ? ctx[OpcodeContextField.getValue](ctx[OpcodeContextField.currentFrame], name)
                : null
            functionDescriptors.get(initializer)![Fields.homeObject] = isStatic ? ctor : ctor.prototype
            const global = ctx[OpcodeContextField.currentFrame][Fields.globalThis]
            const fieldName = isPrivate ? String(name).slice(1, -1) : name
            let storage = brand
            let accessors: PropertyDescriptor | undefined
            if (command === OpCode.DefineAutoAccessor) {
                const slots = storage = new WeakMap<object, unknown>()
                accessors = Object.getOwnPropertyDescriptor({
                    get [fieldName]() {
                        if (!slots.has(this)) throw new TypeError('Invalid accessor receiver')
                        return slots.get(this)
                    },
                    set [fieldName](value: unknown) {
                        if (!slots.has(this)) throw new TypeError('Invalid accessor receiver')
                        slots.set(this, value)
                    }
                }, fieldName)!
                realmFunction(global, accessors.get!)
                realmFunction(global, accessors.set!)
                accessors.enumerable = false
                if (brand) installPrivateMember(ctor, isStatic, brand, accessors)
                else Object.defineProperty(isStatic ? ctor : ctor.prototype, name, accessors)
            }
            const hooks = decorateElement(ctor, fieldName, accessors ? 'accessor' : 'field', isStatic, brand, accessors ?? {})
            const initialize = (instance: object) => {
                let value = Reflect.apply(initializer, instance, [fieldName])
                if (hooks) for (const fn of hooks.transforms) value = Reflect.apply(fn, instance, [value])
                if (storage) {
                    if (storage.has(instance) || !Object.isExtensible(instance)) throw new TypeError('Cannot add private field')
                    storage.set(instance, value)
                } else {
                    getRealmIntrinsics(global).defineProperty(instance, name, { value, writable: true, enumerable: true, configurable: true })
                }
                if (hooks) for (const fn of hooks.extras) Reflect.apply(fn, instance, [])
            }
            const registry = isStatic ? staticInitializers : instanceInitializers
            const list = registry.get(ctor) ?? []
            list.push(initialize)
            registry.set(ctor, list)
            break
        }
        case OpCode.DefineStaticBlock: {
            const block = ctx[OpcodeContextField.popCurrentFrameStack]<Function>()
            const ctor = ctx[OpcodeContextField.peak]<Function>(ctx[OpcodeContextField.currentFrameStack])
            functionDescriptors.get(block)![Fields.homeObject] = ctor
            const list = staticInitializers.get(ctor) ?? []
            list.push(receiver => Reflect.apply(block, receiver, []))
            staticInitializers.set(ctor, list)
            break
        }
        case OpCode.InitializeStaticElements: {
            const ctor = ctx[OpcodeContextField.peak]<Function>(ctx[OpcodeContextField.currentFrameStack])
            runStaticInitializers(ctor, ctor)
            break
        }
        case OpCode.CreateClass: {
            const name = ctx[OpcodeContextField.popCurrentFrameStack]<PropertyKey | undefined>()
            const superClass = ctx[OpcodeContextField.popCurrentFrameStack]<any>()
            const ctorFn = ctx[OpcodeContextField.popCurrentFrameStack]<any>()
            // A class that extends `undefined` has a derived constructor, or `null` in place of a constructor
            const hasHeritage = superClass !== undefined
                || ctorFn === null
                || functionDescriptors.get(ctorFn)?.[Fields.type] === FunctionTypes.DerivedConstructor
            const vmGlobal = ctx[OpcodeContextField.currentFrame][Fields.globalThis]
            const className = formatFunctionName(
                name === undefined
                    ? ctx[OpcodeContextField.peak]<PropertyKey>(ctx[OpcodeContextField.currentFrameStack])
                    : name
            )

            let classFn: any
            if (ctorFn === undefined || ctorFn === null) {
                if (hasHeritage) {
                    classFn = function (this: any, ...args: any[]) {
                        if (!new.target) {
                            throw new TypeError('Class constructor cannot be invoked without new')
                        }
                        const instance = getRealmIntrinsics(vmGlobal).construct(superClass, args, new.target)
                        initializeInstanceFields(classFn, instance)
                        return instance
                    }
                } else {
                    classFn = function (this: object) {
                        if (!new.target) {
                            throw new TypeError('Class constructor cannot be invoked without new')
                        }
                        initializeInstanceFields(classFn, this)
                    }
                }
                Object.defineProperty(classFn, 'name', { value: className, configurable: true })
                markVmOwned(classFn)
                defaultClassConstructors.set(classFn, {
                    name: className,
                    ...(hasHeritage ? { superClass } : {}),
                })
            } else {
                classFn = ctorFn
            }

            let prototypeParent: object | null = getRealmObject(vmGlobal).prototype
            let constructorParent = getRealmIntrinsics(vmGlobal).Function.prototype
            if (hasHeritage) {
                if (superClass === null) {
                    prototypeParent = null
                } else {
                    if (!isClassVmConstructible(superClass)) {
                        throw new TypeError('Class extends value is not a constructor or null')
                    }
                    prototypeParent = superClass.prototype
                    if (
                        prototypeParent !== null
                        && (typeof prototypeParent !== 'object' && typeof prototypeParent !== 'function')
                    ) {
                        throw new TypeError('Class extends value has invalid prototype property')
                    }
                    constructorParent = superClass
                }
            }

            if (Object.getPrototypeOf(classFn) !== constructorParent) {
                Object.setPrototypeOf(classFn, constructorParent)
            }

            const classPrototype = markVmOwned(Object.create(prototypeParent))
            Object.defineProperty(classPrototype, 'constructor', {
                value: classFn,
                writable: true,
                configurable: true,
                enumerable: false,
            })
            Object.defineProperty(classFn, 'prototype', {
                value: classPrototype,
                writable: false,
                configurable: false,
                enumerable: false,
            })

            const descriptor = functionDescriptors.get(classFn)
            if (descriptor) {
                descriptor[Fields.homeObject] = classFn.prototype
            }

            ctx[OpcodeContextField.pushCurrentFrameStack](classFn)
        }
            break
        case OpCode.DefineMethod: {
            const enumerable = !!ctx[OpcodeContextField.popCurrentFrameStack]()
            const fn = ctx[OpcodeContextField.popCurrentFrameStack]()
            const name = ctx[OpcodeContextField.popCurrentFrameStack]<PropertyKey>()
            const obj = ctx[OpcodeContextField.popCurrentFrameStack]<Record<PropertyKey, any>>()
            const descriptor = functionDescriptors.get(fn)
            if (descriptor) {
                descriptor[Fields.homeObject] = obj
            }

            Object.defineProperty(obj, name, {
                value: fn,
                writable: true,
                configurable: true,
                enumerable,
            })

            ctx[OpcodeContextField.pushCurrentFrameStack](obj)
        }
            break
        case OpCode.DefineGetter: {
            const enumerable = !!ctx[OpcodeContextField.popCurrentFrameStack]()
            const fn = ctx[OpcodeContextField.popCurrentFrameStack]()
            const name = ctx[OpcodeContextField.popCurrentFrameStack]<PropertyKey>()
            const obj = ctx[OpcodeContextField.popCurrentFrameStack]<Record<PropertyKey, any>>()
            const fnDescriptor = functionDescriptors.get(fn)
            if (fnDescriptor) {
                fnDescriptor[Fields.homeObject] = obj
            }

            const existing = Object.getOwnPropertyDescriptor(obj, name) || {}
            Object.defineProperty(obj, name, {
                get: fn as () => any,
                set: existing.set,
                configurable: true,
                enumerable,
            })

            ctx[OpcodeContextField.pushCurrentFrameStack](obj)
        }
            break
        case OpCode.DefineSetter: {
            const enumerable = !!ctx[OpcodeContextField.popCurrentFrameStack]()
            const fn = ctx[OpcodeContextField.popCurrentFrameStack]()
            const name = ctx[OpcodeContextField.popCurrentFrameStack]<PropertyKey>()
            const obj = ctx[OpcodeContextField.popCurrentFrameStack]<Record<PropertyKey, any>>()
            const fnDescriptor = functionDescriptors.get(fn)
            if (fnDescriptor) {
                fnDescriptor[Fields.homeObject] = obj
            }

            const existing = Object.getOwnPropertyDescriptor(obj, name) || {}
            Object.defineProperty(obj, name, {
                get: existing.get,
                set: fn as (v: any) => void,
                configurable: true,
                enumerable,
            })

            ctx[OpcodeContextField.pushCurrentFrameStack](obj)
        }
            break
    }
}
