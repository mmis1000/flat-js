<template>
    <div>
        <button
            v-if="refId !== null"
            type="button"
            class="binding"
            :aria-expanded="expanded"
            @click="$emit('toggle', path)"
        >
            <span class="caret">{{ expanded ? '▾' : '▸' }}</span>
            <span class="binding-name">{{ binding.name }}</span>
            <span class="binding-sep">:</span>
            <span class="binding-val" :class="valueClass">{{ binding.preview }}</span>
        </button>
        <div v-else class="binding">
            <span class="caret" />
            <span class="binding-name">{{ binding.name }}</span>
            <span class="binding-sep">:</span>
            <span class="binding-val" :class="valueClass">{{ binding.preview }}</span>
        </div>
        <div v-if="refId !== null && expanded" class="nested-props">
            <rust-debugger-binding
                v-for="prop in props"
                :key="prop.name"
                :binding="prop"
                :path="[...path, prop.name]"
                :expansion="expansion"
                :load-object-props="loadObjectProps"
                :refresh-key="refreshKey"
                @toggle="$emit('toggle', $event)"
            />
            <div v-if="props.length === 0" class="empty-note">Empty</div>
        </div>
    </div>
</template>

<script lang="ts">
import { defineComponent, PropType } from 'vue'
import type { RustDebugBinding } from '../rust-vm-adapter'
import { isExpanded, type Expansion } from './rust-debugger-expansion'

/** A variable or a property. Its own properties are read when it is expanded, so a cycle has no end but costs nothing. */
export default defineComponent({
    name: 'RustDebuggerBinding',
    props: {
        binding: {
            type: Object as PropType<RustDebugBinding>,
            required: true,
        },
        /** The names that lead here, from the scope on */
        path: {
            type: Array as PropType<string[]>,
            required: true,
        },
        expansion: {
            type: Object as PropType<Expansion>,
            required: true,
        },
        loadObjectProps: {
            type: Function as PropType<(refId: number) => RustDebugBinding[]>,
            required: true,
        },
        refreshKey: {
            type: Number,
            default: 0,
        },
    },
    emits: {
        toggle: (path: string[]) => path.length > 0,
    },
    computed: {
        expanded(): boolean {
            return isExpanded(this.expansion, this.path)
        },
        refId(): number | null {
            return this.binding.expandable ? this.binding.refId : null
        },
        props(): RustDebugBinding[] {
            // The VM is not reactive, so read again after each step
            this.refreshKey
            return this.expanded && this.refId !== null ? this.loadObjectProps(this.refId) : []
        },
        valueClass(): string {
            switch (this.binding.type) {
                case 'number':
                case 'bigint':
                    return 'val-num'
                case 'string':
                    return 'val-str'
                case 'boolean':
                    return 'val-bool'
                case 'undefined':
                case 'uninitialized':
                    return 'val-muted'
                case 'function':
                    return 'val-fn'
                default:
                    return 'val-obj'
            }
        },
    },
})
</script>

<style scoped>
.binding {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    width: 100%;
    padding: 2px 0;
}
button.binding {
    height: auto;
    border: 0;
    background: transparent;
    font-weight: inherit;
    text-align: left;
}
.nested-props {
    padding-left: var(--space-3);
    border-left: 1px solid var(--line);
}
.caret {
    display: inline-block;
    flex: none;
    width: 1em;
    text-align: center;
}
.caret,
.binding-sep,
.empty-note {
    color: var(--text-muted);
}
.binding-name {
    color: var(--code-name);
}
.binding-val {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
}
.val-num { color: var(--code-number); }
.val-str { color: var(--code-string); }
.val-bool { color: var(--code-keyword); }
.val-muted { color: var(--text-muted); }
.val-fn { color: var(--code-function); }
.empty-note {
    padding: 2px 0;
}
</style>
