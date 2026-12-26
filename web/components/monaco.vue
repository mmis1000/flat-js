<template>
    <div ref="editor" class="monaco-host"></div>
</template>

<script lang="ts">
import * as monaco from 'monaco-editor';
import { defineComponent } from 'vue'

const THEME = 'flat-js'

/** Gives the editor the colours of the page. */
function defineTheme() {
    const style = getComputedStyle(document.documentElement)
    const color = (name: string) => style.getPropertyValue(name).trim()
    monaco.editor.defineTheme(THEME, {
        base: 'vs-dark',
        inherit: true,
        rules: [],
        colors: {
            'editor.background': color('--bg-sunken'),
            'minimap.background': color('--bg-sunken'),
            'editorOverviewRuler.background': color('--bg-sunken'),
            'editorGutter.background': color('--bg-sunken'),
            'editor.foreground': color('--text'),
            'editorLineNumber.foreground': color('--text-muted'),
            'editorLineNumber.activeForeground': color('--text'),
            'editor.lineHighlightBorder': color('--line'),
            'editorWidget.background': color('--bg-raised'),
            'editorWidget.border': color('--line-strong'),
            'focusBorder': color('--accent'),
        },
    })
}

function withNonReactive<TData>(data: TData) {
    return <TNonReactive>() => data as TData & TNonReactive;
}

export default defineComponent({
    props: {
        files: { type: Array as () => { name: string, code: string }[], default: () => [] },
        fileName: { type: String, default: 'main.js' },
        modelValue: {
            type: String,
            default: ''
        },
        readonly: {
            type: Boolean,
            default: false
        },
        highlights: {
            type: Array as () => [number, number, number, number][],
            default () {
                return []
            }
        },
        breakpoints: {
            type: Array as () => number[],
            default () {
                return []
            }
        }
    },
    data () {
        return withNonReactive({})<{
            editor: monaco.editor.IStandaloneCodeEditor,
            currentDecorations: string[]
            models: Map<string, monaco.editor.ITextModel>
            views: Map<string, monaco.editor.ICodeEditorViewState | null>
        }>()
    },
    computed: {
        highlightSerialized (): string {
            return JSON.stringify(this.highlights)
        },
        breakpointSerialized (): string {
            return JSON.stringify(this.breakpoints)
        }
    },
    watch: {
        files () {
            this.syncModels()
        },
        fileName (name, previous) {
            if (this.models.has(previous)) this.views.set(previous, this.editor.saveViewState())
            this.editor.deltaDecorations(this.currentDecorations, [])
            this.currentDecorations = []
            this.editor.setModel(this.fileModel(name, this.modelValue))
            const view = this.views.get(name)
            if (view) this.editor.restoreViewState(view)
            this.applyDecorations()
        },
        modelValue (newVal) {
            if (this.editor.getModel() !== this.models.get(this.fileName)) return
            const editor = this.editor
            const current = editor.getValue()
            if (current !== newVal) {
                editor.setValue(newVal)
            }
        },
        readonly (newVal) {
            this.editor.updateOptions({
                readOnly: newVal
            })
        },
        highlightSerialized () {
            this.applyDecorations()
        },
        breakpointSerialized () {
            this.applyDecorations()
        }
    },
    methods: {
        syncModels() {
            for (const file of this.files) this.fileModel(file.name, file.code)
            for (const [name, model] of this.models) {
                if (!this.files.some(file => file.name === name)) {
                    model.dispose()
                    this.models.delete(name)
                    this.views.delete(name)
                }
            }
        },
        fileModel(name: string, code: string) {
            let model = this.models.get(name)
            if (!model) {
                model = monaco.editor.createModel(code, 'javascript', monaco.Uri.file('/project/' + name))
                this.models.set(name, model)
            }
            return model
        },
        applyDecorations () {
            this.currentDecorations = this.editor.deltaDecorations(
                this.currentDecorations,
                [
                    ...this.breakpoints.map((lineNumber) => ({
                        range: new monaco.Range(lineNumber, 1, lineNumber, 1),
                        options: {
                            isWholeLine: true,
                            glyphMarginClassName: 'breakpoint-glyph',
                            glyphMarginHoverMessage: { value: 'Pause on this line' },
                        }
                    })),
                    ...this.highlights.map(([r1, c1, r2, c2]) => ({
                        range: new monaco.Range(r1, c1, r2, c2),
                        options: { inlineClassName: 'inline-highlight' }
                    }))
                ]
            )
        },
        revealHighlight () {
            const highlight = this.highlights[0]
            if (!highlight) {
                return
            }
            const [r1, c1, r2, c2] = highlight
            this.editor.revealRangeInCenterIfOutsideViewport(
                new monaco.Range(r1, c1, r2, c2),
                monaco.editor.ScrollType.Immediate
            )
        }
    },
    beforeUnmount () {
        this.editor.dispose()
        this.models.forEach(model => model.dispose())
    },
    mounted () {
        defineTheme()
        this.models = new Map()
        this.views = new Map()
        this.syncModels()
        this.currentDecorations = []
        const editor = this.editor = monaco.editor.create(this.$refs.editor as any, {
            model: this.fileModel(this.fileName, this.modelValue),
            theme: THEME,
            padding: { top: 10 },
            scrollBeyondLastLine: false,
            automaticLayout: true,
            glyphMargin: true,
        });

        editor.onDidChangeModelContent(ev => {
            const value = editor.getValue()
            if (value !== this.modelValue) {
                this.$emit('update:modelValue', editor.getValue())
            }
        })

        editor.onMouseDown((ev: monaco.editor.IEditorMouseEvent) => {
            if (!ev.event.leftButton) return
            const lineNumber = ev.target.position?.lineNumber
            if (!lineNumber) return
            if (
                ev.target.type === monaco.editor.MouseTargetType.GUTTER_GLYPH_MARGIN
                || ev.target.type === monaco.editor.MouseTargetType.GUTTER_LINE_NUMBERS
            ) {
                ev.event.preventDefault()
                this.$emit('toggle-breakpoint', lineNumber)
            }
        })

        if (this.readonly) {
            this.editor.updateOptions({
                readOnly: true
            })
        }

        this.applyDecorations()
    }
})
</script>

<style scoped>
.monaco-host {
    height: 100%;
    min-width: 0;
    min-height: 0;
}
:deep(.inline-highlight) {
    background: var(--current);
    box-shadow: inset 0 -2px var(--warn);
}
:deep(.breakpoint-glyph) {
    width: 12px !important;
    height: 12px !important;
    margin-top: var(--space-1);
    margin-left: var(--space-1);
    border-radius: var(--radius-round);
    background: var(--error);
}
</style>
