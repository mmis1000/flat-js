<template>
    <header class="site-header">
        <h1>{{ title }}</h1>
        <span class="badge">{{ badge }}</span>
        <nav ref="nav" aria-label="Flat JS pages">
            <a
                v-for="link in links"
                :key="link.href"
                :href="link.href.startsWith('https:') ? link.href : root + link.href || './'"
                :aria-current="link.title === title ? 'page' : undefined"
            >{{ link.title }}</a>
        </nav>
    </header>
</template>

<script lang="ts">
import { defineComponent } from 'vue'

// The static pages in example/ have the same list. `demo-style.test.ts` compares them.
const links = [
    { title: 'JS arena', href: '' },
    { title: 'Rust arena', href: 'rust.html' },
    { title: 'Rust REPL', href: 'rust-repl.html' },
    { title: 'Rust fork', href: 'fork-demo.html' },
    { title: 'Serialization', href: 'example/serialization-playground.html' },
    { title: 'Examples', href: 'example/' },
    { title: 'GitHub', href: 'https://github.com/mmis1000/flat-js' },
]

export default defineComponent({
    props: {
        title: { type: String, required: true },
        badge: { type: String, required: true },
        /** The way to the folder of the arena */
        root: { type: String, default: '' },
    },
    data: () => ({ links }),
    mounted() {
        (this.$refs.nav as HTMLElement).querySelector('[aria-current]')?.scrollIntoView({ block: 'nearest', inline: 'center' })
    },
})
</script>
