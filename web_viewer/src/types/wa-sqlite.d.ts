declare module '*/wa-sqlite/dist/wa-sqlite-async.mjs' {
  interface WaSqliteFactoryOptions {
    locateFile?: (f: string) => string;
    instantiateWasm?: (
      imports: WebAssembly.Imports,
      receive: (instance: WebAssembly.Instance, module: WebAssembly.Module) => void,
    ) => unknown;
  }
  const factory: (opts?: WaSqliteFactoryOptions) => Promise<any>;
  export default factory;
}
declare module '*/wa-sqlite/src/sqlite-api.js' {
  export const SQLITE_ROW: number;
  export const SQLITE_DONE: number;
  export const SQLITE_OK: number;
  export const SQLITE_OPEN_CREATE: number;
  export const SQLITE_OPEN_READWRITE: number;
  export const SQLITE_OPEN_MAIN_DB: number;
  export function Factory(module: any): any;
  export class SQLiteError extends Error {
    code: number;
  }
}
declare module '*/wa-sqlite/src/sqlite-constants.js' {
  export const SQLITE_ROW: number;
  export const SQLITE_DONE: number;
  export const SQLITE_OK: number;
  export const SQLITE_OPEN_CREATE: number;
  export const SQLITE_OPEN_READWRITE: number;
  export const SQLITE_OPEN_MAIN_DB: number;
  export const SQLITE_OPEN_DELETEONCLOSE: number;
  export const SQLITE_IOERR_SHORT_READ: number;
  export const SQLITE_CANTOPEN: number;
}
declare module '*/wa-sqlite/src/examples/MemoryVFS.js' {
  export class MemoryVFS {
    constructor(name: string, module: any);
    mapNameToFile: Map<string, { pathname: string; flags: number; size: number; data: ArrayBuffer }>;
    mapIdToFile: Map<number, any>;
  }
}
