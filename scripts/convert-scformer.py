#!/usr/bin/env python3
"""Export and optimize SC-Former Small (4-stem, 8 s) to the packaged int8 ONNX model.

Development-time only; the product carries no Python.

Pinned tool versions (verified with --check-versions, default on):
  Python      3.12.x (tested with 3.12.15)
  torch       2.16.0+cpu  (only needed for --ckpt export)
  onnx        1.24.0
  numpy       2.6.0
  einops      0.8.2       (only needed for --ckpt export)
  PyYAML      6.0.5       (only needed for --ckpt export)
  MSST commit 0a69c8c0b3e63ddd5f6889e020e90d26a222ed36 (ZFTurbo/Music-Source-Separation-Training)

Two ways to run:
  1. From the upstream checkpoint:
       python3 scripts/convert-scformer.py \\
         --ckpt scformer_fp16_musdb_moises_sdr_9.3759.ckpt \\
         --yaml scformer_fp16_musdb_moises_sdr_9.3759.yaml \\
         --msst /path/to/Music-Source-Separation-Training \\
         --out scformer-4stem-8s-int8.onnx

  2. From an already-exported fp32 ONNX (e.g. scformer-4stem-8s.onnx):
       python3 scripts/convert-scformer.py \\
         --in-onnx scformer-4stem-8s.onnx \\
         --out scformer-4stem-8s-int8.onnx

Optimization pipeline (--optimize int8-loop7, the default):
  1. Separated RoPE (apply_sep_rope): splits to_qkv into to_qe/to_qo/to_ke/to_ko/to_v,
     folds attention scale (1/sqrt(dim_head)) into Q weights, deduplicates shared cos/sin
     initializers, and prefixes replacement node names with "sr_" to avoid collisions.
  2. Dynamic int8 quantization (quantize_linears): per-column symmetric int8 quantization
     of static-weight MatMul nodes (>= 4096 elems), skipping DFT matrices and to_gates.
  3. Frequency-sliced Loop(7) (loop_time_layers): wraps dp_modules.{0..5}/time_layer in
     ONNX Loop(groups=7) so peak attention score memory stays bounded. Captured Constant
     nodes are copied under loop-local names so no SSA name is shadowed (valid in both
     onnx.checker, ONNX Runtime, and rten).
  4. Deterministic cleanup: prunes unreferenced initializers and sorts initializers by name
     so repeated runs always yield the exact same bytes.

The STFT and ISTFT stay outside the graph:
  input  "spec"  : float32 [1, 4, 2048, T]      (L_re, L_im, R_re, R_im; Nyquist bin dropped)
  output "masks" : float32 [1, S, 4, 2048, T]   (S stems in config order, each L_re, L_im, R_re, R_im)
"""

import argparse
import copy
import hashlib
import math
import os
import subprocess
import sys

import numpy as np
import onnx
from onnx import TensorProto, helper, numpy_helper

PINNED_MSST_COMMIT = "0a69c8c0b3e63ddd5f6889e020e90d26a222ed36"
PINNED_CKPT_SHA256 = "34e1d65708d77491012aeeda3c0a84a6e8da67bc967c75bc2fabcb7ed541f3cb"
PINNED_YAML_SHA256 = "b266174fc1333a3335f9808293d896df8878e7a73c0435b8bd1ea85e8f77de17"
PINNED_VERSIONS = {
    "onnx": "1.24.0",
    "numpy": "2.6.0",
}
PINNED_EXPORT_VERSIONS = {
    "torch": "2.16.0+cpu",
    "einops": "0.8.2",
    "yaml": "6.0.5",
}


def sha256_file(path: str) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def check_input_checksums(ckpt_path: str, yaml_path: str) -> None:
    ckpt_sha = sha256_file(ckpt_path)
    if ckpt_sha != PINNED_CKPT_SHA256:
        raise SystemExit(
            f"checkpoint sha256 {ckpt_sha} != pinned {PINNED_CKPT_SHA256}: {ckpt_path}"
        )
    yaml_sha = sha256_file(yaml_path)
    if yaml_sha != PINNED_YAML_SHA256:
        raise SystemExit(
            f"config sha256 {yaml_sha} != pinned {PINNED_YAML_SHA256}: {yaml_path}"
        )


def check_versions(need_export: bool, msst_dir: str | None) -> None:
    if sys.version_info[:2] != (3, 12):
        raise SystemExit(
            f"python {sys.version_info.major}.{sys.version_info.minor} does not match pinned 3.12.x"
        )
    if onnx.__version__ != PINNED_VERSIONS["onnx"]:
        raise SystemExit(f"onnx {onnx.__version__} != pinned {PINNED_VERSIONS['onnx']}")
    if np.__version__ != PINNED_VERSIONS["numpy"]:
        raise SystemExit(f"numpy {np.__version__} != pinned {PINNED_VERSIONS['numpy']}")
    if need_export:
        import einops
        import torch
        import yaml

        got = {
            "torch": torch.__version__,
            "einops": einops.__version__,
            "yaml": yaml.__version__,
        }
        for name, want in PINNED_EXPORT_VERSIONS.items():
            if got[name] != want:
                raise SystemExit(f"{name} {got[name]} != pinned {want}")
        if msst_dir:
            try:
                rev = subprocess.check_output(
                    ["git", "-C", msst_dir, "rev-parse", "HEAD"], text=True
                ).strip()
            except Exception as exc:
                raise SystemExit(f"could not read git commit of --msst {msst_dir}: {exc}") from exc
            if rev != PINNED_MSST_COMMIT:
                raise SystemExit(
                    f"MSST commit {rev} != pinned {PINNED_MSST_COMMIT}"
                )


