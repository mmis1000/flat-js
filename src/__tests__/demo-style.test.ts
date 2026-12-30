import * as fs from 'fs'
import * as path from 'path'

const root = path.join(__dirname, '../..')
const read = (file: string) => fs.readFileSync(path.join(root, file), 'utf8')
const theme = read('example/theme.css')

const pages = ['index.html', 'loader-demo.html', 'self-contained-vm-demo.html', 'serialization-playground.html'].map(name => `example/${name}`)
// The arena inside of the canvas has a look of its own
const exempt = ['web/components/game-canvas.vue']
const sources = [
    ...pages,
    'example/serialization-playground.vue',
    ...['web', 'web/components'].flatMap(folder => fs.readdirSync(path.join(root, folder))
        .filter(name => /\.(vue|css|html)$/.test(name))
        .map(name => `${folder}/${name}`)),
].filter(file => !exempt.includes(file))

function styles(file: string) {
    const text = read(file)
    if (file.endsWith('.css')) return text
    return [...text.matchAll(/<style[^>]*>([\s\S]*?)<\/style>|\sstyle="([^"]*)"/g)].map(match => match[1] ?? match[2]).join('\n')
}

/** Colours, radii and font families that do not come from theme.css */
function rawValues(css: string) {
    return [...css.matchAll(/([\w-]+)\s*:\s*([^;{}]+);/g)]
        .filter(([, name, value]) =>
            /#[\da-f]{3,8}\b|\b(rgb|hsl|oklch)a?\(|\b(white|black|red|green|blue|yellow|gr[ae]y)\b/i.test(value)
            || (/radius$/.test(name) && !value.split(/\s+/).every(part => part === '0' || part.startsWith('var(')))
            || (name === 'font-family' && !value.startsWith('var(')))
        .map(([text]) => text)
}

test.each(sources)('%s takes its colours, radii and fonts from theme.css', file => {
    expect(rawValues(styles(file))).toEqual([])
})

test('raw values are found', () => {
    expect(rawValues('a { color: #fff; border-radius: 3px; } b { font-family: Arial; border: 1px solid var(--line); }')).toHaveLength(3)
})

test('every variable that is used exists', () => {
    const known = new Set([...theme.matchAll(/^\s*(--[\w-]+):/gm)].map(match => match[1]))
    const local = new Set(['--debug-width'])
    for (const file of [...sources, 'example/theme.css']) {
        const used = [...styles(file).matchAll(/var\((--[\w-]+)/g)].map(match => match[1])
        expect({ file, unknown: used.filter(name => !known.has(name) && !local.has(name)) }).toEqual({ file, unknown: [] })
    }
})

test('text can be read on every background', () => {
    const color = (name: string) => {
        const hex = new RegExp(`${name}: #([\\da-f]{6});`).exec(theme)![1]
        return [0, 2, 4].map(at => parseInt(hex.slice(at, at + 2), 16) / 255)
    }
    const luminance = (rgb: number[]) => {
        const [r, g, b] = rgb.map(value => value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4)
        return 0.2126 * r + 0.7152 * g + 0.0722 * b
    }
    const contrast = (one: string, other: string) => {
        const [dark, light] = [luminance(color(one)), luminance(color(other))].sort((a, b) => a - b)
        return (light + 0.05) / (dark + 0.05)
    }
    const low: string[] = []
    const check = (text: string, background: string) => {
        if (contrast(text, background) < 4.5) low.push(`${text} on ${background}`)
    }
    for (const background of ['--bg', '--bg-sunken', '--bg-raised', '--control', '--control-hover']) {
        for (const text of ['--text', '--text-muted', '--accent', '--ok', '--warn', '--error']) check(text, background)
    }
    for (const text of ['name', 'number', 'string', 'keyword', 'function']) check(`--code-${text}`, '--bg')
    check('--on-accent', '--accent')
    expect(low).toEqual([])
})

test('all pages link to the same pages in the same order', () => {
    const base = 'https://host/flat-js/'
    const component = [...read('web/components/site-header.vue').matchAll(/title: '([^']+)', href: '([^']*)'/g)]
        .map(([, title, href]) => [title, new URL(href, base).href])
    expect(component).toHaveLength(7)
    expect(component).toContainEqual(['Rust fork', base + 'fork-demo.html'])
    for (const page of pages.filter(page => !page.includes('serialization'))) {
        const nav = /<nav[\s\S]*?<\/nav>/.exec(read(page))![0]
        const links = [...nav.matchAll(/href="([^"]+)"[^>]*>([^<]+)</g)].map(([, href, title]) => [title, new URL(href, base + page).href])
        expect(links).toEqual(component)
    }
})
