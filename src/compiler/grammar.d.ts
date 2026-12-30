import * as acorn from 'acorn';
/**
 * Acorn decides which programs are valid. TypeScript, whose tree the code generator uses, accepts many that are not and
 * reports some that are.
 */
export type GrammarOptions = {
    module?: boolean;
    /** The source is inside of strict code */
    strict?: boolean;
    /** What a direct eval may use of the function around it */
    newTarget?: boolean;
    superProperty?: boolean;
    superCall?: boolean;
    /** `arguments` is an error in a class field or static block, also in an eval there */
    inClassInitializer?: boolean;
    /** Whether a class around an eval declares a name, given with its `#` */
    hasPrivateName?: (name: string) => boolean;
};
/** Throws a SyntaxError if the source is not valid. */
export declare function parseGoal(source: string, goal?: GrammarOptions, options?: Partial<acorn.Options>): acorn.Program;
