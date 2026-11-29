"""変換前と変換後のWAVを比較し、ピッチとフォルマントが指定どおりに動いたかを数値で示す。

- F0: Praat（parselmouth）の自己相関法で推定し、両方で有声のフレームについてF0の比をセントで求める。
- フォルマント: LPC（16kHzに落として次数18、自己相関法）の根から第1〜第3フォルマントを推定し、
  両方で有声のフレームについて比を半音で求める。
- 2つのファイルは同じ時刻にそろっている前提（cpfvc-cliの出力は遅延を差し引いてある）。

使い方: python eval/analyze.py <before.wav> <after.wav> [--pitch 10] [--formant 3]
"""

import argparse
import sys

import numpy as np
import parselmouth
import scipy.signal
import soundfile as sf

LPC_SR = 16000
LPC_ORDER = 18
FRAME = 0.025
HOP = 0.010


def load(path):
    x, sr = sf.read(path, dtype="float64", always_2d=True)
    return x[:, 0], sr


def f0_track(x, sr):
    snd = parselmouth.Sound(x, sampling_frequency=sr)
    pitch = snd.to_pitch_ac(time_step=HOP, pitch_floor=60, pitch_ceiling=800)
    times = pitch.xs()
    f0 = pitch.selected_array["frequency"]
    return times, np.where(f0 > 0, f0, np.nan)


def lpc_formants(x, sr):
    """フレームごとの第1〜第3フォルマント（Hz）。有声でないフレームはnan。"""
    y = scipy.signal.resample_poly(x, LPC_SR, sr)
    y = scipy.signal.lfilter([1, -0.97], [1], y)  # プリエンファシス
    n = int(FRAME * LPC_SR)
    hop = int(HOP * LPC_SR)
    win = np.hamming(n)
    times, out = [], []
    for start in range(0, len(y) - n, hop):
        frame = y[start : start + n] * win
        times.append((start + n / 2) / LPC_SR)
        if np.sum(frame**2) < 1e-6:
            out.append([np.nan] * 3)
            continue
        r = np.correlate(frame, frame, "full")[n - 1 : n + LPC_ORDER]
        a = levinson(r, LPC_ORDER)
        roots = np.roots(a)
        roots = roots[np.imag(roots) > 0]
        freqs = np.angle(roots) * LPC_SR / (2 * np.pi)
        bws = -np.log(np.abs(roots)) * LPC_SR / np.pi
        cand = sorted(f for f, b in zip(freqs, bws) if 90 < f < 5000 and b < 400)
        out.append((cand + [np.nan] * 3)[:3])
    return np.array(times), np.array(out)


def levinson(r, order):
    a = np.zeros(order + 1)
    a[0] = 1.0
    e = r[0]
    for i in range(1, order + 1):
        k = -(r[i] + np.dot(a[1:i], r[i - 1 : 0 : -1])) / e
        a[1 : i + 1] = a[1 : i + 1] + k * a[i - 1 :: -1][: i]
        e *= 1 - k * k
    return a


def interp(times, values, at):
    return np.interp(at, times, values, left=np.nan, right=np.nan)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("before")
    ap.add_argument("after")
    ap.add_argument("--pitch", type=float, default=0.0, help="expected pitch shift (semitones)")
    ap.add_argument("--formant", type=float, default=0.0, help="expected formant shift (semitones)")
    args = ap.parse_args()

    x, sr = load(args.before)
    y, sr2 = load(args.after)
    if sr != sr2:
        sys.exit("sample rates differ")
    n = min(len(x), len(y))
    x, y = x[:n], y[:n]

    tx, fx = f0_track(x, sr)
    ty, fy = f0_track(y, sr)
    fy = interp(ty, fy, tx)
    both = ~np.isnan(fx) & ~np.isnan(fy)
    cents = 1200 * np.log2(fy[both] / fx[both])
    voiced_ratio = np.mean(~np.isnan(fy[~np.isnan(fx)])) if np.any(~np.isnan(fx)) else 0

    print(f"F0: {np.sum(both)} voiced frames, input median {np.nanmedian(fx):.1f} Hz, "
          f"output median {np.nanmedian(fy):.1f} Hz")
    if np.any(both):
        err = cents - 100 * args.pitch
        print(f"  shift median {np.median(cents) / 100:+.2f} st (expected {args.pitch:+.2f}), "
              f"error median {np.median(err):+.1f} cents, |error| p90 {np.percentile(np.abs(err), 90):.1f} cents")
        print(f"  frames off by more than 50 cents: {100 * np.mean(np.abs(err) > 50):.1f}% "
              f"(octave errors {100 * np.mean(np.abs(np.abs(err) - 1200) < 150):.1f}%)")
    print(f"  output still voiced in {100 * voiced_ratio:.0f}% of input voiced frames")

    lx_t, lx = lpc_formants(x, sr)
    ly_t, ly = lpc_formants(y, sr)
    voiced_at = interp(tx, (~np.isnan(fx)).astype(float), lx_t) > 0.5
    for i in range(3):
        a = lx[:, i]
        b = interp(ly_t, ly[:, i], lx_t)
        m = voiced_at & ~np.isnan(a) & ~np.isnan(b)
        if not np.any(m):
            print(f"F{i + 1}: no frames")
            continue
        st = 12 * np.log2(b[m] / a[m])
        print(f"F{i + 1}: input median {np.median(a[m]):.0f} Hz, output median {np.median(b[m]):.0f} Hz, "
              f"shift median {np.median(st):+.2f} st (expected {args.formant:+.2f})")


if __name__ == "__main__":
    main()
