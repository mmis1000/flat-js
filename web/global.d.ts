declare module '*.vue' {
    const component: import('vue').DefineComponent<{}, {}, any>
    export default component
}

declare module '*.wasm' {
    const url: string
    export default url
}

declare module '*.css'
