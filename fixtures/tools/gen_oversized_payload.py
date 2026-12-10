#!/usr/bin/env python3
"""Deterministic oversized-payload generator for atrain tests.

Produces diff-shaped text that mimics the large `summary.diffs` payloads
observed in opencode (single rows up to ~79 MB). The output is fully
determined by the seed, so tests can generate the same payload repeatedly
and assert exact chunk round-trips.

The oversized payload is generated at test time (never committed) so normal
CI stays small.

Usage:
  python3 gen_oversized_payload.py [--bytes N] [--seed S] [--out PATH]

Defaults: 8 MiB, seed 0xAB17A1N (written to stdout unless --out is given).
"""

import argparse
import hashlib
import sys

DEFAULT_SEED = 0xAB17A1


def gen_payload(nbytes: int, seed: int) -> str:
    """Generate exactly >= nbytes of deterministic diff-shaped text."""
    chunks = []
    total = 0
    file_no = 0
    h = hashlib.blake2b(digest_size=8)
    h.update(seed.to_bytes(8, "big"))
    while total < nbytes:
        file_no += 1
        digest = h.hexdigest()
        header = (
            f"diff --git a/pkg{file_no % 97}/module_{digest}.rs "
            f"b/pkg{file_no % 97}/module_{digest}.rs\n"
            f"index {digest}..{digest[::-1]} 100644\n"
            f"--- a/pkg{file_no % 97}/module_{digest}.rs\n"
            f"+++ b/pkg{file_no % 97}/module_{digest}.rs\n"
        )
        chunks.append(header)
        total += len(header)
        # 20 deterministic hunks per file
        for hunk in range(20):
            line = (
                f"@@ -{hunk * 12 + 1},{12} +{hunk * 12 + 1},{12} @@ fn synthetic_{digest}_{hunk}()\n"
            )
            chunks.append(line)
            total += len(line)
            for ctx in range(12):
                change = "+" if (ctx + hunk) % 3 == 0 else ("-" if (ctx + hunk) % 5 == 0 else " ")
                body = (
                    f"{change}    let v{ctx} = compute({digest}, {hunk}, {ctx}); "
                    f"// seed={seed} file={file_no} hunk={hunk}\n"
                )
                chunks.append(body)
                total += len(body)
    text = "".join(chunks)
    # Trim to approximately nbytes on a line boundary (deterministic).
    if len(text) > nbytes:
        cut = text.rfind("\n", 0, nbytes)
        text = text[: cut + 1]
    return text


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--bytes", type=int, default=8 * 1024 * 1024, help="approximate payload size")
    ap.add_argument("--seed", type=int, default=DEFAULT_SEED, help="deterministic seed")
    ap.add_argument("--out", help="output file (default: stdout)")
    args = ap.parse_args()

    text = gen_payload(args.bytes, args.seed)
    if args.out:
        with open(args.out, "w", encoding="utf-8") as f:
            f.write(text)
        print(f"wrote {len(text)} bytes to {args.out}", file=sys.stderr)
    else:
        sys.stdout.write(text)
    return 0


if __name__ == "__main__":
    sys.exit(main())