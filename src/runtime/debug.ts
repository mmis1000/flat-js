import { SpecialVariable, STATIC_SLOT_NAMELESS } from "../compiler/shared"
import { Fields, getScopeInternal, privateFieldBrands, SCOPE_DEBUG_PTR, SCOPE_FLAGS, SCOPE_STATIC_SLOTS, SCOPE_STATIC_STORE, TDZ_VALUE, type Scope, type ScopeDebugEntry } from "./shared"

export const isRuntimeInternalKey = (key: string | symbol) =>
    key === SCOPE_FLAGS
    || key === SCOPE_STATIC_SLOTS
    || key === SCOPE_STATIC_STORE
    || key === SCOPE_DEBUG_PTR

export const getScopeDebugPtr = (scope: Scope) =>
    getScopeInternal(scope)[SCOPE_DEBUG_PTR]

const hasScopeBindingForDebug = (scope: Scope, name: string) => {
    const internal = getScopeInternal(scope)
    return internal[SCOPE_STATIC_SLOTS]?.[name] !== undefined
        || internal[SCOPE_FLAGS]?.[name] !== undefined
        || name in scope
}

export const getScopeDebugNames = (scope: Scope, debugNames: readonly string[] = []) => {
    const names: string[] = []
    const seen = new Set<string>()
    const moduleEnvironment = Object.hasOwn(scope, SpecialVariable.ImportMeta)
    const push = (name: string) => {
        // Skip the graph and loader hooks before reading any binding values.
        if (name === SpecialVariable.ModuleRoots) return
        if (moduleEnvironment && (
            name === SpecialVariable.This || name === SpecialVariable.ImportMeta
            || name === SpecialVariable.DynamicImport || name === SpecialVariable.ImportSource
            || name === SpecialVariable.ImportDefer
        )) return
        if (!seen.has(name) && hasScopeBindingForDebug(scope, name)) {
            seen.add(name)
            names.push(name)
        }
    }

    for (const name of debugNames) {
        push(name)
    }
    for (const key of Reflect.ownKeys(scope)) {
        if (typeof key === 'string' && !isRuntimeInternalKey(key)) {
            push(key)
        }
    }
    return names
}

const readScopeBindingValueForDebug = (scope: Scope, name: string) => {
    const internal = getScopeInternal(scope)
    const slotIndex = internal[SCOPE_STATIC_SLOTS]?.[name]
    const value = slotIndex !== undefined
        ? internal[SCOPE_STATIC_STORE]?.[Fields.values][slotIndex]
        : scope[name]
    if (value === TDZ_VALUE) {
        throw new ReferenceError(`Cannot access '${name}' before initialization`)
    }
    return value
}

/**
 * The options that code has to be compiled with to run in the scopes of a paused frame: the names and the syntax that its class or
 * function gives it, such as `#private`, `super.x` and `new.target`
 */
export const frameCompileOptions = (scopes: readonly Scope[]) => {
    const find = (name: string) => scopes.findLast(scope => hasScopeBindingForDebug(scope, name))
    const initializer = find(SpecialVariable.This)
    return {
        evalMode: true,
        allowDirectEvalNewTarget: find(SpecialVariable.NewTarget) !== undefined,
        allowDirectEvalSuperProperty: find(SpecialVariable.SuperHomeObject) !== undefined,
        allowDirectEvalSuperCall: initializer !== undefined && hasScopeBindingForDebug(initializer, SpecialVariable.InitializerOwner),
        inClassInitializer: initializer !== undefined && hasScopeBindingForDebug(initializer, SpecialVariable.FieldName),
        hasPrivateName(name: string) {
            const scope = find('[' + name + ']')
            return scope !== undefined && privateFieldBrands.has(readScopeBindingValueForDebug(scope, '[' + name + ']') as object)
        },
    }
}

export const getScopeDebugEntries = (scope: Scope, debugNames: readonly string[] = []): ScopeDebugEntry[] =>
    getScopeDebugNames(scope, debugNames).map((name): ScopeDebugEntry => {
        try {
            return [name, readScopeBindingValueForDebug(scope, name), false]
        } catch (err) {
            return [name, String(err), true]
        }
    })

export const materializeScopeStaticBindings = (scope: Scope) => {
    const store = getScopeInternal(scope)[SCOPE_STATIC_STORE]
    if (store == null) {
        return () => {}
    }

    const previousDescriptors: Array<[string, PropertyDescriptor | undefined]> = []
    for (let index = 0; index < store[Fields.names].length; index++) {
        const name = store[Fields.names][index]!
        if (name !== STATIC_SLOT_NAMELESS) {
            previousDescriptors.push([name, Reflect.getOwnPropertyDescriptor(scope, name)])
            Reflect.defineProperty(scope, name, {
                configurable: true,
                enumerable: true,
                get() {
                    const value = store[Fields.values][index]
                    if (value === TDZ_VALUE) {
                        throw new ReferenceError(`Cannot access '${name}' before initialization`)
                    }
                    return value
                },
                set(value) {
                    store[Fields.values][index] = value
                },
            })
        }
    }
    return () => {
        for (let index = previousDescriptors.length - 1; index >= 0; index--) {
            const [name, descriptor] = previousDescriptors[index]
            if (descriptor) {
                Reflect.defineProperty(scope, name, descriptor)
            } else {
                Reflect.deleteProperty(scope, name)
            }
        }
    }
}
