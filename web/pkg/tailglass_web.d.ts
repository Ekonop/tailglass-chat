/* tslint:disable */
/* eslint-disable */

export class BrowserConn {
    private constructor();
    free(): void;
    [Symbol.dispose](): void;
    closeWrite(): Promise<void>;
    close(): void;
    read(): Promise<any>;
    write(data: Uint8Array): Promise<void>;
    port: number;
}

/**
 * A connection exposed to JS: `read()`, `write(bytes)`, `closeWrite()`, `close()`.
 */
export class Connection {
    private constructor();
    free(): void;
    [Symbol.dispose](): void;
    closeWrite(): Promise<void>;
    close(): void;
    /**
     * The Tailcat port this connection arrived on (listen side).
     */
    port(): number;
    read(): Promise<any>;
    write(data: Uint8Array): Promise<void>;
}

/**
 * Packs a file envelope.
 */
export function packFile(name: string, mime: string, data: Uint8Array | number[]): Uint8Array;

/**
 * Packs a hello handshake envelope with our listener address.
 */
export function packHello(reply_to: string): Uint8Array;

/**
 * Packs a text message envelope: returns the exact `TCH1` bytes.
 */
export function packText(text: string): Uint8Array;

/**
 * The port numbers, so JS uses the same constants as the core.
 */
export function ports(): any;

export function start(): void;

/**
 * Unpacks an envelope to `{ type, payload: Uint8Array, meta: object }`.
 */
export function unpackEnvelope(bytes: Uint8Array | number[]): any;

export type InitInput = RequestInfo | URL | Response | BufferSource | WebAssembly.Module;

export interface InitOutput {
    readonly memory: WebAssembly.Memory;
    readonly __wbg_browserconn_free: (a: number, b: number) => void;
    readonly __wbg_connection_free: (a: number, b: number) => void;
    readonly __wbg_get_browserconn_port: (a: number) => number;
    readonly __wbg_set_browserconn_port: (a: number, b: number) => void;
    readonly browserconn_close: (a: number) => void;
    readonly browserconn_closeWrite: (a: number) => any;
    readonly browserconn_read: (a: number) => any;
    readonly browserconn_write: (a: number, b: any) => any;
    readonly connection_close: (a: number) => void;
    readonly connection_closeWrite: (a: number) => any;
    readonly connection_port: (a: number) => number;
    readonly connection_read: (a: number) => any;
    readonly connection_write: (a: number, b: any) => any;
    readonly packFile: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number];
    readonly packHello: (a: number, b: number) => [number, number];
    readonly packText: (a: number, b: number) => [number, number];
    readonly ports: () => any;
    readonly start: () => void;
    readonly unpackEnvelope: (a: number, b: number) => [number, number, number];
    readonly ring_core_0_17_14__bn_mul_mont: (a: number, b: number, c: number, d: number, e: number, f: number) => void;
    readonly wasm_bindgen_cfc4a9c69cfd2a5a___convert__closures_____invoke___js_sys_8a28009afc432148___Function_fn_wasm_bindgen_cfc4a9c69cfd2a5a___JsValue_____wasm_bindgen_cfc4a9c69cfd2a5a___sys__Undefined___js_sys_8a28009afc432148___Function_fn_wasm_bindgen_cfc4a9c69cfd2a5a___JsValue_____wasm_bindgen_cfc4a9c69cfd2a5a___sys__Undefined_______true_: (a: number, b: number, c: any, d: any) => void;
    readonly wasm_bindgen_cfc4a9c69cfd2a5a___convert__closures_____invoke___wasm_bindgen_cfc4a9c69cfd2a5a___JsValue__core_608f92abc48d28da___result__Result_____wasm_bindgen_cfc4a9c69cfd2a5a___JsError___true_: (a: number, b: number, c: any) => [number, number];
    readonly wasm_bindgen_cfc4a9c69cfd2a5a___convert__closures_____invoke___wasm_bindgen_cfc4a9c69cfd2a5a___JsValue__js_sys_8a28009afc432148___Promise__true_: (a: number, b: number, c: any) => any;
    readonly wasm_bindgen_cfc4a9c69cfd2a5a___convert__closures_____invoke___web_sys_bb13d8958ed4e5ef___features__gen_MessageEvent__MessageEvent______true_: (a: number, b: number, c: any) => void;
    readonly wasm_bindgen_cfc4a9c69cfd2a5a___convert__closures_____invoke___web_sys_bb13d8958ed4e5ef___features__gen_MessageEvent__MessageEvent______true__21: (a: number, b: number, c: any) => void;
    readonly wasm_bindgen_cfc4a9c69cfd2a5a___convert__closures_____invoke_______true_: (a: number, b: number) => void;
    readonly wasm_bindgen_cfc4a9c69cfd2a5a___convert__closures_____invoke_______true__1_: (a: number, b: number) => void;
    readonly __wbindgen_malloc: (a: number, b: number) => number;
    readonly __wbindgen_realloc: (a: number, b: number, c: number, d: number) => number;
    readonly __wbindgen_free: (a: number, b: number, c: number) => void;
    readonly __externref_table_alloc: () => number;
    readonly __wbindgen_externrefs: WebAssembly.Table;
    readonly __wbindgen_exn_store: (a: number) => void;
    readonly __wbindgen_destroy_closure: (a: number, b: number) => void;
    readonly __externref_table_dealloc: (a: number) => void;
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
