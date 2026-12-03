"""Splits each AMI test meeting (fetch_ami.sh) into halves, to learn voices
from one and recognise people in calls built from the other when no other
session of the same people is at hand: <out>/learn/<m>_h1.wav (+ .rttm, file
id <m>_h1) and <out>/src/<m>_h2.wav (+ .rttm, times from 0).

    python -I split_halves.py data data/halves
"""
import array
import os
import sys
import wave

RATE = 16000
data, out = sys.argv[1:3]
for sub in ("learn", "src"):
    os.makedirs(os.path.join(out, sub), exist_ok=True)
for m in ["ES2004a", "IS1009a", "TS3003a"]:
    with wave.open(os.path.join(data, f"ami_{m}.wav"), "rb") as w:
        pcm = array.array("h", w.readframes(w.getnframes()))
    half = len(pcm) // 2
    turns = []
    for line in open(os.path.join(data, f"ami_{m}.rttm"), encoding="utf-8"):
        p = line.split()
        if p and p[0] == "SPEAKER":
            turns.append((float(p[3]), float(p[4]), p[7]))
    cut = half / RATE
    for name, sub, lo, hi, samples in [
        (f"{m}_h1", "learn", 0.0, cut, pcm[:half]),
        (f"{m}_h2", "src", cut, 1e9, pcm[half:]),
    ]:
        with wave.open(os.path.join(out, sub, name + ".wav"), "wb") as w:
            w.setnchannels(1)
            w.setsampwidth(2)
            w.setframerate(RATE)
            w.writeframes(samples.tobytes())
        with open(os.path.join(out, sub, name + ".rttm"), "w", encoding="utf-8") as f:
            for s, d, spk in turns:
                e = min(s + d, hi)
                s = max(s, lo)
                if e - s > 0.05:
                    f.write(f"SPEAKER {name} 1 {s - lo:.3f} {e - s:.3f} <NA> <NA> {spk} <NA> <NA>\n")
        print(name, len(samples) / RATE)
