#!/usr/bin/env python3
"""Temporary (prompt 22): compare.py BASE NEW [prefix]. Prints only the differences, then a summary."""
import sys
from pathlib import Path
import numpy as np

base, new = Path(sys.argv[1]), Path(sys.argv[2])
prefix = sys.argv[3] if len(sys.argv) > 3 else ""

def lag(a, b, ch, span=6000):
    """Shift of b against a, in frames, from the first channel (positive: b is later)."""
    a, b = a[::ch].astype(float), b[::ch].astype(float)
    if not a.any() or not b.any():
        return 0
    n = 1 << int(np.ceil(np.log2(len(a) + len(b))))
    c = np.fft.irfft(np.conj(np.fft.rfft(a, n)) * np.fft.rfft(b, n), n)
    span = min(span, n // 2 - 1)
    lags = np.r_[0:span + 1, -span:0]
    return int(lags[np.argmax(c[lags])])

total = same = 0
worst = 0.0
for p in sorted(base.glob(prefix + "*")):
    if p.suffix == ".f32":
        continue
    total += 1
    q = new / p.name
    if not q.exists():
        print(p.name, "MISSING"); continue
    if p.suffix == ".rgba":
        d = np.abs(np.frombuffer(p.read_bytes(), np.uint8).astype(int)
                   - np.frombuffer(q.read_bytes(), np.uint8))
        if d.any():
            print(p.name, f"max channel diff {d.max()}, {np.count_nonzero(d)} values")
        else:
            same += 1
        continue
    ti, tn = p.read_text(), q.read_text()
    a = np.fromfile(p.with_suffix(".f32"), "<f4"); b = np.fromfile(q.with_suffix(".f32"), "<f4")
    if ti == tn and a.tobytes() == b.tobytes():
        same += 1; continue
    msg = [p.stem]
    if ti != tn:
        msg.append(f"\n  base {ti.strip()!r}\n  new  {tn.strip()!r}\n ")
    if len(a) and len(b):
        ch = int(ti.split("channels=")[1].split()[0])
        m = min(len(a), len(b))
        d = float(np.abs(a[:m] - b[:m]).max()); worst = max(worst, d)
        msg.append(f"lag={lag(a, b, ch)} maxdiff={d:.3g} samples {len(a)}->{len(b)}")
    print(*msg)
print(f"{same}/{total} identical, largest sample difference {worst:.3g}")
