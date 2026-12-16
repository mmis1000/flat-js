<template>
    <div class="files" :class="{ dark }">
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
    <form v-if="editing && !locked" class="edit" :class="{ dark }" @submit.prevent="submit" @keydown.esc.prevent="editing = false">
        <input ref="input" v-model.trim="name" aria-label="File name" placeholder="utils.js" required>
        <button>{{ renaming ? 'Rename' : 'Create' }}</button>
        <button type="button" @click="editing = false">Cancel</button>
        <small v-if="error" role="alert">{{ error }}</small>
    </form>
</template>

<script setup lang="ts">
import { ref, nextTick, watch } from 'vue'
import { entryName, sourceFile, type SourceFile } from '../module-project'

const props = defineProps<{ files: SourceFile[], active: string, locked: boolean, dark?: boolean }>()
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
.files, .edit {
    --bg: #f1f5f9; --line: #dbe4ee; --fg: #475569; --on: white; --accent: #0369a1;
    display: flex; flex: none; align-items: stretch; min-width: 0; color: var(--fg);
    background: var(--bg); border-bottom: 1px solid var(--line); font: 12px system-ui;
}
.dark { --bg: #111c25; --line: #304451; --fg: #b5c8d5; --on: #202f3a; --accent: #76dbed }
nav { overflow-x: auto; display: flex; min-width: 0; scrollbar-width: thin }
button {
    display: inline-flex; align-items: center; white-space: nowrap; gap: 7px; cursor: pointer;
    border: 0; border-right: 1px solid var(--line); padding: 7px 12px; background: transparent;
    color: inherit; font: inherit;
}
button:hover, button[aria-current] { background: var(--on); color: var(--accent) }
button[aria-current] { box-shadow: inset 0 -2px var(--accent); font-weight: 600 }
.js { color: #936200; font-size: 10px; font-weight: 750 }
.dark .js { color: #ffda73 }
.point { width: 6px; height: 6px; border-radius: 50%; background: #ef5555 }
.actions { flex: none; display: flex }
.actions button { padding: 6px 9px }
.actions button[aria-label="Delete file"] { font-size: 17px }
.edit { flex-wrap: wrap; padding: 5px; gap: 4px }
.edit input { flex: 1; min-width: 90px; border: 1px solid var(--line); padding: 4px 7px; background: var(--on); color: inherit }
small { width: 100%; font-size: 12px; color: var(--accent) }
</style>
