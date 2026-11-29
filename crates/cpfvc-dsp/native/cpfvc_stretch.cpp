// Signalsmith StretchをRustから呼ぶための薄いCのラッパー。
// モノラル・f32の、入出力のサンプル数が等しい（時間伸長なしの）処理だけを提供する。

#include "signalsmith-stretch.h"

#include <new>

namespace {
using Stretch = signalsmith::stretch::SignalsmithStretch<float>;

// 乱数は時間伸長が2倍を超えるときにだけ使われるが、結果を決定的にするため固定の種を与える。
constexpr long kSeed = 0x43504656;  // "CPFV"
}  // namespace

extern "C" {

struct CpfvcStretch {
    Stretch stretch{kSeed};
};

CpfvcStretch *cpfvc_stretch_new(int block_samples, int interval_samples) {
    auto *s = new (std::nothrow) CpfvcStretch();
    if (s == nullptr) return nullptr;
    s->stretch.configure(1, block_samples, interval_samples, false);
    return s;
}

void cpfvc_stretch_free(CpfvcStretch *s) { delete s; }

void cpfvc_stretch_reset(CpfvcStretch *s) { s->stretch.reset(); }

int cpfvc_stretch_input_latency(const CpfvcStretch *s) { return s->stretch.inputLatency(); }

int cpfvc_stretch_output_latency(const CpfvcStretch *s) { return s->stretch.outputLatency(); }

// tonality_limit_normalized: この周波数（サンプルレートに対する比）より上の倍音は、ピッチを正確に保つより
// 自然さを優先して扱う。0なら無効。
void cpfvc_stretch_set_transpose_semitones(CpfvcStretch *s, float semitones, float tonality_limit_normalized) {
    s->stretch.setTransposeSemitones(semitones, tonality_limit_normalized);
}

// ピッチを動かしてもフォルマントは保ち（compensatePitch = true）、そのうえでsemitonesだけ動かす。
void cpfvc_stretch_set_formant_semitones(CpfvcStretch *s, float semitones) {
    s->stretch.setFormantSemitones(semitones, true);
}

void cpfvc_stretch_set_formant_base(CpfvcStretch *s, float base_freq_normalized) {
    s->stretch.setFormantBase(base_freq_normalized);
}

void cpfvc_stretch_process(CpfvcStretch *s, const float *input, float *output, int samples) {
    const float *inputs[1] = {input};
    float *outputs[1] = {output};
    s->stretch.process(inputs, samples, outputs, samples);
}

}  // extern "C"
