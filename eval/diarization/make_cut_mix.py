"""A many-person call from AMI halves: each person's speech with everyone
else's cut out, optionally chopped into turns of at most --max-turn s, taken
in turn with uneven participation, through Opus.

    python -I make_cut_mix.py data/halves/test/short10 \
        data/halves/src/ES2004a_h2 data/halves/src/IS1009a_h2 \
        data/halves/src/TS3003a_h2 --speakers 10 --minutes 8 [--max-turn 3] [--seed 3]

Unlike make_mix.py, it doesn't need turns nobody overlaps, which halves of
AMI meetings have few of. RTTM speaker names are AMI participant ids, as in
split_halves.py's learn files. Needs ffmpeg.
"""
import argparse
import array
import os
import random
import subprocess
import wave

RATE = 16000


def read(path):
    with wave.open(path, "rb") as w:
        return array.array("h", w.readframes(w.getnframes()))


def pieces_of(rttm):
    turns = []
    for line in open(rttm, encoding="utf-8"):
        p = line.split()
        if p and p[0] == "SPEAKER":
            s = round(float(p[3]) * 1000)
            turns.append((s, s + round(float(p[4]) * 1000), p[7]))
    out = {}
    for s, e, k in turns:
        parts = [(s, e)]
        for s2, e2, k2 in turns:
            if k2 == k or e2 <= s or s2 >= e:
                continue
            parts = [q for a, b in parts for q in ((a, min(b, s2)), (max(a, e2), b)) if q[1] > q[0]]
        out.setdefault(k, []).extend(q for q in parts if q[1] - q[0] >= 500)
    return out


ap = argparse.ArgumentParser()
ap.add_argument("out")
ap.add_argument("sources", nargs="+")
ap.add_argument("--speakers", type=int, default=10)
ap.add_argument("--minutes", type=float, default=6)
ap.add_argument("--max-turn", type=float, default=0)
ap.add_argument("--seed", type=int, default=3)
a = ap.parse_args()
rng = random.Random(a.seed)
pool = {}
audio = []
for i, src in enumerate(a.sources):
    audio.append(read(src + ".wav"))
    for k, parts in pieces_of(src + ".rttm").items():
        for s, e in parts:
            step = int(a.max_turn * 1000) if a.max_turn else e - s
            for t in range(s, e, step):
                if min(e, t + step) - t >= 500:
                    pool.setdefault(k, []).append((i, t, min(e, t + step)))
speakers = sorted(pool, key=lambda k: -sum(e - s for _, s, e in pool[k]))[: a.speakers]
rng.shuffle(speakers)
weights = [30, 15, 12, 10, 8, 8, 6, 5, 4, 2][: len(speakers)]
for k in speakers:
    rng.shuffle(pool[k])
mix, rttm, last = array.array("h"), [], None
while len(mix) < a.minutes * 60 * RATE:
    k = rng.choices(speakers, weights=weights)[0]
    if k == last or not pool[k]:
        if all(not pool[s] for s in speakers if s != last):
            break
        continue
    i, s, e = pool[k].pop()
    mix.extend([0] * (rng.randint(200, 800) * RATE // 1000))
    start = len(mix)
    mix.extend(audio[i][s * RATE // 1000 : e * RATE // 1000])
    rttm.append((start, len(mix), k))
    last = k
mix.extend([0] * RATE)
os.makedirs(os.path.dirname(os.path.abspath(a.out)), exist_ok=True)
raw = a.out + ".raw.wav"
with wave.open(raw, "wb") as w:
    w.setnchannels(1)
    w.setsampwidth(2)
    w.setframerate(RATE)
    w.writeframes(mix.tobytes())
ff = ["ffmpeg", "-hide_banner", "-loglevel", "error", "-y"]
subprocess.run(ff + ["-i", raw, "-c:a", "libopus", "-b:a", "24k", a.out + ".opus"], check=True)
subprocess.run(ff + ["-i", a.out + ".opus", "-ar", str(RATE), "-ac", "1", a.out + ".wav"], check=True)
os.remove(raw)
os.remove(a.out + ".opus")
fid = os.path.basename(a.out)
with open(a.out + ".rttm", "w", encoding="utf-8") as f:
    for s, e, k in rttm:
        f.write(f"SPEAKER {fid} 1 {s / RATE:.3f} {(e - s) / RATE:.3f} <NA> <NA> {k} <NA> <NA>\n")
talk = {k: sum(e - s for s, e, kk in rttm if kk == k) / RATE for k in speakers}
print(f"{fid}: {len(mix) / RATE:.0f} s, {len(rttm)} turns; " + ", ".join(f"{k} {v:.0f}s" for k, v in sorted(talk.items(), key=lambda kv: -kv[1])))
