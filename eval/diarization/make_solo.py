"""Builds one-voice call tracks, the call side of a 1:1, from the AMI
meetings (fetch_ami.sh): each person's speech with anyone else's cut out, in
its original order, with 0.5-5 s of silence between turns (where the user
would talk), through Opus 24 kbit/s like call audio. Each should come out as
one speaker and no "Others" lines.

    python -I make_solo.py data data/solo [--minutes 5]

Writes <out>/solo_<meeting>_<speaker>/system.wav, a recording folder for
`quill-cli transcribe --diarize`, and <out>/solo_<meeting>_<speaker>.rttm.
Needs ffmpeg.
"""

import argparse
import array
import os
import random
import subprocess
import sys
import wave

RATE = 16000


def read_wav(path):
    with wave.open(path, "rb") as w:
        assert w.getframerate() == RATE and w.getnchannels() == 1
        samples = array.array("h", w.readframes(w.getnframes()))
    if sys.byteorder == "big":
        samples.byteswap()
    return samples


def turns(rttm):
    out = []
    for line in open(rttm, encoding="utf-8"):
        p = line.split()
        if p and p[0] == "SPEAKER":
            s = round(float(p[3]) * 1000)
            out.append((s, s + round(float(p[4]) * 1000), p[7]))
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("data")
    ap.add_argument("out")
    ap.add_argument("--minutes", type=float, default=5)
    args = ap.parse_args()
    rng = random.Random(7)
    for m in ["ES2004a", "IS1009a", "TS3003a"]:
        audio = read_wav(os.path.join(args.data, f"ami_{m}.wav"))
        all_turns = turns(os.path.join(args.data, f"ami_{m}.rttm"))
        for spk in sorted({t[2] for t in all_turns}):
            # Their turns with anyone else's speech cut out.
            others = sorted((s, e) for s, e, k in all_turns if k != spk)
            mine = []
            for s, e, k in sorted(all_turns):
                if k != spk:
                    continue
                pieces = [(s, e)]
                for s2, e2 in others:
                    if e2 <= s or s2 >= e:
                        continue
                    pieces = [
                        part
                        for a, b in pieces
                        for part in ((a, min(b, s2)), (max(a, e2), b))
                        if part[1] - part[0] > 0
                    ]
                mine.extend(p for p in pieces if p[1] - p[0] >= 200)
            mix = array.array("h")
            rttm = []
            for s, e in mine:
                if len(mix) >= args.minutes * 60 * RATE:
                    break
                mix.extend([0] * (rng.randint(500, 5000) * RATE // 1000))
                start = len(mix)
                mix.extend(audio[s * RATE // 1000 : e * RATE // 1000])
                rttm.append((start, len(mix)))
            mix.extend([0] * RATE)
            d = os.path.join(args.out, f"solo_{m}_{spk}")
            os.makedirs(d, exist_ok=True)
            raw = os.path.join(d, "raw.wav")
            with wave.open(raw, "wb") as w:
                w.setnchannels(1)
                w.setsampwidth(2)
                w.setframerate(RATE)
                w.writeframes(mix.tobytes())
            opus = os.path.join(d, "call.opus")
            ff = ["ffmpeg", "-hide_banner", "-loglevel", "error", "-y"]
            subprocess.run(ff + ["-i", raw, "-c:a", "libopus", "-b:a", "24k", opus], check=True)
            subprocess.run(ff + ["-i", opus, "-ar", str(RATE), "-ac", "1", os.path.join(d, "system.wav")], check=True)
            os.remove(raw)
            os.remove(opus)
            with open(d + ".rttm", "w", encoding="utf-8") as f:
                for s, e in rttm:
                    f.write(f"SPEAKER x 1 {s / RATE:.3f} {(e - s) / RATE:.3f} <NA> <NA> {spk} <NA> <NA>\n")
            speech = sum(e - s for s, e in rttm) / RATE
            print(f"{d}: {len(rttm)} turns, {speech:.0f} s speech, {len(mix) / RATE:.0f} s")


if __name__ == "__main__":
    main()
