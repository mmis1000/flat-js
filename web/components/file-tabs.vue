<template>
    <div class="files">
        <nav ref="tabs" aria-label="Project files">
            <button v-for="file in files" :key="file.name" type="button"
                :aria-current="file.name === active ? 'page' : undefined"
                :title="file.name === entryName ? 'Entry module' : file.name"
                @click="choose(file.name)">
                <span class="js">JS</span>{{ file.name }}
                <span v-if="file.breakpoints.length" class="point" title="Has breakpoints"></span>
            </button>
        </nav>
        <div v-if="!locked" class="actions">
            <button type="button" title="New file" aria-label="New file" @click="edit(false)">＋ File</button>
            <button v-if="active !== entryName" type="button" title="Rename file" @click="edit(true)">Rename</button>
            <button v-if="active !== entryName" type="button" title="Delete file" aria-label="Delete file" @click="remove">×</button>
        </div>
    </div>
    <form v-if="editing && !locked" class="edit" @submit.prevent="submit" @keydown.esc.prevent="editing = false">
        <input ref="input" v-model.trim="name" aria-label="File name" placeholder="utils.js" required>
        <button>{{ renaming ? 'Rename' : 'Create' }}</button>
        <button type="button" @click="editing = false">Cancel</button>
        <small v-if="error" role="alert">{{ error }}</small>
    </form>
</template>

<script setup lang="ts">
import { ref, nextTick, watch } from 'vue'
import { entryName, sourceFile, type SourceFile } from '../module-project'

const props = defineProps<{ files: SourceFile[], active: string, locked: boolean }>()
const emit = defineEmits<{ (event: 'update:active', name: string): void, (event: 'update:files', files: SourceFile[]): void }>()
const editing = ref(false)
const renaming = ref(false)
const name = ref('')
const error = ref('')
const input = ref<HTMLInputElement>()
const tabs = ref<HTMLElement>()
watch(() => props.active, () => nextTick(() => {
    tabs.value?.querySelector('[aria-current]')?.scrollIntoView({ block: 'nearest', inline: 'nearest' })
}))
watch(() => [props.locked, props.active, props.files], () => { editing.value = false })
const choose = (id: string) => {
    editing.value = false
    emit('update:active', id)
}
const edit = (rename: boolean) => {
    editing.value = true
    renaming.value = rename
    name.value = rename ? props.active : ''
    error.value = ''
    nextTick(() => input.value?.select())
}
const submit = () => {
    const id = name.value
    if (!/^(?:[\w.-]+\/)*[\w.-]+\.m?js$/.test(id) || id.split('/').some(p => p === '.' || p === '..')) {
        error.value = 'Use a path like utils.js or lib/math.js'
        return
    }
    if (props.files.some((f: SourceFile) => f.name === id)) {
        error.value = 'This file already exists'
        return
    }
    emit('update:files', renaming.value
        ? props.files.map((file: SourceFile) => file.name === props.active ? { ...file, name: id } : file)
        : [...props.files, sourceFile(id)])
    choose(id)
}
const remove = () => {
    if (props.active === entryName || !window.confirm('Delete ' + props.active + '?')) return
    emit('update:files', props.files.filter((file: SourceFile) => file.name !== props.active))
    choose(entryName)
}
</script>

<style scoped>
.files,
.edit {
    display: flex;
    flex: none;
    align-items: stretch;
    min-width: 0;
    border-bottom: 1px solid var(--line);
    background: var(--bg-raised);
    color: var(--text-muted);
    font-size: var(--size-small);
}
nav {
    display: flex;
    min-width: 0;
    overflow-x: auto;
    scrollbar-width: thin;
}
.files button {
    display: inline-flex;
    flex: none;
    align-items: center;
    gap: var(--space-2);
    padding: 0 var(--space-3);
    border-width: 0 1px 0 0;
    border-color: var(--line);
    border-radius: 0;
    background: transparent;
    color: inherit;
}
.files button:hover,
.files button[aria-current] {
    background: var(--bg-sunken);
    color: var(--text);
}
.files button[aria-current] {
    box-shadow: inset 0 -2px var(--accent);
}
.js {
    color: var(--warn);
    font-size: 10px;
    font-weight: 750;
}
.point {
    width: 6px;
    height: 6px;
    border-radius: var(--radius-round);
    background: var(--error);
}
.actions {
    display: flex;
    flex: none;
}
.edit {
    flex-wrap: wrap;
    gap: var(--space-1);
    padding: var(--space-1);
}
.edit input {
    flex: 1;
    min-width: 90px;
}
small {
    width: 100%;
    color: var(--error);
    font-size: inherit;
}
</style>
