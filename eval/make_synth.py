"""試験用の合成音を作る。

母音（あ・い・う・え・お）の典型的なフォルマントを持つ調波の合成音を、指定のF0で作る。
声の録音を使えない環境（CI等）での評価用。

使い方: python eval/make_synth.py <out.wav> [--f0 120] [--seconds 6]
"""

import argparse

import numpy as np
import soundfile as sf

SR = 48000

# 成人男性の母音のフォルマント（Hz）と帯域幅の目安。
VOWELS = {
    "a": [(730, 90), (1090, 110), (2440, 170)],
    "i": [(270, 60), (2290, 100), (3010, 200)],
    "u": [(300, 60), (870, 100), (2240, 150)],
    "e": [(530, 70), (1840, 110), (2480, 170)],
    "o": [(570, 80), (840, 100), (2410, 160)],
}


def vowel(f0: float, seconds: float, formants, rng) -> np.ndarray:
    n = int(seconds * SR)
    t = np.arange(n) / SR
    # 自然な揺らぎ（5Hzのビブラート1%と、ゆっくりした変化）。
    f = f0 * (1 + 0.01 * np.sin(2 * np.pi * 5 * t) + 0.03 * np.sin(2 * np.pi * 0.3 * t))
    phase = np.cumsum(f) / SR
    out = np.zeros(n)
    k = 1
    while k * f0 * 1.05 < 10000:
        h = k * f
        env = sum(1 / (1 + ((h - fc) / bw) ** 2) for fc, bw in formants)
        # 声門の音源の傾き（−12dB/oct）。
        out += env * np.sin(2 * np.pi * k * phase) / k**2
        k += 1
    # 立ち上がりと立ち下がり。
    ramp = int(0.02 * SR)
    win = np.ones(n)
    win[:ramp] = np.linspace(0, 1, ramp)
    win[-ramp:] = np.linspace(1, 0, ramp)
    out *= win
    out += 0.001 * rng.standard_normal(n)
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("out")
    ap.add_argument("--f0", type=float, default=120.0)
    ap.add_argument("--seconds", type=float, default=1.2, help="length of each vowel")
    args = ap.parse_args()
    rng = np.random.default_rng(1)
    gap = np.zeros(int(0.2 * SR))
    parts = []
    for name in "aiueo":
        parts += [vowel(args.f0, args.seconds, VOWELS[name], rng), gap]
    x = np.concatenate(parts)
    x *= 0.3 / np.max(np.abs(x))
    sf.write(args.out, x.astype(np.float32), SR, subtype="FLOAT")


if __name__ == "__main__":
    main()
