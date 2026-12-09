#!/usr/bin/env python3
"""Simple Rust-vs-C++ Lynxer benchmark (process-level)."""
from __future__ import annotations
import argparse, os, statistics, subprocess, tempfile, time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

def run(cmd, runs, warmups):
    for _ in range(warmups):
        subprocess.run(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    samples = []
    for _ in range(runs):
        t0 = time.perf_counter()
        proc = subprocess.run(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        samples.append(time.perf_counter() - t0)
        if proc.returncode != 0:
            raise SystemExit(f"command failed: {' '.join(cmd)}")
    return {"median_s": statistics.median(samples), "p90_s": sorted(samples)[max(0,int(len(samples)*0.9)-1)]}

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--cpp", default=str(ROOT/"lynxer"/("lynxer.exe" if os.name=="nt" else "lynxer")))
    ap.add_argument("--rust", default=str(ROOT/"rust-lynxer/target/release"/("lynxer-rust.exe" if os.name=="nt" else "lynxer-rust")))
    ap.add_argument("--runs", type=int, default=7)
    ap.add_argument("--warmups", type=int, default=2)
    args = ap.parse_args()
    with tempfile.TemporaryDirectory() as td:
        loop = Path(td)/"loop.lynx"
        loop.write_text("fn setup(){}\nfn main(){\n  int i = 0;\n  int sum = 0;\n  while (i < 100000) { sum = sum + i; i = i + 1; }\n  println(sum);\n}\n")
        empty = Path(td)/"empty.lynx"
        empty.write_text("fn setup(){}\nfn main(){}\n")
        cases = [("empty", empty), ("loop", loop)]
        for name, path in cases:
            for label, binpath in [("cpp", args.cpp), ("rust", args.rust)]:
                if not Path(binpath).exists():
                    print(f"{name} {label}: missing {binpath}")
                    continue
                r = run([binpath, str(path)], args.runs, args.warmups)
                print(f"{name} {label}: median={r['median_s']:.4f}s p90={r['p90_s']:.4f}s")

if __name__ == "__main__":
    main()
