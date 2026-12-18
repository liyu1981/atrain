/* tslint:disable */
/* eslint-disable */

/**
 * Decompress a shard into canonical JSONL bytes (uncompressed).
 */
export function decompress_shard_bytes(compressed: Uint8Array | number[]): Uint8Array;

/**
 * blake3 hex of the compressed shard bytes (the `file_sha256` in the shard
 * index), used to verify downloads in the browser.
 */
export function file_sha256(compressed: Uint8Array | number[]): string;

/**
 * Decode one compressed shard (`.jsonl.zst` bytes) and return the projected
 * query-DB rows as a JSON `ShardProjection` object.
 *
 * Errors are thrown as JS exceptions with the atrain error message.
 */
export function project_shard(compressed: Uint8Array | number[]): string;

export function read_media_blob(pack: Uint8Array | number[], offset: bigint, length: bigint, expected_id: string): Uint8Array;

export type InitInput = RequestInfo | URL | Response | BufferSource | WebAssembly.Module;

export interface InitOutput {
    readonly memory: WebAssembly.Memory;
    readonly decompress_shard_bytes: (a: number, b: number) => [number, number, number, number];
    readonly file_sha256: (a: number, b: number) => [number, number];
    readonly project_shard: (a: number, b: number) => [number, number, number, number];
    readonly read_media_blob: (a: number, b: number, c: bigint, d: bigint, e: number, f: number) => [number, number, number, number];
    readonly rust_zstd_wasm_shim_calloc: (a: number, b: number) => number;
    readonly rust_zstd_wasm_shim_free: (a: number) => void;
    readonly rust_zstd_wasm_shim_malloc: (a: number) => number;
    readonly rust_zstd_wasm_shim_memcmp: (a: number, b: number, c: number) => number;
    readonly rust_zstd_wasm_shim_memcpy: (a: number, b: number, c: number) => number;
    readonly rust_zstd_wasm_shim_memmove: (a: number, b: number, c: number) => number;
    readonly rust_zstd_wasm_shim_memset: (a: number, b: number, c: number) => number;
    readonly rust_zstd_wasm_shim_qsort: (a: number, b: number, c: number, d: number) => void;
    readonly __wbindgen_externrefs: WebAssembly.Table;
    readonly __wbindgen_malloc: (a: number, b: number) => number;
    readonly __wbindgen_free: (a: number, b: number, c: number) => void;
    readonly __externref_table_dealloc: (a: number) => void;
    readonly __wbindgen_realloc: (a: number, b: number, c: number, d: number) => number;
    readonly __wbindgen_start: () => void;
}

export type SyncInitInput = BufferSource | WebAssembly.Module;

/**
 * Instantiates the given `module`, which can either be bytes or
 * a precompiled `WebAssembly.Module`.
 *
 * @param {{ module: SyncInitInput }} module - Passing `SyncInitInput` directly is deprecated.
 *
 * @returns {InitOutput}
 */
export function initSync(module: { module: SyncInitInput } | SyncInitInput): InitOutput;

/**
 * If `module_or_path` is {RequestInfo} or {URL}, makes a request and
 * for everything else, calls `WebAssembly.instantiate` directly.
 *
 * @param {{ module_or_path: InitInput | Promise<InitInput> }} module_or_path - Passing `InitInput` directly is deprecated.
 *
 * @returns {Promise<InitOutput>}
 */
export default function __wbg_init (module_or_path?: { module_or_path: InitInput | Promise<InitInput> } | InitInput | Promise<InitInput>): Promise<InitOutput>;
