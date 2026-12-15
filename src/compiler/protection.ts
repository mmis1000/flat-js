import { OpCode } from '../compiler'

export const PROGRAM_ENCODED_TRAILER = 0x454e4344
export const PROGRAM_PROTECTED_MODE_TRAILER = 0x50524f54
export const PROGRAM_PROTECTED_MODE_METADATA_WORDS = 3
const PROTECTED_LITERAL_CHECK_TAG = 0x504c4954

const mixWord = (x: number): number => {
    x |= 0
    x ^= x >>> 16
    x = Math.imul(x, 0x7feb352d)
    x ^= x >>> 15
    x = Math.imul(x, 0x846ca68b)
    x ^= x >>> 16
    return x >>> 0
}

/** Site-specific salt mixed into protected pooled-literal seed deltas. */
export const protectedLiteralSiteMix = (operandPos: number, globalSeed: number): number =>
    mixWord((globalSeed ^ Math.imul(operandPos + 1, 0x9e3779b9) ^ 0x51ed270b) | 0) >>> 0

/** Per-word XOR mask for protected pooled-literal entries. */
export const protectedLiteralWordMask = (literalSeed: number, absolutePos: number, wordOffset: number): number =>
    mixWord((literalSeed ^ Math.imul(absolutePos + 1, 0x9e3779b9) ^ Math.imul(wordOffset + 1, 0x85ebca6b)) | 0) | 0

/** Lightweight keyed checksum for protected pooled-literal entries. */
export const protectedLiteralCheck = (literalSeed: number, words: readonly number[]): number => {
    let acc = (literalSeed ^ PROTECTED_LITERAL_CHECK_TAG ^ Math.imul(words.length, 0x9e3779b9)) >>> 0
    for (let index = 0; index < words.length; index++) {
        acc = mixWord((acc ^ (words[index]! >>> 0) ^ Math.imul(index + 1, 0x85ebca6b)) >>> 0)
    }
    return acc | 0
}

export const isProtectedModeProgram = (program: readonly number[]): boolean =>
    program.length >= PROGRAM_PROTECTED_MODE_METADATA_WORDS
    && program[program.length - 1] === (PROGRAM_PROTECTED_MODE_TRAILER | 0)

export const isEncodedProgram = (program: readonly number[]) =>
    isProtectedModeProgram(program) || program[program.length - 1] === PROGRAM_ENCODED_TRAILER

export const getProgramSeedWord = (program: readonly number[]): number =>
    program[isProtectedModeProgram(program) ? program.length - PROGRAM_PROTECTED_MODE_METADATA_WORDS : program.length - 2]! >>> 0

export const getProtectedProgramCodeLength = (program: readonly number[]): number | null =>
    isProtectedModeProgram(program)
        ? (program[program.length - 2]! >>> 0)
        : null

export const getProgramMetadataStart = (program: readonly number[]): number =>
    isProtectedModeProgram(program)
        ? program.length - PROGRAM_PROTECTED_MODE_METADATA_WORDS
        : program.length - 2

function inverseModMul(c: number): number {
    c = c | 0
    let x = 1
    for (let i = 0; i < 5; i++) {
        x = Math.imul(x, 2 - Math.imul(c, x))
    }
    return x >>> 0
}

const INV_MUL_A = inverseModMul(0x85ebca6b)
const INV_MUL_B = inverseModMul(0xc2b2ae35)

/** Forward 32-bit transform: word -> ciphertext. */
export function blockTransform(word: number, key: number): number {
    let x = (word ^ key) | 0
    x ^= x >>> 16
    x = Math.imul(x, 0x85ebca6b)
    x ^= x >>> 13
    x = Math.imul(x, 0xc2b2ae35)
    x ^= x >>> 16
    return x >>> 0
}

/** Exact inverse of blockTransform. */
export function blockInverseTransform(word: number, key: number): number {
    let x = word | 0
    x ^= x >>> 16
    x = Math.imul(x, INV_MUL_B)
    x ^= x >>> 13
    x ^= x >>> 26
    x = Math.imul(x, INV_MUL_A)
    x ^= x >>> 16
    x = (x ^ key) | 0
    return x >>> 0
}

/** Position-dependent stream mask. */
export function opcodeStreamMask(pos: number, seed: number): number {
    let x = (pos * 0x9e3779b9 + seed) | 0
    x = (((x >>> 16) ^ x) * 0x45d9f3b) | 0
    x = (((x >>> 16) ^ x) * 0x45d9f3b) | 0
    return ((x >>> 16) ^ x) | 0
}

/** Derived key combining block seed and position. */
export function getDerivedKey(activeSeed: number, pos: number, globalSeed: number): number {
    return (activeSeed ^ opcodeStreamMask(pos, globalSeed)) >>> 0
}

export const OPCODE_SEED_MASK = 0x5A3C96E1

function opcodeShufflePrng(seed: number): () => number {
    let s = seed | 0
    return () => {
        s = (Math.imul(s, 1664525) + 1013904223) | 0
        return s >>> 0
    }
}

/** Fisher-Yates permutation over [0, _COUNT). */
export function generateOpcodePermutation(seed: number): number[] {
    const n = OpCode._COUNT
    const perm = Array.from({ length: n }, (_unused, index) => index)
    const next = opcodeShufflePrng(seed)
    for (let index = n - 1; index > 0; index--) {
        const other = next() % (index + 1)
        const tmp = perm[index]!
        perm[index] = perm[other]!
        perm[other] = tmp
    }
    return perm
}

export const BLOCK_WORDS = 64

type Decoder = {
    globalSeed: number
    inverse: number[]
    seeds: number[]
    protectedMode: boolean
}

const decoders = new WeakMap<number[], Decoder | null>()

export function getDecoder(program: number[]): Decoder | null {
    const cached = decoders.get(program)
    if (cached !== undefined) return cached
    if (!isEncodedProgram(program)) {
        decoders.set(program, null)
        return null
    }
    const seed = getProgramSeedWord(program)
    const inverse: number[] = []
    generateOpcodePermutation(seed).forEach((value, index) => { inverse[value] = index })
    const decoder = {
        globalSeed: (seed ^ OPCODE_SEED_MASK) >>> 0,
        inverse,
        seeds: [0],
        protectedMode: isProtectedModeProgram(program),
    }
    decoders.set(program, decoder)
    return decoder
}

// The three header words use the preceding block's seed. Recover only the
// headers needed to reach a jump target, including after snapshot restoration.
export function getBlockSeed(program: number[], decoder: Decoder, pos: number): number {
    const block = Math.floor((pos + BLOCK_WORDS - 3) / BLOCK_WORDS)
    const { seeds, globalSeed } = decoder
    while (seeds.length <= block) {
        const operand = (seeds.length - 1) * BLOCK_WORDS + 1
        const key = getDerivedKey(seeds[seeds.length - 1], operand, globalSeed)
        seeds.push(blockInverseTransform(program[operand], key))
    }
    return seeds[block]
}
