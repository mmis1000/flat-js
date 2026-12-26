<template>
    <div class="debugger-value">
        <span v-if="displayKey !== null" class="key">{{ displayKey }}:</span>
        <span v-if="type === 'error'" class="error">{{serialized}}</span>
        <span v-if="type === 'number'" class="number">{{serialized}}</span>
        <span v-if="type === 'string'" class="string">{{serialized}}</span>
        <span v-if="type === 'boolean'" class="boolean">{{serialized}}</span>
        <span v-if="type === 'null'" class="null">{{serialized}}</span>
        <span v-if="type === 'undefined'" class="undefined">{{serialized}}</span>
        <button v-if="type === 'object'" type="button" class="object" :aria-expanded="expand" @click="expand = !expand">
            {{serialized}} {{ expand ? '[-] Collapse' : '[+] Expand' }}
        </button>
        <button v-if="type === 'function'" type="button" class="function" :aria-expanded="expand" @click="expand = !expand">
            {{serialized}} {{ expand ? '[-] Collapse' : '[+] Expand' }}
        </button>
        <div v-if="expand" class="properties">
            <div v-for="entry of childEntries" :key="JSON.stringify([entry[0], entry[1]])" :key1="JSON.stringify([entry[0], entry[1]])">
                <debugger-value :isError="entry[0] === EntryType.stringKeyError || entry[0] === EntryType.symbolKeyError" :refreshKey="refreshKey" :displayKey="String(entry[1])" :value="entry[2]" />
            </div>
        </div>
    </div>
</template>

<script lang="ts">
import { defineComponent } from 'vue'
import { getScopeDebugEntries, isRuntimeInternalKey } from '../../src/runtime'

export enum EntryType {
    stringKeyProp,
    stringKeyGetSet,
    stringKeyError,
    symbolKeyProp,
    symbolKeyGetSet,
    symbolKeyError,
    prototype
}

export default defineComponent({
    name: 'DebuggerValue',
    props: {
        initialExpand: {
            type: Boolean,
            default: false
        },
        isError: {
            type: Boolean,
            default: false
        },
        displayKey: {
            type: String,
            default: null
        },
        forcedProp: {
            type: Boolean,
            default: false
        },
        scopeValue: {
            type: Boolean,
            default: false
        },
        scopeDebugNames: {
            type: Array as () => string[],
            default: () => []
        },
        refreshKey: {
            type: Number,
            default: 0
        },
        value: {}
    },
    data () {
        return {
            expand: this.initialExpand,
            EntryType
        }
    },
    computed: {
        type (): string {
            this.refreshKey
            return this.isError ? 'error' : this.value === null ? 'null' : typeof this.value
        },
        serialized (): string {
            this.refreshKey
            if (this.isError) return String(this.value)
            if (this.value === undefined) return 'undefined'
            if (this.value === null) return 'null'
            if (typeof this.value === 'object') return 'Object {}'
            if (typeof this.value === 'function') return 'function'
            if (typeof this.value === 'number') return String(this.value)
            return JSON.stringify(this.value)
        },
        childEntries (): [EntryType, string | symbol, unknown | PropertyDescriptor][] {
            this.refreshKey
            if (this.type !== 'object' && this.type !== 'function') {
                return []
            }

            if (this.scopeValue) {
                return getScopeDebugEntries(this.value as any, this.scopeDebugNames as string[]).map(([key, value, isError]) => [
                    isError ? EntryType.stringKeyError : EntryType.stringKeyProp,
                    this.wrapIdentifier(key),
                    value
                ])
            }

            const keys = Reflect.ownKeys(this.value as any).filter(key => !isRuntimeInternalKey(key))

            const entries: [EntryType, string | symbol, unknown | PropertyDescriptor][] = []

            for (let key of keys) {
                const desc = Reflect.getOwnPropertyDescriptor(this.value as any, key)!
                if (typeof key === 'string') {
                    try {
                        if ('value' in desc || this.forcedProp) {
                            entries.push([EntryType.stringKeyProp, this.wrapIdentifier(key), (this.value as any)[key]])
                        } else {
                            entries.push([EntryType.stringKeyGetSet, 'get/set ' + this.wrapIdentifier(key), desc])
                        }
                    } catch (err) {
                        if ('value' in desc || this.forcedProp) {
                            entries.push([EntryType.stringKeyError, this.wrapIdentifier(key), String(err)])
                        } else {
                            entries.push([EntryType.stringKeyError, 'get/set ' + this.wrapIdentifier(key), String(err)])
                        }
                    }
                } else {
                    try {
                        if ('value' in desc || this.forcedProp) {
                            entries.push([EntryType.symbolKeyProp, this.wrapIdentifier(key.toString()), (this.value as any)[key]])
                        } else {
                            entries.push([EntryType.stringKeyGetSet, 'get/set ' + this.wrapIdentifier(key.toString()), desc])
                        }
                    } catch (err) {
                        if ('value' in desc || this.forcedProp) {
                            entries.push([EntryType.symbolKeyError, this.wrapIdentifier(key.toString()), String(err)])
                        } else {
                            entries.push([EntryType.symbolKeyError, 'get/set ' + this.wrapIdentifier(key.toString()), String(err)])
                        }
                    }
                }
            }

            const proto = Reflect.getPrototypeOf(this.value as any)
            if (proto != null) {
                entries.push([EntryType.prototype, '[[prototype]]', proto])
            }

            return entries
        }
    },
    methods: {
        wrapIdentifier (str: string) {
            if (!/["'\(\)\r\n]/.test(str)) {
                return str
            }

            return JSON.stringify(str)
        }
    }
})
</script>

<style scoped>
.debugger-value {
    font-family: var(--mono);
}
.properties {
    margin-left: var(--space-1);
    padding-left: var(--space-3);
    border-left: 1px solid var(--line);
}
button {
    height: auto;
    padding: 1px var(--space-1);
    border: 0;
    background: transparent;
    font-weight: inherit;
    text-align: left;
    white-space: normal;
}
.key { color: var(--code-name); }
.error { color: var(--error); }
.number { color: var(--code-number); }
.string { color: var(--code-string); }
.boolean { color: var(--code-keyword); }
.null,
.undefined { color: var(--text-muted); }
.function { color: var(--code-function); }
</style>
