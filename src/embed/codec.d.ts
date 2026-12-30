/**
 * Values that cross between host and guest, as JSON. What JSON lacks is an array that starts with a tag; see
 * `guest/kernel.js` for the other side. Bytes travel next to the text, which has their index. Everything that comes from the guest is untrusted.
 */
export type Encoded = null | boolean | number | string | Encoded[];
/** An encoded value, or a message, with the bytes that it refers to */
export interface Parcel<T = Encoded> {
    node: T;
    bytes: Uint8Array[];
}
/** For bytes in JSON: a character for each */
export declare function bytesToText(bytes: Uint8Array): string;
export declare function textToBytes(text: string): Uint8Array<ArrayBuffer>;
export declare function encode(value: unknown): Parcel;
/** An error that guest code threw. `name`, `message` and `stack` are the guest's. */
export declare class GuestError extends Error {
    /** What was thrown, if it was not an error */
    readonly value: unknown;
    constructor(name: string, message: string, stack: string, value?: unknown, cause?: unknown);
}
export declare function decode({ node, bytes }: Parcel): unknown;
/** What a run threw, as an error for the host */
export declare function decodeThrown(parcel: Parcel): GuestError;
