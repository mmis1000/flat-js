<template>
    <div class="rust-debugger">
        <div class="header">
            Stack
        </div>
        <div class="stack-area">
            <button
                v-for="frame in frames"
                :key="frame.index"
                type="button"
                class="stack-frame"
                :class="{ active: activeFrameIndex === frame.index }"
                @click="$emit('select-frame', frame.index)"
            >
                <span>{{ getFrameLabel(frame) }}</span>
                <span class="frame-pc">pc {{ frame.pc }}</span>
            </button>
            <div v-if="frames.length === 0" class="empty-note">No active frames</div>
        </div>
        <div class="header">
            Scopes
        </div>
        <div class="area">
            <div v-for="scope in scopes" :key="scope.id" class="scope-block">
                <button type="button" class="scope-toggle" @click="toggleScope(scope.id, scope.isGlobal)">
                    <span class="caret">{{ isScopeExpanded(scope.id, scope.isGlobal) ? '▾' : '▸' }}</span>
                    <span>{{ scope.isGlobal ? 'Global' : 'Local' }}</span>
                    <span class="scope-count">{{ scope.bindings.length }}</span>
                </button>
                <div v-if="isScopeExpanded(scope.id, scope.isGlobal)" class="bindings">
                    <div v-for="b in scope.bindings" :key="b.name" class="binding-row">
                        <button
                            v-if="b.expandable && b.refId !== null"
                            type="button"
                            class="binding-toggle"
                            @click="toggleObject(b.refId)"
                        >
                            <span class="caret">{{ expandedObjects.has(b.refId) ? '▾' : '▸' }}</span>
                            <span class="binding-name">{{ b.name }}</span>
                            <span class="binding-sep">:</span>
                            <span class="binding-val" :class="valueClass(b.type)">{{ b.preview }}</span>
                        </button>
                        <div v-else class="binding-leaf">
                            <span class="caret-spacer" />
                            <span class="binding-name">{{ b.name }}</span>
                            <span class="binding-sep">:</span>
                            <span class="binding-val" :class="valueClass(b.type)">{{ b.preview }}</span>
                        </div>
                        <div v-if="b.expandable && b.refId !== null && expandedObjects.has(b.refId)" class="nested-props">
                            <div
                                v-for="prop in (objectProps[b.refId] || [])"
                                :key="prop.name"
                                class="nested-row"
                            >
                                <button
                                    v-if="prop.expandable && prop.refId !== null"
                                    type="button"
                                    class="binding-toggle"
                                    @click="toggleObject(prop.refId)"
                                >
                                    <span class="caret">{{ expandedObjects.has(prop.refId) ? '▾' : '▸' }}</span>
                                    <span class="binding-name">{{ prop.name }}</span>
                                    <span class="binding-sep">:</span>
                                    <span class="binding-val" :class="valueClass(prop.type)">{{ prop.preview }}</span>
                                </button>
                                <div v-else class="binding-leaf">
                                    <span class="caret-spacer" />
                                    <span class="binding-name">{{ prop.name }}</span>
                                    <span class="binding-sep">:</span>
                                    <span class="binding-val" :class="valueClass(prop.type)">{{ prop.preview }}</span>
                                </div>
                            </div>
                            <div v-if="(objectProps[b.refId] || []).length === 0" class="empty-note">Empty</div>
                        </div>
                    </div>
                </div>
            </div>
            <div v-if="scopes.length === 0" class="empty-note">No visible bindings</div>
        </div>
    </div>
</template>

<script lang="ts">
import { defineComponent, PropType } from 'vue'
import type { RustDebugBinding, RustDebugFrame, RustDebugScope } from '../rust-vm-adapter'

export default defineComponent({
    name: 'RustDebugger',
    props: {
        frames: {
            type: Array as PropType<RustDebugFrame[]>,
            default: () => [],
        },
        scopes: {
            type: Array as PropType<RustDebugScope[]>,
            default: () => [],
        },
        activeFrameIndex: {
            type: Number,
            default: 0,
        },
        loadObjectProps: {
            type: Function as PropType<(refId: number) => RustDebugBinding[]>,
            default: null,
        },
        refreshKey: {
            type: Number,
            default: 0,
        },
    },
    emits: ['select-frame'],
    data() {
        return {
            scopeOverrides: new Map<number, boolean>(),
            expandedObjects: new Set<number>(),
            objectProps: {} as Record<number, RustDebugBinding[]>,
        }
    },
    watch: {
        refreshKey() {
            if (!this.loadObjectProps) return
            const next: Record<number, RustDebugBinding[]> = {}
            for (const refId of this.expandedObjects) {
                next[refId] = this.loadObjectProps(refId)
            }
            this.objectProps = next
        },
    },
    methods: {
        getFrameLabel(frame: RustDebugFrame): string {
            if (frame.isTopLevel) return 'entry'
            return frame.active ? `Current: ${frame.name}` : frame.name
        },
        isScopeExpanded(scopeId: number, isGlobal: boolean): boolean {
            if (this.scopeOverrides.has(scopeId)) {
                return !!this.scopeOverrides.get(scopeId)
            }
            return !isGlobal
        },
        toggleScope(scopeId: number, isGlobal: boolean) {
            const cur = this.isScopeExpanded(scopeId, isGlobal)
            this.scopeOverrides.set(scopeId, !cur)
            this.$forceUpdate()
        },
        toggleObject(refId: number) {
            if (this.expandedObjects.has(refId)) {
                this.expandedObjects.delete(refId)
            } else {
                this.expandedObjects.add(refId)
                if (this.loadObjectProps) {
                    this.objectProps = {
                        ...this.objectProps,
                        [refId]: this.loadObjectProps(refId),
                    }
                }
            }
            this.$forceUpdate()
        },
        valueClass(type: string): string {
            switch (type) {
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

<style scoped src="./debugger.css"></style>
<style scoped>
.frame-pc,
.scope-count,
.binding-sep,
.caret,
.empty-note {
    color: var(--text-muted);
}
.scope-block {
    margin-bottom: var(--space-1);
}
.scope-toggle,
.binding-toggle,
.binding-leaf {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    width: 100%;
    padding: 2px 0;
}
.scope-toggle,
.binding-toggle {
    height: auto;
    border: 0;
    background: transparent;
    font-weight: inherit;
    text-align: left;
}
.scope-toggle {
    font-weight: 600;
}
.bindings,
.nested-props {
    padding-left: var(--space-3);
}
.nested-props {
    border-left: 1px solid var(--line);
}
.caret,
.caret-spacer {
    display: inline-block;
    flex: none;
    width: 1em;
    text-align: center;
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
