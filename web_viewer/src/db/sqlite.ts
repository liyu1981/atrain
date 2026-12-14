// Thin wrapper around wa-sqlite (vendored, FTS5-enabled) running over
// MemoryVFS. The whole DB lives in wasm linear memory while open; callers
// persist `exportBytes()` to OPFS and reload with `create({ initialBytes })`.
// No worker and no COOP/COEP headers required (doc/web-app-plan.md §4).
import SQLiteESMFactory from '../../vendor/wa-sqlite/dist/wa-sqlite-async.mjs';
import * as SQLite from '../../vendor/wa-sqlite/src/sqlite-api.js';
import { MemoryVFS } from '../../vendor/wa-sqlite/src/examples/MemoryVFS.js';
import waSqliteWasmUrl from '../../vendor/wa-sqlite/dist/wa-sqlite-async.wasm?url';

const DB_FILENAME = 'query.db';
const DB_PATHNAME = '/query.db';

let modulePromise: Promise<any> | null = null;

async function loadSqliteModule(bytes?: BufferSource): Promise<any> {
  if (!modulePromise) {
    modulePromise = (async () => {
      let wasmBinary = bytes;
      if (!wasmBinary) {
        const res = await fetch(waSqliteWasmUrl);
        if (!res.ok) throw new Error(`failed to fetch wa-sqlite wasm: ${res.status}`);
        wasmBinary = await res.arrayBuffer();
      }
      // The vendored Emscripten build ignores `wasmBinary`; supply the
      // compiled module through the `instantiateWasm` hook instead so we
      // control exactly which bytes get instantiated (browser and node).
      return SQLiteESMFactory({
        instantiateWasm(
          imports: WebAssembly.Imports,
          receive: (instance: WebAssembly.Instance, module: WebAssembly.Module) => void,
        ) {
          const result = WebAssembly.instantiate(wasmBinary as BufferSource, imports) as
            | Promise<WebAssembly.WebAssemblyInstantiatedSource>
            | WebAssembly.WebAssemblyInstantiatedSource;
          if (result instanceof Promise) {
            void result.then((inst) => receive(inst.instance, inst.module));
          } else {
            receive(result.instance, result.module);
          }
          return {};
        },
      });
    })();
  }
  return modulePromise;
}

let vfsCounter = 0;

export interface OpenDatabaseOptions {
  /** Existing database file bytes (e.g. from OPFS) to open read/write. */
  initialBytes?: Uint8Array;
  /** SQLite module wasm bytes (tests / non-fetch environments). */
  sqliteWasmBytes?: BufferSource;
}

export class MemoryDatabase {
  private constructor(
    private readonly sqlite3: any,
    private readonly vfs: MemoryVFS,
    private readonly db: number,
    readonly vfsName: string,
  ) {}

