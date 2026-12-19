// Forge-agnostic repo reference and host adapter registry
// (doc/repo-host-scheme-plan.md). The archive URL carries a host-qualified
// repo: `repo=<host>/<owner>/<repo>`. Legacy two-segment `owner/repo` links
// parse with the default host (github.com).
export interface RepoRef {
  /** Forge hostname, e.g. `github.com`; default forge when unparsed: github. */
  host: string;
  owner: string;
  repo: string;
  /** Git ref; 'HEAD' resolves to the concrete default-branch sha on load.
   *  May also be a branch/tag name pre-resolution (doc/web-viewer-branch-plan). */
  ref: string;
  /**
   * Human-readable origin of a branch-initiated load, e.g.
   * `github.com/liyu1981/suwu@branch_a`. Display-only; persisted in the
   * cache meta so cards/header can show where a pinned sha came from.
   */
  source?: string;
}

/** One git forge's parsing + fetch behaviour. Future forges add one module. */
export interface HostAdapter {
  /** Hostname this adapter serves (no scheme, no www). */
  host: string;
  /** Path segments after the host -> owner/repo/ref, or null when unusable. */
  parseSegments(segments: string[]): { owner: string; repo: string; ref: string } | null;
  /**
   * Concrete commit sha for a ref: a branch/tag name resolves via the forge
   * API (404 → NotFoundError), a bare sha passes through, and an absent or
   * 'HEAD' ref resolves to the default-branch head.
   */
  resolveSha(
    owner: string,
    repo: string,
    ref?: string,
    signal?: AbortSignal,
  ): Promise<string>;
  /** Raw file URL for a ref (LFS pointer handling lives in the fetch layer). */
  rawUrl(r: RepoRef, path: string): string;
  /** LFS blob URL for a ref, when the forge exposes one. */
  mediaUrl(r: RepoRef, path: string): string;
}

export const DEFAULT_HOST = 'github.com';