/** What is expanded in the scope list, by the names that lead there. So it does not depend on the numbers that the VM uses. */
export type Expansion = Record<string, boolean>;
export declare function isExpanded(expansion: Expansion, path: string[], initially?: boolean): boolean;
export declare function toggled(expansion: Expansion, path: string[], initially?: boolean): Expansion;
