<template>
    <div class="rust-debugger">
        <div v-if="!idle" class="header">
            Stack
        </div>
        <div v-if="!idle" class="stack-area">
            <button
                v-for="frame in frames"
                :key="frame.index"
                type="button"
                class="stack-frame"
                :class="{ active: activeFrameIndex === frame.index }"
                :disabled="frame.isBuiltin"
                :title="frame.isBuiltin ? 'Built-in, so there is no code or scope to show' : undefined"
                @click="$emit('select-frame', frame.index)"
            >
                <span>{{ getFrameLabel(frame) }}</span>
                <span v-if="frame.isBuiltin" class="frame-pc">built-in</span>
                <span v-else class="frame-pc">pc {{ frame.pc }}</span>
            </button>
            <div v-if="frames.length === 0" class="empty-note">No active frames</div>
        </div>
        <div class="header">
            Scopes
        </div>
        <div class="area">
            <div v-for="(scope, index) in scopes" :key="scope.id" class="scope-block">
                <button type="button" class="scope-toggle" :aria-expanded="isScopeExpanded(index)" @click="toggle(scopePath(index), !scope.isGlobal)">
                    <span class="caret">{{ isScopeExpanded(index) ? '▾' : '▸' }}</span>
                    <span>{{ scope.isGlobal ? 'Global' : 'Local' }}</span>
                    <span class="scope-count">{{ scope.bindings.length }}</span>
                </button>
                <div v-if="isScopeExpanded(index)" class="bindings">
                    <rust-debugger-binding
                        v-for="b in scope.bindings"
                        :key="b.name"
                        :binding="b"
                        :path="[...scopePath(index), b.name]"
                        :expansion="expansion"
                        :load-object-props="loadObjectProps"
                        :refresh-key="refreshKey"
                        @toggle="toggle($event)"
                    />
                </div>
            </div>
            <div v-if="scopes.length === 0" class="empty-note">{{ idle ? 'Nothing to inspect yet' : 'No visible bindings' }}</div>
        </div>
    </div>
</template>

<script lang="ts">
import { defineComponent, PropType } from 'vue'
import type { ListedFrame } from '../rust-debug-frames'
import type { RustDebugBinding, RustDebugScope } from '../rust-vm-adapter'
import RustDebuggerBinding from './rust-debugger-binding.vue'
import { isExpanded, toggled, type Expansion } from './rust-debugger-expansion'

export default defineComponent({
    name: 'RustDebugger',
    components: { RustDebuggerBinding },
    props: {
        frames: {
            type: Array as PropType<ListedFrame[]>,
            default: () => [],
        },
        scopes: {
            type: Array as PropType<RustDebugScope[]>,
            default: () => [],
        },
        /** Nothing runs, so there is no stack */
        idle: {
            type: Boolean,
            default: false,
        },
        activeFrameIndex: {
            type: Number,
            default: 0,
        },
        expansion: {
            type: Object as PropType<Expansion>,
            required: true,
        },
        loadObjectProps: {
            type: Function as PropType<(refId: number) => RustDebugBinding[]>,
            default: () => [],
        },
        refreshKey: {
            type: Number,
            default: 0,
        },
    },
    emits: ['select-frame', 'update:expansion'],
    methods: {
        getFrameLabel(frame: ListedFrame): string {
            if (frame.isTopLevel) return 'entry'
            return frame.active ? `Current: ${frame.name}` : frame.name
        },
        /** The outer scopes stay the same when a function is called, so count from there */
        scopePath(index: number): string[] {
            return [this.scopes[index].isGlobal ? 'Global' : 'Local ' + (this.scopes.length - index)]
        },
        isScopeExpanded(index: number): boolean {
            return isExpanded(this.expansion, this.scopePath(index), !this.scopes[index].isGlobal)
        },
        toggle(path: string[], initially = false) {
            this.$emit('update:expansion', toggled(this.expansion, path, initially))
        },
    },
})
</script>

<style scoped src="./debugger.css"></style>
<style scoped>
.frame-pc,
.scope-count,
.caret,
.empty-note {
    color: var(--text-muted);
}
.scope-block {
    margin-bottom: var(--space-1);
}
.scope-toggle {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    width: 100%;
    height: auto;
    padding: 2px 0;
    border: 0;
    background: transparent;
    font-weight: 600;
    text-align: left;
}
.bindings {
    padding-left: var(--space-3);
}
.caret {
    flex: none;
    width: 1em;
    text-align: center;
}
.empty-note {
    padding: 2px 0;
}
</style>