  static async create(opts: OpenDatabaseOptions = {}): Promise<MemoryDatabase> {
    const module = await loadSqliteModule(opts.sqliteWasmBytes);
    const sqlite3 = SQLite.Factory(module);
    const vfsName = `atrain-mem-${++vfsCounter}`;
    const vfs = new MemoryVFS(vfsName, module);
    if (opts.initialBytes) {
      const bytes = opts.initialBytes;
      const data = bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) as ArrayBuffer;
      vfs.mapNameToFile.set(DB_PATHNAME, {
        pathname: DB_PATHNAME,
        flags: SQLite.SQLITE_OPEN_CREATE | SQLite.SQLITE_OPEN_READWRITE,
        size: bytes.byteLength,
        data,
      });
    }
    sqlite3.vfs_register(vfs, false);
    const db = await sqlite3.open_v2(DB_FILENAME, undefined, vfsName);
    const instance = new MemoryDatabase(sqlite3, vfs, db, vfsName);
    await instance.exec('PRAGMA journal_mode=DELETE; PRAGMA synchronous=OFF;');
    return instance;
  }

  /** Execute one or more statements without bindings. */
  async exec(sql: string): Promise<void> {
    await this.sqlite3.exec(this.db, sql);
  }

  /** Run a statement (no result rows expected) with positional bindings. */
  async run(sql: string, params: unknown[] = []): Promise<void> {
    for await (const stmt of this.sqlite3.statements(this.db, sql)) {
      if (params.length) this.sqlite3.bind_collection(stmt, params);
      while (true) {
        const rc = await this.sqlite3.step(stmt);
        if (rc !== SQLite.SQLITE_ROW && rc !== SQLite.SQLITE_DONE) {
          throw new Error(`sqlite step failed: ${rc}`);
        }
        if (rc === SQLite.SQLITE_DONE) break;
      }
    }
  }

  /** Run a query and return rows as objects keyed by column name. */
  async query<T = Record<string, unknown>>(sql: string, params: unknown[] = []): Promise<T[]> {
    const rows: T[] = [];
    for await (const stmt of this.sqlite3.statements(this.db, sql)) {
      if (params.length) this.sqlite3.bind_collection(stmt, params);
      let names: string[] | null = null;
      while (true) {
        const rc = await this.sqlite3.step(stmt);
        if (rc === SQLite.SQLITE_DONE) break;
        if (rc !== SQLite.SQLITE_ROW) throw new Error(`sqlite step failed: ${rc}`);
        names ??= this.sqlite3.column_names(stmt);
        const values: unknown[] = this.sqlite3.row(stmt);
        const obj: Record<string, unknown> = {};
        for (let i = 0; i < names!.length; i++) obj[names![i]] = values[i];
        rows.push(obj as T);
      }
    }
    return rows;
  }

  /** Prepare a single statement once and run it many times. */
  async prepare(sql: string): Promise<PreparedStatement> {
    const gen = this.sqlite3.statements(this.db, sql, { unscoped: true });
    const first = await gen.next();
    if (first.done || !first.value) throw new Error('statement returned no handle');
    return new PreparedStatement(this.sqlite3, first.value);
  }

  /** Read the current database file bytes (for persisting to OPFS). */
  exportBytes(): Uint8Array {
    const file = this.vfs.mapNameToFile.get(DB_PATHNAME);
    if (!file) return new Uint8Array(0);
    return new Uint8Array(file.data, 0, file.size).slice();
  }

  async close(): Promise<void> {
    await this.sqlite3.close(this.db);
  }
}

export class PreparedStatement {
  constructor(
    private readonly sqlite3: any,
    private readonly stmt: number,
  ) {}

  async run(params: unknown[]): Promise<void> {
    this.sqlite3.clear_bindings(this.stmt);
    this.sqlite3.bind_collection(this.stmt, params);
    const rc = await this.sqlite3.step(this.stmt);
    if (rc !== SQLite.SQLITE_DONE && rc !== SQLite.SQLITE_ROW) {
      throw new Error(`sqlite step failed: ${rc}`);
    }
    await this.sqlite3.reset(this.stmt);
  }

  async query<T = Record<string, unknown>>(params: unknown[]): Promise<T[]> {
    this.sqlite3.clear_bindings(this.stmt);
    this.sqlite3.bind_collection(this.stmt, params);
    const rows: T[] = [];
    let names: string[] | null = null;
    while (true) {
      const rc = await this.sqlite3.step(this.stmt);
      if (rc === SQLite.SQLITE_DONE) break;
      if (rc !== SQLite.SQLITE_ROW) throw new Error(`sqlite step failed: ${rc}`);
      names ??= this.sqlite3.column_names(this.stmt);
      const values: unknown[] = this.sqlite3.row(this.stmt);
      const obj: Record<string, unknown> = {};
      for (let i = 0; i < names!.length; i++) obj[names![i]] = values[i];
      rows.push(obj as T);
    }
    await this.sqlite3.reset(this.stmt);
    return rows;
  }

  finalize(): void {
    this.sqlite3.finalize(this.stmt);
  }
}

/** Run `fn` inside a transaction, rolling back on error. */
export async function withTransaction<T>(db: MemoryDatabase, fn: () => Promise<T>): Promise<T> {
  await db.exec('BEGIN');
  try {
    const result = await fn();
    await db.exec('COMMIT');
    return result;
  } catch (err) {
    try {
      await db.exec('ROLLBACK');
    } catch {
      // ignore rollback errors; original error wins
    }
    throw err;
  }
}
