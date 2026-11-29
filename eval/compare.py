"""声の録音から、聴き比べ用の変換結果と数値の評価をまとめて作る。

入力のWAVごとに、Signalsmith Stretchの窓の長さ（--blocks）を変えて変換し、
<out_dir>/<入力名>/ に保存する。数値の評価（eval/analyze.pyと同じ内容）はreport.txtに書く。

声の録音はリポジトリに入れない。入力と出力はリポジトリの外のフォルダを指定する。

使い方:
  python eval/compare.py <out_dir> <voice1.wav> [voice2.wav ...]
      [--pitch 8] [--formant 3] [--blocks 2560,3072,4096] [--cli target/release/cpfvc-cli]
"""

import argparse
import contextlib
import io
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import analyze  # noqa: E402


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("out_dir")
    ap.add_argument("inputs", nargs="+")
    ap.add_argument("--pitch", type=float, default=8.0)
    ap.add_argument("--formant", type=float, default=3.0)
    ap.add_argument("--blocks", default="2560,3072,4096")
    ap.add_argument("--cli", default="target/release/cpfvc-cli")
    ap.add_argument("--no-denoise", action="store_true")
    args = ap.parse_args()

    out_dir = Path(args.out_dir)
    blocks = [int(b) for b in args.blocks.split(",")]
    for inp in map(Path, args.inputs):
        dest = out_dir / inp.stem
        dest.mkdir(parents=True, exist_ok=True)
        report = []
        # 比較の基準として、ノイズ除去だけを通したもの（ピッチ・フォルマントなし）も作る。
        variants = [("denoise_only", ["--no-pitch", "--no-formant"])]
        for b in blocks:
            tag = f"p{args.pitch:+g}_f{args.formant:+g}_block{b}"
            variants.append((tag, ["--pitch", str(args.pitch), "--formant", str(args.formant), "--block", str(b)]))
        reference = dest / "denoise_only.wav"
        for tag, extra in variants:
            out = dest / f"{tag}.wav"
            cmd = [args.cli, "convert", str(inp), str(out), *extra]
            if args.no_denoise:
                cmd.append("--no-denoise")
            r = subprocess.run(cmd, capture_output=True, text=True)
            if r.returncode != 0:
                sys.exit(r.stderr)
            report.append(f"== {tag}\n{r.stderr.strip()}")
            if tag != "denoise_only":
                buf = io.StringIO()
                sys.argv = ["analyze", str(reference), str(out), "--pitch", str(args.pitch),
                            "--formant", str(args.formant)]
                with contextlib.redirect_stdout(buf):
                    analyze.main()
                report.append(buf.getvalue().strip())
        (dest / "report.txt").write_text("\n".join(report) + "\n", encoding="utf-8")
        print(f"{inp.name}: wrote {len(variants)} files and report.txt to {dest}")


if __name__ == "__main__":
    main()
