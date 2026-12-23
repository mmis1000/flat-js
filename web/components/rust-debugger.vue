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

<style scoped>
.rust-debugger {
    font-family: ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace;
    font-size: 12px;
    color: #d8edf8;
}
.header {
    padding: 0.5em 1em;
    font-family: var(--ui-font-family);
    font-weight: 600;
    border-bottom: 1px solid rgba(127, 127, 127, 0.5);
}
.stack-area {
    display: flex;
    flex-direction: column;
    gap: 0.35em;
    padding: 0.5em 1em;
    border-bottom: 1px solid rgba(127, 127, 127, 0.5);
}
.stack-frame {
    display: flex;
    align-items: center;
    justify-content: space-between;
    width: 100%;
    min-height: 2em;
    padding: 0.25em 0.6em;
    border: 1px solid rgba(120, 180, 205, 0.28);
    background: rgba(12, 22, 30, 0.82);
    color: #d8edf8;
    border-radius: 6px;
    font: inherit;
    text-align: left;
    cursor: pointer;
}
.stack-frame.active {
    border-color: rgba(255, 235, 120, 0.68);
    background: rgba(74, 66, 22, 0.55);
    color: #fff8d2;
}
.frame-pc {
    opacity: 0.65;
    font-size: 11px;
}
.area {
    padding: 0.5em 0.75em;
    border-bottom: 1px solid rgba(127, 127, 127, 0.5);
}
.scope-block {
    margin-bottom: 0.35em;
}
.scope-toggle,
.binding-toggle {
    display: flex;
    align-items: center;
    gap: 0.35em;
    width: 100%;
    background: transparent;
    border: 0;
    color: inherit;
    font: inherit;
    padding: 0.15em 0.2em;
    text-align: left;
    cursor: pointer;
}
.scope-toggle {
    font-weight: 600;
    color: #9ed2ee;
}
.scope-count {
    opacity: 0.6;
    font-size: 11px;
}
.bindings {
    padding-left: 0.9em;
}
.binding-leaf {
    display: flex;
    align-items: center;
    gap: 0.35em;
    padding: 0.15em 0.2em;
}
.caret {
    display: inline-block;
    width: 0.9em;
    text-align: center;
    opacity: 0.8;
}
.caret-spacer {
    display: inline-block;
    width: 0.9em;
}
.binding-name {
    color: #9cdcfe;
}
.binding-sep {
    opacity: 0.6;
}
.binding-val {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
}
.val-num { color: #b5cea8; }
.val-str { color: #ce9178; }
.val-bool { color: #569cd6; }
.val-muted { color: #8b949e; font-style: italic; }
.val-fn { color: #dcdcaa; }
.val-obj { color: #d8edf8; }
.nested-props {
    padding-left: 1.1em;
    border-left: 1px solid rgba(120, 180, 205, 0.2);
}
.empty-note {
    opacity: 0.55;
    padding: 0.25em 0.4em;
    font-style: italic;
}
</style>
