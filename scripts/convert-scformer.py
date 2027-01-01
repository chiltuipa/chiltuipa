#!/usr/bin/env python3
"""Export a four-part SC-Former checkpoint from ZFTurbo/Music-Source-Separation-Training to ONNX.

Development-time only; the product carries no Python. Run inside a virtualenv with torch, einops,
pyyaml, numpy, onnx and onnxruntime installed.

The STFT and ISTFT stay outside the graph:
  input  "spec"  : float32 [1, 4, 2048, T]      (L_re, L_im, R_re, R_im; Nyquist bin dropped)
  output "masks" : float32 [1, S, 4, 2048, T]   (S stems in config order, each L_re, L_im, R_re, R_im)

The time-domain rfft/irfft inside FeatureConversion is expressed as constant orthogonal DFT
matrix multiplications for the chosen fixed chunk size so the graph uses only core opset-17 ops.
"""

import argparse
import hashlib
import math
import os
import sys

import numpy as np
import onnx
import torch
import torch.nn as nn
import torch.nn.functional as F
import yaml


def sha256_file(path: str) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


class StaticFeatureConversion(nn.Module):
    """Exact orthogonal rfft / irfft along the last axis (time) using constant DFT matrices."""

    def __init__(self, channels: int, n_time: int, inverse: bool):
        super().__init__()
        self.channels = channels
        self.n_time = n_time
        self.inverse = inverse
        n_freq = n_time // 2 + 1
        scale = 1.0 / math.sqrt(n_time)
        t = np.arange(n_time, dtype=np.float64)
        k = np.arange(n_freq, dtype=np.float64)
        if not inverse:
            angles = -2.0 * math.pi * np.outer(t, k) / n_time  # [T, F]
            self.register_buffer("w_re", torch.from_numpy((np.cos(angles) * scale).astype(np.float32)))
            self.register_buffer("w_im", torch.from_numpy((np.sin(angles) * scale).astype(np.float32)))
        else:
            angles = 2.0 * math.pi * np.outer(k, t) / n_time  # [F, T]
            mult = np.full((n_freq, 1), 2.0, dtype=np.float64)
            mult[0, 0] = 1.0
            if n_time % 2 == 0:
                mult[-1, 0] = 1.0
            self.register_buffer("u_re", torch.from_numpy((mult * np.cos(angles) * scale).astype(np.float32)))
            self.register_buffer("u_im", torch.from_numpy((-mult * np.sin(angles) * scale).astype(np.float32)))

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        if not self.inverse:
            xr = torch.matmul(x, self.w_re)
            xi = torch.matmul(x, self.w_im)
            return torch.cat([xr, xi], dim=1)
        half = self.channels // 2
        xr = x[:, :half, :, :]
        xi = x[:, half:, :, :]
        return torch.matmul(xr, self.u_re) + torch.matmul(xi, self.u_im)