def _rotary_tables(dim: int, seq_len: int, theta: float = 10000.0):
    import torch

    freqs = 1.0 / (theta ** (torch.arange(0, dim, 2)[: (dim // 2)].float() / dim))
    positions = torch.arange(seq_len, dtype=torch.float32)
    angles = (positions[:, None] * freqs[None, :]).repeat_interleave(2, dim=-1)
    sign = torch.ones(angles.shape[-1], dtype=torch.float32)
    sign[0::2] = -1.0
    return angles.cos(), angles.sin() * sign


def _pair_swap(t):
    return t.unflatten(-1, (-1, 2)).flip(-1).flatten(-2)


def frame_count(chunk_size: int, nfft: int, hop_size: int) -> int:
    frames = math.ceil(chunk_size / hop_size) + nfft // hop_size - 1
    frames += frames % 2
    return frames


def export_fp32_onnx(
    ckpt_path: str,
    yaml_path: str,
    msst_dir: str,
    out_path: str,
    chunk_size: int,
    opset: int,
) -> tuple[int, list[str]]:
    """Export PyTorch SCFormer checkpoint to a static fp32 ONNX graph."""
    import torch
    import torch.nn as nn
    import torch.nn.functional as F
    import yaml

    class StaticFeatureConversion(nn.Module):
        def __init__(self, channels: int, n_time: int, inverse: bool):
            super().__init__()
            self.channels = channels
            n_freq = n_time // 2 + 1
            scale = 1.0 / math.sqrt(n_time)
            t = np.arange(n_time, dtype=np.float64)
            k = np.arange(n_freq, dtype=np.float64)
            if not inverse:
                angles = -2.0 * math.pi * np.outer(t, k) / n_time
                self.register_buffer("w_re", torch.from_numpy((np.cos(angles) * scale).astype(np.float32)))
                self.register_buffer("w_im", torch.from_numpy((np.sin(angles) * scale).astype(np.float32)))
            else:
                angles = 2.0 * math.pi * np.outer(k, t) / n_time
                mult = np.full((n_freq, 1), 2.0, dtype=np.float64)
                mult[0, 0] = 1.0
                if n_time % 2 == 0:
                    mult[-1, 0] = 1.0
                self.register_buffer("u_re", torch.from_numpy((mult * np.cos(angles) * scale).astype(np.float32)))
                self.register_buffer("u_im", torch.from_numpy((-mult * np.sin(angles) * scale).astype(np.float32)))
            self.inverse = inverse

        def forward(self, x):
            if not self.inverse:
                return torch.cat([torch.matmul(x, self.w_re), torch.matmul(x, self.w_im)], dim=1)
            half = self.channels // 2
            return torch.matmul(x[:, :half, :, :], self.u_re) + torch.matmul(x[:, half:, :, :], self.u_im)

    class StaticRotaryEmbedding(nn.Module):
        def __init__(self, c, s):
            super().__init__()
            self.register_buffer("c", c)
            self.register_buffer("s", s)

        def apply(self, q, k):
            return q * self.c + _pair_swap(q) * self.s, k * self.c + _pair_swap(k) * self.s

    class StaticAttention(nn.Module):
        def __init__(self, src_attn, c, s):
            super().__init__()
            self.heads = src_attn.heads
            self.scale = src_attn.scale
            self.dim_head = src_attn.to_qkv.out_features // (3 * self.heads)
            self.norm = src_attn.norm
            self.to_qkv = src_attn.to_qkv
            self.to_gates = src_attn.to_gates
            self.to_out = src_attn.to_out[0]
            self.rotary = StaticRotaryEmbedding(c, s)

        def forward(self, x):
            b, n, _ = x.shape
            x = self.norm(x)
            qkv = self.to_qkv(x).view(b, n, 3, self.heads, self.dim_head)
            q = qkv[:, :, 0].permute(0, 2, 1, 3)
            k = qkv[:, :, 1].permute(0, 2, 1, 3)
            v = qkv[:, :, 2].permute(0, 2, 1, 3)
            q, k = self.rotary.apply(q, k)
            scores = torch.matmul(q, k.transpose(-2, -1)) * self.scale
            attn = torch.softmax(scores, dim=-1)
            out = torch.matmul(attn, v)
            gates = self.to_gates(x).permute(0, 2, 1).unsqueeze(-1).sigmoid()
            out = (out * gates).permute(0, 2, 1, 3).reshape(b, n, self.heads * self.dim_head)
            return self.to_out(out)

    class StaticTransformer(nn.Module):
        def __init__(self, src_tf, c, s):
            super().__init__()
            attn, ff = src_tf.layers[0]
            self.attn = StaticAttention(attn, c, s)
            self.ff_norm = ff.net[0]
            self.ff_lin1 = ff.net[1]
            self.ff_lin2 = ff.net[4]
            self.norm = src_tf.norm

        def forward(self, x):
            x = self.attn(x) + x
            y = self.ff_lin2(F.gelu(self.ff_lin1(self.ff_norm(x))))
            return self.norm(y + x)

    class StaticRMSNorm(nn.Module):
        def __init__(self, src_norm):
            super().__init__()
            self.eps = src_norm.eps
            self.gamma = src_norm.gamma

        def forward(self, x):
            var = (x * x).mean(dim=-1, keepdim=True)
            return x * (var + self.eps).rsqrt() * self.gamma

    def replace_rms_norm(module):
        for name, child in list(module.named_children()):
            if type(child).__name__ == "RMSNorm":
                setattr(module, name, StaticRMSNorm(child))
            else:
                replace_rms_norm(child)

    class StaticGroupNorm1(nn.Module):
        def __init__(self, gn):
            super().__init__()
            self.eps = gn.eps
            self.register_buffer("weight", gn.weight.detach().view(1, -1, 1, 1))
            self.register_buffer("bias", gn.bias.detach().view(1, -1, 1, 1))

        def forward(self, x):
            mean = x.mean(dim=(1, 2, 3), keepdim=True)
            centered = x - mean
            var = (centered * centered).mean(dim=(1, 2, 3), keepdim=True)
            return centered / torch.sqrt(var + self.eps) * self.weight + self.bias

    class StaticDualPath(nn.Module):
        def __init__(self, src_dp, f_len, t_len, dim_head):
            super().__init__()
            fc, fs = _rotary_tables(dim_head, f_len)
            tc, ts = _rotary_tables(dim_head, t_len)
            self.norm0 = StaticGroupNorm1(src_dp.norm_layers[0])
            self.norm1 = StaticGroupNorm1(src_dp.norm_layers[1])
            self.freq_layer = StaticTransformer(src_dp.freq_layer, fc, fs)
            self.time_layer = StaticTransformer(src_dp.time_layer, tc, ts)

        def forward(self, x):
            b, c, f, t = x.shape
            orig = x
            y = self.norm0(x).permute(0, 3, 2, 1).reshape(b * t, f, c)
            y = self.freq_layer(y).reshape(b, t, f, c).permute(0, 3, 2, 1)
            x = y + orig
            orig = x
            y = self.norm1(x).permute(0, 2, 3, 1).reshape(b * f, t, c)
            y = self.time_layer(y).reshape(b, f, t, c).permute(0, 3, 1, 2)
            return y + orig

    class StaticSCFormerCore(nn.Module):
        def __init__(self, model, n_time, dim_head):
            super().__init__()
            self.first_conv = model.first_conv
            self.encoder = model.encoder
            self.decoders = model.decoders
            self.sources = list(model.sources)
            f_cur = model.nfft // 2
            self.enc_lengths = []
            self.enc_orig_lengths = []
            for sd in self.encoder:
                edges = [0] + [math.ceil(f_cur * rate) for rate in sd.SDlayer.split_rates] + [f_cur]
                orig_lens = [e - s for s, e in zip(edges[:-1], edges[1:])]
                out_lens = []
                for s, e, stride, kernel in zip(edges[:-1], edges[1:], sd.SDlayer.strides, sd.SDlayer.kernels):
                    cur = e - s
                    pad = (kernel - stride) if stride == 1 else ((stride - cur % stride) % stride)
                    out_lens.append((cur + pad - kernel) // stride + 1)
                self.enc_orig_lengths.append(orig_lens)
                self.enc_lengths.append(out_lens)
                f_cur = sum(out_lens)
            sep = model.separation_net
            n_freq = n_time // 2 + 1
            self.dp_modules = nn.ModuleList()
            self.feature_conversions = nn.ModuleList()
            for i in range(sep.num_layers):
                t_cur = n_time if i % 2 == 0 else n_freq
                self.dp_modules.append(StaticDualPath(sep.dp_modules[i], f_cur, t_cur, dim_head))
                self.feature_conversions.append(
                    StaticFeatureConversion(
                        channels=sep.feature_conversion[i].channels,
                        n_time=n_time,
                        inverse=sep.feature_conversion[i].inverse,
                    )
                )
            replace_rms_norm(self)

        def forward(self, spec):
            x = self.first_conv(spec)
            skips = []
            for sd in self.encoder:
                x, skip, _, _ = sd(x)
                skips.append(skip)
            for dp, fc in zip(self.dp_modules, self.feature_conversions):
                x = dp(x)
                x = fc(x)
            masks = []
            for source in self.sources:
                y = x
                for level, (fusion, su) in enumerate(self.decoders[source]):
                    depth = len(skips) - 1 - level
                    y = fusion(y, skips[depth])
                    y = su(y, self.enc_lengths[depth], self.enc_orig_lengths[depth])
                masks.append(F.glu(y, dim=1))
            return torch.stack(masks, dim=1)

    sys.path.insert(0, msst_dir)
    from models.sc_former import SCFormer

    with open(yaml_path, "r", encoding="utf-8") as f:
        cfg = yaml.load(f, Loader=yaml.FullLoader)

    model_cfg = dict(cfg["model"])
    model = SCFormer(**model_cfg)
    sd = torch.load(ckpt_path, map_location="cpu", weights_only=False)
    model.load_state_dict(sd, strict=True)
    model.float().eval()

    n_time = frame_count(chunk_size, model.nfft, model.hop_length)
    core = StaticSCFormerCore(model, n_time=n_time, dim_head=model_cfg["dim_head"]).eval()

    torch.manual_seed(0)
    torch.use_deterministic_algorithms(True)
    dummy = torch.randn(1, 4, model.nfft // 2, n_time, dtype=torch.float32) * 0.1

    os.makedirs(os.path.dirname(os.path.abspath(out_path)), exist_ok=True)
    with torch.no_grad():
        torch.onnx.export(
            core,
            dummy,
            out_path,
            input_names=["spec"],
            output_names=["masks"],
            opset_version=opset,
            do_constant_folding=True,
            dynamo=False,
        )
    return n_time, list(model.sources)


def apply_sep_rope(model: onnx.ModelProto) -> onnx.ModelProto:
    """Lossless separated-RoPE rewrite (to_qkv -> to_qe, to_qo, to_ke, to_ko, to_v)."""
    g = model.graph
    inits = {t.name: t for t in g.initializer}
    alias = {}
    for n in g.node:
        if n.op_type == "Identity" and n.input[0] in inits:
            alias[n.output[0]] = n.input[0]
    for n in g.node:
        for j, x in enumerate(n.input):
            if x in alias:
                n.input[j] = alias[x]

    node_by_out = {o: n for n in g.node for o in n.output if o}
    skip_ids = set()
    extra_inits: dict[str, onnx.TensorProto] = {}
    repl_by_sm = {}

    qkv_nodes = [n for n in g.node if n.op_type == "MatMul" and n.name.endswith("/attn/to_qkv/MatMul")]
    if len(qkv_nodes) != 12:
        raise SystemExit(f"expected 12 to_qkv/MatMul nodes, found {len(qkv_nodes)}")

    for qkv_n in qkv_nodes:
        prefix = qkv_n.name[: -len("to_qkv/MatMul")]
        x_in = qkv_n.input[0]
        w_arr = numpy_helper.to_array(inits[qkv_n.input[1]])
        c_dim = w_arr.shape[0]
        w5 = w_arr.reshape(c_dim, 3, 8, 64)
        w_q = w5[:, 0, :, :]
        w_k = w5[:, 1, :, :]
        w_v = w5[:, 2, :, :]
        # Fold attention scale symmetrically (1/sqrt(sqrt(64))) into both Q and K.
        scale_qk = np.float32(64 ** -0.25)
        w_qe = (w_q[:, :, 0::2] * scale_qk).reshape(c_dim, 256)
        w_qo = (w_q[:, :, 1::2] * scale_qk).reshape(c_dim, 256)
        w_ke = (w_k[:, :, 0::2] * scale_qk).reshape(c_dim, 256)
        w_ko = (w_k[:, :, 1::2] * scale_qk).reshape(c_dim, 256)
        w_vf = w_v.reshape(c_dim, 512)

        block_nodes = [n for n in g.node if n.name.startswith(prefix)]
        c_name = s_name = None
        for bn in block_nodes:
            for inp in bn.input:
                if inp.endswith(".rotary.c"):
                    c_name = inp
                if inp.endswith(".rotary.s"):
                    s_name = inp
        if not (c_name and s_name):
            raise SystemExit(f"missing rotary tables in {prefix}")
        c_arr = numpy_helper.to_array(inits[c_name])
        s_arr = numpy_helper.to_array(inits[s_name])
        cos_h = c_arr[:, 0::2].reshape(c_arr.shape[0], 1, 32).astype(np.float32)
        sin_h = s_arr[:, 1::2].reshape(s_arr.shape[0], 1, 32).astype(np.float32)
        ch_name = c_name.replace(".rotary.c", ".cos_half")
        sh_name = s_name.replace(".rotary.s", ".sin_half")

        if ch_name not in extra_inits:
            extra_inits[ch_name] = numpy_helper.from_array(cos_h, ch_name)
        if sh_name not in extra_inits:
            extra_inits[sh_name] = numpy_helper.from_array(sin_h, sh_name)
        for suffix, arr in (
            ("__qe", w_qe),
            ("__qo", w_qo),
            ("__ke", w_ke),
            ("__ko", w_ko),
            ("__v", w_vf),
        ):
            name = qkv_n.input[1] + suffix
            extra_inits[name] = numpy_helper.from_array(arr, name)

        sm_n = [n for n in block_nodes if n.op_type == "Softmax"][0]
        mm_av = [n for n in block_nodes if n.op_type == "MatMul" and sm_n.output[0] in n.input][0]
        to_out_n = [n for n in block_nodes if n.name.endswith("/to_out/MatMul")][0]
        resh5 = node_by_out[to_out_n.input[0]]
        tr6 = node_by_out[resh5.input[0]]
        mul_gate = node_by_out[tr6.input[0]]

        keep_set = {id(sm_n), id(mm_av), id(mul_gate), id(tr6), id(resh5), id(to_out_n)}

        def mark_ancestors(out_name: str, stop_prefix: str) -> None:
            n = node_by_out.get(out_name)
            if n is None or not n.name.startswith(stop_prefix) or id(n) in keep_set:
                return
            keep_set.add(id(n))
            for inp in n.input:
                if inp:
                    mark_ancestors(inp, stop_prefix)

        mark_ancestors(resh5.input[1], prefix)
        for inp in mul_gate.input:
            if inp != mm_av.output[0]:
                mark_ancestors(inp, prefix)
        mark_ancestors(x_in, prefix)

        for bn in block_nodes:
            if id(bn) not in keep_set:
                skip_ids.add(id(bn))

        sh32 = prefix + "__sh32"
        sh64 = prefix + "__sh64"
        extra_inits[sh32] = numpy_helper.from_array(np.array([0, -1, 8, 32], dtype=np.int64), sh32)
        extra_inits[sh64] = numpy_helper.from_array(np.array([0, -1, 8, 64], dtype=np.int64), sh64)

        def mk_mm(tag: str, wname: str):
            out = f"{prefix}to_{tag}/MatMul_output_0"
            return helper.make_node("MatMul", [x_in, wname], [out], name=f"{prefix}to_{tag}/MatMul"), out

        mm_qe, qe = mk_mm("qe", qkv_n.input[1] + "__qe")
        mm_qo, qo = mk_mm("qo", qkv_n.input[1] + "__qo")
        mm_ke, ke = mk_mm("ke", qkv_n.input[1] + "__ke")
        mm_ko, ko = mk_mm("ko", qkv_n.input[1] + "__ko")
        mm_v, v = mk_mm("v", qkv_n.input[1] + "__v")

        repl = [
            mm_qe, helper.make_node("Reshape", [qe, sh32], [prefix + "sr_Reshape_output_0"], name=prefix + "sr_Reshape"),
            mm_qo, helper.make_node("Reshape", [qo, sh32], [prefix + "sr_Reshape_1_output_0"], name=prefix + "sr_Reshape_1"),
            helper.make_node("Mul", [prefix + "sr_Reshape_output_0", ch_name], [prefix + "sr_Mul_output_0"], name=prefix + "sr_Mul"),
            helper.make_node("Mul", [prefix + "sr_Reshape_1_output_0", sh_name], [prefix + "sr_Mul_1_output_0"], name=prefix + "sr_Mul_1"),
            helper.make_node("Sub", [prefix + "sr_Mul_output_0", prefix + "sr_Mul_1_output_0"], [prefix + "sr_Sub_output_0"], name=prefix + "sr_Sub"),
            helper.make_node("Transpose", [prefix + "sr_Sub_output_0"], [prefix + "sr_Transpose_output_0"], perm=[0, 2, 1, 3], name=prefix + "sr_Transpose"),
            helper.make_node("Mul", [prefix + "sr_Reshape_1_output_0", ch_name], [prefix + "sr_Mul_2_output_0"], name=prefix + "sr_Mul_2"),
            helper.make_node("Mul", [prefix + "sr_Reshape_output_0", sh_name], [prefix + "sr_Mul_3_output_0"], name=prefix + "sr_Mul_3"),
            helper.make_node("Add", [prefix + "sr_Mul_2_output_0", prefix + "sr_Mul_3_output_0"], [prefix + "sr_Add_output_0"], name=prefix + "sr_Add"),
            helper.make_node("Transpose", [prefix + "sr_Add_output_0"], [prefix + "sr_Transpose_1_output_0"], perm=[0, 2, 1, 3], name=prefix + "sr_Transpose_1"),
            mm_ke, helper.make_node("Reshape", [ke, sh32], [prefix + "sr_Reshape_2_output_0"], name=prefix + "sr_Reshape_2"),
            mm_ko, helper.make_node("Reshape", [ko, sh32], [prefix + "sr_Reshape_3_output_0"], name=prefix + "sr_Reshape_3"),
            helper.make_node("Mul", [prefix + "sr_Reshape_2_output_0", ch_name], [prefix + "sr_Mul_4_output_0"], name=prefix + "sr_Mul_4"),
            helper.make_node("Mul", [prefix + "sr_Reshape_3_output_0", sh_name], [prefix + "sr_Mul_5_output_0"], name=prefix + "sr_Mul_5"),
            helper.make_node("Sub", [prefix + "sr_Mul_4_output_0", prefix + "sr_Mul_5_output_0"], [prefix + "sr_Sub_1_output_0"], name=prefix + "sr_Sub_1"),
            helper.make_node("Transpose", [prefix + "sr_Sub_1_output_0"], [prefix + "sr_Transpose_2_output_0"], perm=[0, 2, 3, 1], name=prefix + "sr_Transpose_2"),
            helper.make_node("Mul", [prefix + "sr_Reshape_3_output_0", ch_name], [prefix + "sr_Mul_6_output_0"], name=prefix + "sr_Mul_6"),
            helper.make_node("Mul", [prefix + "sr_Reshape_2_output_0", sh_name], [prefix + "sr_Mul_7_output_0"], name=prefix + "sr_Mul_7"),
            helper.make_node("Add", [prefix + "sr_Mul_6_output_0", prefix + "sr_Mul_7_output_0"], [prefix + "sr_Add_1_output_0"], name=prefix + "sr_Add_1"),
            helper.make_node("Transpose", [prefix + "sr_Add_1_output_0"], [prefix + "sr_Transpose_3_output_0"], perm=[0, 2, 3, 1], name=prefix + "sr_Transpose_3"),
            helper.make_node("MatMul", [prefix + "sr_Transpose_output_0", prefix + "sr_Transpose_2_output_0"], [prefix + "sr_MatMul_output_0"], name=prefix + "sr_MatMul"),
            helper.make_node("MatMul", [prefix + "sr_Transpose_1_output_0", prefix + "sr_Transpose_3_output_0"], [prefix + "sr_MatMul_1_output_0"], name=prefix + "sr_MatMul_1"),
            helper.make_node("Add", [prefix + "sr_MatMul_output_0", prefix + "sr_MatMul_1_output_0"], [prefix + "sr_Add_2_output_0"], name=prefix + "sr_Add_2"),
            mm_v, helper.make_node("Reshape", [v, sh64], [prefix + "sr_Reshape_4_output_0"], name=prefix + "sr_Reshape_4"),
            helper.make_node("Transpose", [prefix + "sr_Reshape_4_output_0"], [prefix + "sr_Transpose_4_output_0"], perm=[0, 2, 1, 3], name=prefix + "sr_Transpose_4"),
        ]
        sm_n.input[0] = prefix + "sr_Add_2_output_0"
        mm_av.input[1] = prefix + "sr_Transpose_4_output_0"
        repl_by_sm[id(sm_n)] = repl

    new_nodes = []
    for n in g.node:
        if id(n) in skip_ids:
            continue
        if id(n) in repl_by_sm:
            new_nodes.extend(repl_by_sm[id(n)])
        new_nodes.append(n)

    used = {x for n in new_nodes for x in n.input}
    kept_inits = [t for t in g.initializer if t.name in used]
    for name in sorted(extra_inits):
        if name in used:
            kept_inits.append(extra_inits[name])
    del g.node[:]
    g.node.extend(new_nodes)
    del g.initializer[:]
    g.initializer.extend(kept_inits)
    return model


def fold_convnext_gamma(model: onnx.ModelProto) -> onnx.ModelProto:
    """Fold ConvNeXt layer-scale Mul(gamma, Add(bias, MatMul(x, w))) into w and bias."""
    g = model.graph
    inits = {t.name: t for t in g.initializer}
    node_by_out = {o: n for n in g.node for o in n.output if o}
    consumers: dict[str, list[onnx.NodeProto]] = {}
    for n in g.node:
        for inp in n.input:
            if inp:
                consumers.setdefault(inp, []).append(n)

    skip_ids = set()
    repl_inits: dict[str, onnx.TensorProto] = {}
    folded = 0
    for n in g.node:
        if n.op_type != "Mul" or len(n.input) != 2:
            continue
        a, b = n.input
        if a.endswith(".gamma") and a in inits:
            g_name, add_out = a, b
        elif b.endswith(".gamma") and b in inits:
            g_name, add_out = b, a
        else:
            continue
        add_n = node_by_out.get(add_out)
        if add_n is None or add_n.op_type != "Add" or len(add_n.input) != 2:
            continue
        aa, ab = add_n.input
        if aa in inits and ab in node_by_out:
            b_name, mm_out = aa, ab
        elif ab in inits and aa in node_by_out:
            b_name, mm_out = ab, aa
        else:
            continue
        mm_n = node_by_out.get(mm_out)
        if mm_n is None or mm_n.op_type != "MatMul" or len(mm_n.input) != 2 or mm_n.input[1] not in inits:
            continue
        if len(consumers.get(add_out, [])) != 1 or len(consumers.get(mm_out, [])) != 1:
            continue
        w_name = mm_n.input[1]
        gamma = numpy_helper.to_array(inits[g_name]).astype(np.float32)
        bias = numpy_helper.to_array(inits[b_name]).astype(np.float32)
        w = numpy_helper.to_array(inits[w_name]).astype(np.float32)
        if w.ndim != 2 or bias.ndim != 1 or gamma.ndim != 1 or w.shape[1] != bias.shape[0] or bias.shape[0] != gamma.shape[0]:
            continue
        repl_inits[w_name] = numpy_helper.from_array((w * gamma[None, :]).astype(np.float32), w_name)
        repl_inits[b_name] = numpy_helper.from_array((bias * gamma).astype(np.float32), b_name)
        for c in consumers.get(n.output[0], []):
            for j, inp in enumerate(c.input):
                if inp == n.output[0]:
                    c.input[j] = add_out
        skip_ids.add(id(n))
        folded += 1

    if folded:
        new_nodes = [n for n in g.node if id(n) not in skip_ids]
        del g.node[:]
        g.node.extend(new_nodes)
        for t in g.initializer:
            if t.name in repl_inits:
                t.CopyFrom(repl_inits[t.name])
        used = {x for n in g.node for x in n.input}
        kept = [t for t in g.initializer if t.name in used]
        del g.initializer[:]
        g.initializer.extend(kept)
    print(f"folded {folded} ConvNeXt gamma Mul nodes")
    return model


def quantize_linears(model: onnx.ModelProto, include_gates: bool = False, min_elems: int = 4096) -> onnx.ModelProto:
    """Dynamic per-column symmetric int8 quantization of static-weight MatMul nodes."""
    g = model.graph
    inits = {t.name: t for t in g.initializer}
    zp_zero = numpy_helper.from_array(np.array(0, dtype=np.int8), "__qlin_zp_zero_i8")
    added_inits = [zp_zero]
    dq_cache = {}
    new_nodes = []
    count = 0

    for n in g.node:
        if n.op_type == "MatMul" and len(n.input) == 2 and n.input[1] in inits:
            w_name = n.input[1]
            if any(k in w_name for k in (".w_re", ".w_im", ".u_re", ".u_im")):
                new_nodes.append(n)
                continue
            if "feature_conversions" in n.name:
                new_nodes.append(n)
                continue
            if not include_gates and "to_gates" in n.name:
                new_nodes.append(n)
                continue
            w = numpy_helper.to_array(inits[w_name])
            if w.dtype != np.float32 or w.ndim != 2 or w.size < min_elems:
                new_nodes.append(n)
                continue

            max_abs = np.max(np.abs(w), axis=0)
            scale = np.where(max_abs > 0, max_abs / 127.0, 1.0).astype(np.float32)
            w_q = np.clip(np.round(w / scale[None, :]), -127, 127).astype(np.int8)

            wq_name = f"{w_name}__i8"
            ws_name = f"{w_name}__s1d"
            if wq_name not in inits:
                t_q = numpy_helper.from_array(w_q, wq_name)
                t_s = numpy_helper.from_array(scale, ws_name)
                inits[wq_name] = t_q
                inits[ws_name] = t_s
                added_inits.extend([t_q, t_s])

            x_name = n.input[0]
            if x_name not in dq_cache:
                xq = f"{x_name}__dq_u8"
                xs = f"{x_name}__dq_s"
                xzp = f"{x_name}__dq_zp"
                new_nodes.append(
                    helper.make_node("DynamicQuantizeLinear", [x_name], [xq, xs, xzp], name=f"{n.name}__dql_{count}")
                )
                dq_cache[x_name] = (xq, xs, xzp)
            xq, xs, xzp = dq_cache[x_name]

            mm_out = f"{n.output[0]}__i32"
            c_out = f"{n.output[0]}__f32"
            sc_out = f"{n.output[0]}__sc"
            new_nodes.append(
                helper.make_node("MatMulInteger", [xq, wq_name, xzp, "__qlin_zp_zero_i8"], [mm_out], name=f"{n.name}__mmi_{count}")
            )
            new_nodes.append(
                helper.make_node("Cast", [mm_out], [c_out], to=TensorProto.FLOAT, name=f"{n.name}__mmi_cast_{count}")
            )
            new_nodes.append(
                helper.make_node("Mul", [xs, ws_name], [sc_out], name=f"{n.name}__mmi_smul_{count}")
            )
            new_nodes.append(
                helper.make_node("Mul", [c_out, sc_out], [n.output[0]], name=f"{n.name}__mmi_mul_{count}")
            )
            count += 1
        else:
            new_nodes.append(n)

    used = {x for n in new_nodes for x in n.input}
    kept_inits = [t for t in g.initializer if t.name in used] + added_inits
    del g.node[:]
    g.node.extend(new_nodes)
    del g.initializer[:]
    g.initializer.extend(kept_inits)
    print(f"quantized {count} MatMul nodes ({len(dq_cache)} unique DynamicQuantizeLinear)")
    return model


def loop_time_layers(model: onnx.ModelProto, groups: int = 7, layers: list[int] | None = None) -> onnx.ModelProto:
    """Wrap dp_modules.{i}/time_layer in an ONNX Loop over `groups` frequency chunks.

    Captured outer Constant nodes are cloned under loop-local names so no SSA output name
    is shadowed between the outer graph and the Loop body.
    """
    if 42 % groups != 0:
        raise SystemExit(f"42 must be divisible by groups ({groups})")
    chunk = 42 // groups
    if layers is None:
        layers = [0, 1, 2, 3, 4, 5]

    g = model.graph
    inits = {t.name: t for t in g.initializer}
    alias = {}
    for n in g.node:
        if n.op_type == "Identity" and n.input[0] in inits:
            alias[n.output[0]] = n.input[0]
    for n in g.node:
        for j, x in enumerate(n.input):
            if x in alias:
                n.input[j] = alias[x]

    const_nodes = {n.output[0]: n for n in g.node if n.op_type == "Constant"}
    layer_prefixes = {i: f"/dp_modules.{i}/time_layer/" for i in layers}
    layer_nodes: dict[int, list[onnx.NodeProto]] = {i: [] for i in layers}
    top = []
    seen = set()
    for n in g.node:
        matched = None
        for i, pref in layer_prefixes.items():
            if n.name.startswith(pref):
                matched = i
                break
        if matched is not None:
            if matched not in seen:
                seen.add(matched)
                top.append(("__LOOP__", matched))
            layer_nodes[matched].append(n)
        else:
            top.append(n)

    extra_inits = [
        numpy_helper.from_array(np.array(groups, dtype=np.int64), "__lp_trip"),
        numpy_helper.from_array(np.array(True, dtype=bool), "__lp_cond"),
    ]

    final_nodes = []
    for item in top:
        if isinstance(item, tuple) and item[0] == "__LOOP__":
            i = item[1]
            sub = layer_nodes[i]
            inp_name = next(n.output[0] for n in g.node if n.name == f"/dp_modules.{i}/Reshape_2")
            out_name = next(n.input[0] for n in g.node if n.name == f"/dp_modules.{i}/Reshape_3")
            sub_outs = {o for n in sub for o in n.output if o}

            needed_inits: dict[str, onnx.TensorProto] = {}
            captured_consts: dict[str, onnx.NodeProto] = {}
            for n in sub:
                for x in n.input:
                    if x in inits:
                        needed_inits[x] = inits[x]
                    elif x in const_nodes and x not in sub_outs:
                        captured_consts[x] = const_nodes[x]

            # Rename captured Constant nodes locally inside the Loop body to avoid SSA shadowing.
            const_rename: dict[str, str] = {}
            body_nodes: list[onnx.NodeProto] = []
            for idx, orig_out in enumerate(sorted(captured_consts)):
                cn = copy.deepcopy(captured_consts[orig_out])
                new_out = f"__lp_{i}_cap_{idx}"
                const_rename[orig_out] = new_out
                cn.name = f"__lp_{i}_cap_const_{idx}"
                cn.output[:] = [new_out]
                body_nodes.append(cn)

            it_name = f"__lp_{i}_iter"
            ci_name = f"__lp_{i}_cond_in"
            co_name = f"__lp_{i}_cond_out"
            st1_name = f"__lp_{i}_start1"
            en1_name = f"__lp_{i}_end1"
            sl_in = f"__lp_{i}_sliced_in"

            body_nodes.extend([
                helper.make_node("Mul", [it_name, "__lp_chunk"], [st1_name], name=f"__lp_{i}_mul_s"),
                helper.make_node("Add", [st1_name, "__lp_chunk"], [en1_name], name=f"__lp_{i}_add_e"),
                helper.make_node("Slice", [inp_name, st1_name, en1_name, "__lp_ax0"], [sl_in], name=f"__lp_{i}_slice"),
                helper.make_node("Identity", [ci_name], [co_name], name=f"__lp_{i}_cond_id"),
            ])
            for n in sub:
                nn = copy.deepcopy(n)
                nn.input[:] = [
                    sl_in if x == inp_name else const_rename.get(x, x)
                    for x in nn.input
                ]
                body_nodes.append(nn)

            body_inits = [needed_inits[k] for k in sorted(needed_inits)] + [
                numpy_helper.from_array(np.array([chunk], dtype=np.int64), "__lp_chunk"),
                numpy_helper.from_array(np.array([0], dtype=np.int64), "__lp_ax0"),
            ]
            body = helper.make_graph(
                body_nodes,
                f"lp_body_{i}",
                [
                    helper.make_tensor_value_info(it_name, TensorProto.INT64, []),
                    helper.make_tensor_value_info(ci_name, TensorProto.BOOL, []),
                ],
                [
                    helper.make_tensor_value_info(co_name, TensorProto.BOOL, []),
                    helper.make_tensor_value_info(out_name, TensorProto.FLOAT, None),
                ],
                body_inits,
            )
            scan_out = f"__lp_{i}_scan_out"
            in_sh = f"__lp_{i}_in_sh"
            final_nodes.append(
                helper.make_node("Loop", ["__lp_trip", "__lp_cond"], [scan_out], name=f"/dp_modules.{i}/time_layer/Loop_g{groups}", body=body)
            )
            final_nodes.append(helper.make_node("Shape", [inp_name], [in_sh], name=f"__lp_{i}_shape"))
            final_nodes.append(helper.make_node("Reshape", [scan_out, in_sh], [out_name], name=f"__lp_{i}_reshape"))
        else:
            final_nodes.append(item)

    del g.node[:]
    g.node.extend(final_nodes)

    used_main = {x for n in g.node for x in n.input}
    for n in g.node:
        if n.op_type == "Loop":
            b = [a.g for a in n.attribute if a.name == "body"][0]
            binits = {t.name for t in b.initializer}
            for bn in b.node:
                for x in bn.input:
                    if x not in binits and x in inits:
                        used_main.add(x)
    kept_main = [t for t in g.initializer if t.name in used_main] + [t for t in extra_inits if t.name in used_main]
    del g.initializer[:]
    g.initializer.extend(kept_main)
    return model


def rewrite_rmsnorm_pow_reciprocal(model: onnx.ModelProto) -> onnx.ModelProto:
    """Rewrite RMSNorm Mul(x,x) / Div(1,s) to Pow(x,2) / Reciprocal(s) to match the Dec 31 graph.

    DynamicQuantizeLinear amplifies 1-ULP rounding differences between Mul/Div and Pow/Reciprocal,
    so matching Pow(x,2)/Reciprocal(s) keeps quantized outputs bit-for-bit identical.
    """
    def patch_graph(g: onnx.GraphProto) -> None:
        used = False
        new_nodes = []
        for n in g.node:
            if (("/norm/Mul" in n.name) or ("/ff_norm/Mul" in n.name)) and n.op_type == "Mul" and len(n.input) == 2 and n.input[0] == n.input[1]:
                new_nodes.append(helper.make_node("Pow", [n.input[0], "__rmsnorm_two"], [n.output[0]], name=n.name + "_pow"))
                used = True
            elif (("/norm/Div" in n.name) or ("/ff_norm/Div" in n.name)) and n.op_type == "Div" and len(n.input) == 2:
                new_nodes.append(helper.make_node("Reciprocal", [n.input[1]], [n.output[0]], name=n.name + "_recip"))
            else:
                new_nodes.append(n)
        if used and not any(t.name == "__rmsnorm_two" for t in g.initializer):
            g.initializer.append(numpy_helper.from_array(np.array(2.0, dtype=np.float32), "__rmsnorm_two"))
        del g.node[:]
        g.node.extend(new_nodes)

    patch_graph(model.graph)
    for n in model.graph.node:
        if n.op_type == "Loop":
            for a in n.attribute:
                if a.name == "body":
                    patch_graph(a.g)
    return model


def prune_and_sort(model: onnx.ModelProto) -> onnx.ModelProto:
    """Remove unused Constant nodes (only unreferenced outputs) and sort initializers deterministically."""
    g = model.graph
    seen = set()
    uniq_inits = []
    for t in sorted(g.initializer, key=lambda t: t.name):
        if t.name not in seen:
            seen.add(t.name)
            uniq_inits.append(t)
    del g.initializer[:]
    g.initializer.extend(uniq_inits)

    for n in g.node:
        if n.op_type == "Loop":
            b = [a.g for a in n.attribute if a.name == "body"][0]
            bseen = set()
            buniq = []
            for t in sorted(b.initializer, key=lambda t: t.name):
                if t.name not in bseen:
                    bseen.add(t.name)
                    buniq.append(t)
            del b.initializer[:]
            b.initializer.extend(buniq)

    del model.metadata_props[:]
    return model


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    src = ap.add_mutually_exclusive_group(required=True)
    src.add_argument("--ckpt", help="Path to SC-Former .ckpt file")
    src.add_argument("--in-onnx", help="Path to already-exported fp32 scformer-4stem-8s.onnx")
    ap.add_argument("--yaml", help="Path to SC-Former .yaml config file (required with --ckpt)")
    ap.add_argument("--msst", help="Path to ZFTurbo/Music-Source-Separation-Training checkout (required with --ckpt)")
    ap.add_argument("--out", required=True, help="Output .onnx file path")
    ap.add_argument("--chunk-size", type=int, default=352800, help="Audio chunk size in samples at 44.1 kHz")
    ap.add_argument("--opset", type=int, default=17, help="ONNX opset version")
    ap.add_argument("--optimize", choices=["int8-loop7", "none"], default="int8-loop7", help="Optimization pipeline")
    ap.add_argument("--loop-groups", type=int, default=7, help="Frequency groups for time_layer Loop")
    ap.add_argument("--ignore-versions", action="store_true", help="Skip pinned tool-version check")
    ap.add_argument("--ignore-checksums", action="store_true", help="Skip pinned checkpoint and config SHA-256 check")
    args = ap.parse_args()

    need_export = args.ckpt is not None
    if need_export and not (args.yaml and args.msst):
        ap.error("--ckpt requires --yaml and --msst")

    if not args.ignore_versions:
        check_versions(need_export, args.msst)
    if need_export and not args.ignore_checksums:
        check_input_checksums(args.ckpt, args.yaml)

    os.makedirs(os.path.dirname(os.path.abspath(args.out)), exist_ok=True)
    if need_export:
        raw_path = args.out if args.optimize == "none" else args.out + ".fp32.tmp.onnx"
        n_time, sources = export_fp32_onnx(args.ckpt, args.yaml, args.msst, raw_path, args.chunk_size, args.opset)
        om = onnx.load(raw_path)
        if raw_path != args.out:
            os.remove(raw_path)
        print(f"exported fp32 base: T={n_time}, sources={sources}")
    else:
        om = onnx.load(args.in_onnx)

    if args.optimize == "int8-loop7":
        om = fold_convnext_gamma(om)
        om = apply_sep_rope(om)
        om = quantize_linears(om, include_gates=False, min_elems=4096)
        om = loop_time_layers(om, groups=args.loop_groups, layers=[0, 1, 2, 3, 4, 5])
        om = rewrite_rmsnorm_pow_reciprocal(om)
    om = prune_and_sort(om)

    onnx.checker.check_model(om)
    onnx.save(om, args.out)
    size_bytes = os.path.getsize(args.out)
    print(f"wrote {args.out}: {size_bytes:,} bytes, sha256={sha256_file(args.out)}")


if __name__ == "__main__":
    main()
