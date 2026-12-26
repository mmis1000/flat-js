/** What is expanded in the scope list, by the names that lead there. So it does not depend on the numbers that the VM uses. */
export type Expansion = Record<string, boolean>

const key = (path: string[]) => JSON.stringify(path)

export function isExpanded(expansion: Expansion, path: string[], initially = false): boolean {
    return expansion[key(path)] ?? initially
}

export function toggled(expansion: Expansion, path: string[], initially = false): Expansion {
    const { [key(path)]: open = initially, ...others } = expansion
    return open === initially ? { ...others, [key(path)]: !open } : others
}
