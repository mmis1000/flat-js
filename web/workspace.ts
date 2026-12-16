import { computed, ref, shallowRef } from 'vue'
import { entryName, type ProjectSections, type SourceFile } from './module-project'

export function useWorkspace(initial: SourceFile[]) {
    const files = ref(initial)
    const active = ref(entryName)
    const highlighted = ref('')
    const revision = ref(0)
    const sections = shallowRef<ProjectSections>(new Map())
    const currentFile = computed(() => files.value.find(file => file.name === active.value) ?? files.value[0])
    function replaceFiles(next: SourceFile[]) {
        files.value = next
        active.value = entryName
        highlighted.value = ''
        revision.value++
    }
    function followSection(program: number[]) {
        const section = sections.value.get(program)
        if (section) highlighted.value = active.value = section.name
    }
    const sectionInfo = (program?: number[]) => program && sections.value.get(program)?.info
    return { files, active, currentFile, highlighted, revision, sections, replaceFiles, followSection, sectionInfo }
}