def _rotary_tables(dim: int, seq_len: int, theta: float = 10000.0):
    freqs = 1.0 / (theta ** (torch.arange(0, dim, 2)[: (dim // 2)].float() / dim))
    positions = torch.arange(seq_len, dtype=torch.float32)
    angles = (positions[:, None] * freqs[None, :]).repeat_interleave(2, dim=-1)
    sign = torch.ones(angles.shape[-1], dtype=torch.float32)
    sign[0::2] = -1.0
    c = angles.cos()
    s = angles.sin() * sign
    return c, s


def _pair_swap(t: torch.Tensor) -> torch.Tensor:
    return t.unflatten(-1, (-1, 2)).flip(-1).flatten(-2)


class StaticRotaryEmbedding(nn.Module):
    """Precomputed RoPE cos/sin tables for a single fixed sequence length."""

    def __init__(self, c: torch.Tensor, s: torch.Tensor):
        super().__init__()
        self.register_buffer("c", c)
        self.register_buffer("s", s)

    def apply(self, q: torch.Tensor, k: torch.Tensor):
        return q * self.c + _pair_swap(q) * self.s, k * self.c + _pair_swap(k) * self.s


class StaticAttention(nn.Module):
    def __init__(self, src_attn, c: torch.Tensor, s: torch.Tensor):
        super().__init__()
        self.heads = src_attn.heads
        self.scale = src_attn.scale
        self.dim_head = src_attn.to_qkv.out_features // (3 * self.heads)
        self.norm = src_attn.norm
        self.to_qkv = src_attn.to_qkv
        self.to_gates = src_attn.to_gates
        self.to_out = src_attn.to_out[0]
        self.rotary = StaticRotaryEmbedding(c, s)

    def forward(self, x: torch.Tensor) -> torch.Tensor:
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
    def __init__(self, src_tf, c: torch.Tensor, s: torch.Tensor):
        super().__init__()
        attn, ff = src_tf.layers[0]
        self.attn = StaticAttention(attn, c, s)
        self.ff_norm = ff.net[0]
        self.ff_lin1 = ff.net[1]
        self.ff_lin2 = ff.net[4]
        self.norm = src_tf.norm

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        x = self.attn(x) + x
        y = self.ff_norm(x)
        y = F.gelu(self.ff_lin1(y))
        y = self.ff_lin2(y)
        x = y + x
        return self.norm(x)


class StaticRMSNorm(nn.Module):
    """ONNX-friendly RMSNorm without mixed-dtype casts."""

    def __init__(self, src_norm):
        super().__init__()
        self.eps = src_norm.eps
        self.gamma = src_norm.gamma

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        var = (x * x).mean(dim=-1, keepdim=True)
        return x * (var + self.eps).rsqrt() * self.gamma


def _replace_rms_norm(module: nn.Module):
    for name, child in list(module.named_children()):
        if type(child).__name__ == "RMSNorm":
            setattr(module, name, StaticRMSNorm(child))
        else:
            _replace_rms_norm(child)


class StaticGroupNorm1(nn.Module):
    """Exact GroupNorm(1, C) lowered to Reshape + LayerNorm/mean-var so rten runs it directly."""

    def __init__(self, gn: nn.GroupNorm):
        super().__init__()
        self.eps = gn.eps
        self.register_buffer("weight", gn.weight.detach().view(1, -1, 1, 1))
        self.register_buffer("bias", gn.bias.detach().view(1, -1, 1, 1))

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        mean = x.mean(dim=(1, 2, 3), keepdim=True)
        centered = x - mean
        var = (centered * centered).mean(dim=(1, 2, 3), keepdim=True)
        return centered / torch.sqrt(var + self.eps) * self.weight + self.bias


class StaticDualPath(nn.Module):
    def __init__(self, src_dp, f_len: int, t_len: int, dim_head: int):
        super().__init__()
        fc, fs = _rotary_tables(dim_head, f_len)
        tc, ts = _rotary_tables(dim_head, t_len)
        self.norm0 = StaticGroupNorm1(src_dp.norm_layers[0])
        self.norm1 = StaticGroupNorm1(src_dp.norm_layers[1])
        self.freq_layer = StaticTransformer(src_dp.freq_layer, fc, fs)
        self.time_layer = StaticTransformer(src_dp.time_layer, tc, ts)

    def forward(self, x: torch.Tensor) -> torch.Tensor:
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
    """STFT-free SC-Former wrapper with static DFT matrices and static RoPE tables."""

    def __init__(self, model, n_time: int, dim_head: int):
        super().__init__()
        self.first_conv = model.first_conv
        self.encoder = model.encoder
        self.decoders = model.decoders
        self.sources = list(model.sources)
        self.n_time = n_time
        self.n_bins = model.nfft // 2

        # Compute exact latent frequency count by tracing through the encoder bands once.
        f_cur = self.n_bins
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
        self.f_latent = f_cur

        sep = model.separation_net
        n_freq = n_time // 2 + 1
        self.dp_modules = nn.ModuleList()
        self.feature_conversions = nn.ModuleList()
        for i in range(sep.num_layers):
            t_cur = n_time if i % 2 == 0 else n_freq
            self.dp_modules.append(StaticDualPath(sep.dp_modules[i], self.f_latent, t_cur, dim_head))
            self.feature_conversions.append(
                StaticFeatureConversion(
                    channels=sep.feature_conversion[i].channels,
                    n_time=n_time,
                    inverse=sep.feature_conversion[i].inverse,
                )
            )
        _replace_rms_norm(self)

    def forward(self, spec: torch.Tensor) -> torch.Tensor:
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


def frame_count(chunk_size: int, nfft: int, hop_size: int) -> int:
    frames = math.ceil(chunk_size / hop_size) + nfft // hop_size - 1
    frames += frames % 2
    return frames


def convert_weights_to_fp16(onnx_path: str):
    """Store large float32 model weight initializers as float16 with Cast back to float32.

    DFT matrices and RoPE tables stay float32 so trigonometric constants lose no precision.
    """
    keep_f32_suffixes = (".w_re", ".w_im", ".u_re", ".u_im", ".rotary.c", ".rotary.s")
    model = onnx.load(onnx_path)
    g = model.graph
    cast_nodes = []
    converted = 0
    for init in g.initializer:
        if init.data_type != onnx.TensorProto.FLOAT:
            continue
        if init.name.endswith(keep_f32_suffixes):
            continue
        arr = onnx.numpy_helper.to_array(init)
        if arr.size < 256:
            continue
        f16 = arr.astype(np.float16)
        new_name = init.name + "__f16"
        orig_name = init.name
        init.CopyFrom(onnx.numpy_helper.from_array(f16, name=new_name))
        cast_nodes.append(
            onnx.helper.make_node("Cast", [new_name], [orig_name], to=onnx.TensorProto.FLOAT, name=f"cast_{converted}")
        )
        converted += 1
    for node in reversed(cast_nodes):
        g.node.insert(0, node)
    onnx.save(model, onnx_path)
    return converted


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--ckpt", required=True, help="Path to SC-Former .ckpt file")
    ap.add_argument("--yaml", required=True, help="Path to SC-Former .yaml config file")
    ap.add_argument("--msst", required=True, help="Path to ZFTurbo/Music-Source-Separation-Training checkout")
    ap.add_argument("--out", required=True, help="Output .onnx file path")
    ap.add_argument("--chunk-size", type=int, default=352800, help="Audio chunk size in samples at 44.1 kHz")
    ap.add_argument("--opset", type=int, default=17, help="ONNX opset version")
    ap.add_argument("--fp16-weights", action="store_true", help="Store large weight initializers as float16 with Cast->float32")
    ap.add_argument("--verify", action="store_true", help="Check ONNX Runtime parity against PyTorch SCFormer")
    ap.add_argument("--dump-ref", help="Optional directory to write spec.f32 and masks.f32 reference arrays")
    args = ap.parse_args()

    sys.path.insert(0, args.msst)
    from models.sc_former import SCFormer

    with open(args.yaml, "r") as f:
        cfg = yaml.load(f, Loader=yaml.FullLoader)

    model_cfg = dict(cfg["model"])
    model = SCFormer(**model_cfg)
    sd = torch.load(args.ckpt, map_location="cpu", weights_only=False)
    model.load_state_dict(sd, strict=True)
    model.float().eval()

    n_time = frame_count(args.chunk_size, model.nfft, model.hop_length)
    core = StaticSCFormerCore(model, n_time=n_time, dim_head=model_cfg["dim_head"]).eval()

    torch.manual_seed(0)
    dummy = torch.randn(1, 4, model.nfft // 2, n_time, dtype=torch.float32) * 0.1

    os.makedirs(os.path.dirname(os.path.abspath(args.out)), exist_ok=True)
    with torch.no_grad():
        torch.onnx.export(
            core,
            dummy,
            args.out,
            input_names=["spec"],
            output_names=["masks"],
            opset_version=args.opset,
            do_constant_folding=True,
            dynamo=False,
        )

    if args.fp16_weights:
        n_cast = convert_weights_to_fp16(args.out)
        print(f"packed {n_cast} weight tensors as float16 with Cast->float32")

    om = onnx.load(args.out)
    onnx.checker.check_model(om)
    ops = sorted(set(n.op_type for n in om.graph.node))
    size_bytes = os.path.getsize(args.out)
    print(f"wrote {args.out}: {size_bytes:,} bytes ({size_bytes / 1e6:.2f} MB), T={n_time}, sha256={sha256_file(args.out)}")
    print(f"sources={model.sources}, f_latent={core.f_latent}, ops={ops}")

    if args.verify:
        import onnxruntime as ort

        with torch.no_grad():
            # Compare against original SCFormer core path (using real torch.fft.rfft/irfft)
            x = model.first_conv(dummy)
            skips, lens, olens = [], [], []
            for sd_l in model.encoder:
                x, sk, l, ol = sd_l(x)
                skips.append(sk)
                lens.append(l)
                olens.append(ol)
            x = model.separation_net(x)
            ref_masks = []
            for source in model.sources:
                y = x
                for lvl, (fu, su) in enumerate(model.decoders[source]):
                    d = len(skips) - 1 - lvl
                    y = fu(y, skips[d])
                    y = su(y, lens[d], olens[d])
                ref_masks.append(F.glu(y, dim=1))
            ref = torch.stack(ref_masks, dim=1).numpy()

        sess = ort.InferenceSession(args.out, providers=["CPUExecutionProvider"])
        got = sess.run(None, {"spec": dummy.numpy()})[0]
        diff = got - ref
        max_err = float(np.max(np.abs(diff)))
        rmse = float(np.sqrt(np.mean(diff ** 2)))
        sig = float(np.sum(ref.astype(np.float64) ** 2))
        err = float(np.sum(diff.astype(np.float64) ** 2))
        snr = 10.0 * math.log10(sig / err) if err > 0 else float("inf")
        print(f"parity vs original SCFormer (core masks): max_err={max_err:.3e}, rmse={rmse:.3e}, snr={snr:.2f} dB")
        if snr < 60.0:
            raise SystemExit(f"SNR {snr:.2f} dB is below 60 dB threshold")
        if args.dump_ref:
            os.makedirs(args.dump_ref, exist_ok=True)
            dummy.numpy().astype(np.float32).tofile(os.path.join(args.dump_ref, "spec.f32"))
            ref.astype(np.float32).tofile(os.path.join(args.dump_ref, "masks.f32"))
            print(f"wrote reference arrays to {args.dump_ref}")


if __name__ == "__main__":
    main()
