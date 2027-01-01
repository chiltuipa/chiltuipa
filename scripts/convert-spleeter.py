#!/usr/bin/env python3
"""Convert Deezer's Spleeter 2-stems TensorFlow v1 checkpoint to the CSPL binary format.

Development-time tool only; the chiltuipa product carries no Python.
Uses only the Python standard library.

Input: Deezer release v1.4.0 `2stems.tar.gz`
SHA-256: f3a90b39dd2874269e8b05a48a86745df897b848c61f3958efc80a39152bd692
"""
from __future__ import annotations

import argparse
import hashlib
import math
import pathlib
import struct
import sys
import tarfile

EXPECTED_SHA256 = "f3a90b39dd2874269e8b05a48a86745df897b848c61f3958efc80a39152bd692"
MAGIC = b"CSPL"
VERSION = 1
DTYPE_F32 = 1
DTYPE_F16 = 2
BN_EPSILON = 1e-3

SAMPLE_RATE = 44100
FFT_SIZE = 4096
HOP_SIZE = 1024
FREQ_BINS = 1024
CHUNK_FRAMES = 512

ENC_CHANNELS = [(2, 16), (16, 32), (32, 64), (64, 128), (128, 256), (256, 512)]
DEC_CHANNELS = [(512, 256), (512, 128), (256, 64), (128, 32), (64, 16), (32, 1)]


def read_varint(buf: bytes, pos: int) -> tuple[int, int]:
    val = 0
    shift = 0
    while True:
        b = buf[pos]
        pos += 1
        val |= (b & 0x7F) << shift
        if not (b & 0x80):
            return val, pos
        shift += 7


def decode_block(block: bytes) -> list[tuple[bytes, bytes]]:
    n_restarts = struct.unpack("<I", block[-4:])[0]
    end = len(block) - 4 - 4 * n_restarts
    pos = 0
    last_key = b""
    entries = []
    while pos < end:
        shared, pos = read_varint(block, pos)
        non_shared, pos = read_varint(block, pos)
        val_len, pos = read_varint(block, pos)
        key = last_key[:shared] + block[pos : pos + non_shared]
        pos += non_shared
        val = block[pos : pos + val_len]
        pos += val_len
        last_key = key
        entries.append((key, val))
    return entries


def parse_entry_proto(buf: bytes) -> tuple[int, list[int], int, int, int]:
    pos = 0
    dtype = 0
    shape: list[int] = []
    shard = 0
    off = 0
    size = 0
    while pos < len(buf):
        tag, pos = read_varint(buf, pos)
        fn, wt = tag >> 3, tag & 7
        if wt == 0:
            v, pos = read_varint(buf, pos)
            if fn == 1:
                dtype = v
            elif fn == 3:
                shard = v
            elif fn == 4:
                off = v
            elif fn == 5:
                size = v
        elif wt == 1:
            pos += 8
        elif wt == 5:
            pos += 4
        elif wt == 2:
            ln, pos = read_varint(buf, pos)
            sub = buf[pos : pos + ln]
            pos += ln
            if fn == 2:
                sp = 0
                while sp < len(sub):
                    st, sp = read_varint(sub, sp)
                    sfn, swt = st >> 3, st & 7
                    if sfn == 2 and swt == 2:
                        dln, sp = read_varint(sub, sp)
                        dsub = sub[sp : sp + dln]
                        sp += dln
                        dp = 0
                        while dp < len(dsub):
                            dt, dp = read_varint(dsub, dp)
                            if (dt & 7) == 0:
                                dv, dp = read_varint(dsub, dp)
                                if (dt >> 3) == 1:
                                    shape.append(dv)
    return dtype, shape, shard, off, size


def load_tf_checkpoint(tar_path: pathlib.Path, allow_other_sha256: bool) -> dict[str, tuple[list[int], list[float]]]:
    raw = tar_path.read_bytes()
    digest = hashlib.sha256(raw).hexdigest()
    print(f"archive sha256: {digest}")
    if digest != EXPECTED_SHA256 and not allow_other_sha256:
        raise SystemExit(f"SHA-256 mismatch: expected {EXPECTED_SHA256}, got {digest}")

    index_bytes = None
    data_bytes = None
    with tarfile.open(tar_path, "r:gz") as tf:
        for member in tf.getmembers():
            base = pathlib.PurePosixPath(member.name).name
            if base == "model.index":
                f = tf.extractfile(member)
                assert f is not None
                index_bytes = f.read()
            elif base == "model.data-00000-of-00001":
                f = tf.extractfile(member)
                assert f is not None
                data_bytes = f.read()
    if index_bytes is None or data_bytes is None:
        raise SystemExit("archive missing model.index or model.data-00000-of-00001")

    footer = index_bytes[-48:]
    p = 0
    _, p = read_varint(footer, p)
    _, p = read_varint(footer, p)
    idx_off, p = read_varint(footer, p)
    idx_sz, p = read_varint(footer, p)
    if index_bytes[idx_off + idx_sz] != 0:
        raise SystemExit("compressed SSTable index block not supported")
    idx_entries = decode_block(index_bytes[idx_off : idx_off + idx_sz])

    tensors: dict[str, tuple[list[int], list[float]]] = {}
    for _, v in idx_entries:
        bo, vp = read_varint(v, 0)
        bs, vp = read_varint(v, vp)
        if index_bytes[bo + bs] != 0:
            raise SystemExit("compressed SSTable data block not supported")
        for ek, ev in decode_block(index_bytes[bo : bo + bs]):
            if not ek:
                continue
            name = ek.decode("utf-8")
            dtype, shape, shard, off, size = parse_entry_proto(ev)
            if shard != 0 or dtype != 1:
                continue
            count = size // 4
            vals = list(struct.unpack_from(f"<{count}f", data_bytes, off))
            tensors[name] = (shape, vals)
    return tensors


def tf_name(prefix: str, idx: int) -> str:
    return prefix if idx == 0 else f"{prefix}_{idx}"


def pack_floats(vals: list[float], dtype: int, stats: dict[str, float]) -> bytes:
    if dtype == DTYPE_F32:
        return struct.pack(f"<{len(vals)}f", *vals)
    # fp16 conversion with overflow and error tracking
    out = bytearray(len(vals) * 2)
    for i, x in enumerate(vals):
        ax = abs(x)
        if ax > stats["max_abs"]:
            stats["max_abs"] = ax
        if ax > 65504.0:
            stats["overflows"] += 1
        h = struct.pack("<e", x)
        r = struct.unpack("<e", h)[0]
        err = abs(r - x)
        if err > stats["max_err"]:
            stats["max_err"] = err
        stats["sq_err"] += err * err
        stats["count"] += 1
        if r == 0.0 and x != 0.0:
            stats["underflows"] += 1
        out[i * 2 : i * 2 + 2] = h
    return bytes(out)


def bn_scale_shift(tensors: dict[str, tuple[list[int], list[float]]], bn_idx: int, channels: int) -> tuple[list[float], list[float]]:
    base = tf_name("batch_normalization", bn_idx)
    beta_s, beta = tensors[f"{base}/beta"]
    gamma_s, gamma = tensors[f"{base}/gamma"]
    mean_s, mean = tensors[f"{base}/moving_mean"]
    var_s, var = tensors[f"{base}/moving_variance"]
    assert beta_s == gamma_s == mean_s == var_s == [channels], (base, beta_s)
    scale = [gamma[c] / math.sqrt(var[c] + BN_EPSILON) for c in range(channels)]
    shift = [beta[c] - mean[c] * scale[c] for c in range(channels)]
    return scale, shift


def transpose_deconv_kernel(vals: list[float], out_c: int, in_c: int) -> list[float]:
    # TF conv2d_transpose kernel shape: [5, 5, out_c, in_c]
    # Output shape: [in_c, 5, 5, out_c] -> [in_c, 25 * out_c]
    out = [0.0] * len(vals)
    for kh in range(5):
        for kw in range(5):
            for oc in range(out_c):
                src_base = ((kh * 5 + kw) * out_c + oc) * in_c
                dst_off = (kh * 5 + kw) * out_c + oc
                for ic in range(in_c):
                    out[ic * 25 * out_c + dst_off] = vals[src_base + ic]
    return out


def convert(tar_path: pathlib.Path, out_path: pathlib.Path, dtype_name: str, allow_other_sha256: bool) -> None:
    dtype = DTYPE_F16 if dtype_name == "f16" else DTYPE_F32
    tensors = load_tf_checkpoint(tar_path, allow_other_sha256)
    stats = {"max_abs": 0.0, "max_err": 0.0, "sq_err": 0.0, "count": 0, "overflows": 0, "underflows": 0}

    buf = bytearray()
    buf += struct.pack(
        "<4sIIIIIIII",
        MAGIC,
        VERSION,
        dtype,
        0,
        SAMPLE_RATE,
        FFT_SIZE,
        HOP_SIZE,
        FREQ_BINS,
        CHUNK_FRAMES,
    )

    stem_specs = [
        ("vocals", 0, 0, 0, 6, 6),
        ("accompaniment", 7, 12, 6, 18, 13),
    ]
    for stem_name, conv_base, enc_bn_base, deconv_base, dec_bn_base, out_conv_idx in stem_specs:
        print(f"converting stem: {stem_name}")
        for i, (in_c, out_c) in enumerate(ENC_CHANNELS):
            cname = tf_name("conv2d", conv_base + i)
            k_shape, k_vals = tensors[f"{cname}/kernel"]
            b_shape, b_vals = tensors[f"{cname}/bias"]
            assert k_shape == [5, 5, in_c, out_c], (cname, k_shape)
            assert b_shape == [out_c], (cname, b_shape)
            # TF Conv2D kernel [5, 5, in_c, out_c] already matches [25*in_c, out_c] row-major!
            buf += pack_floats(k_vals, dtype, stats)
            buf += struct.pack(f"<{out_c}f", *b_vals)
            if i < 5:
                # Encoder layer 5 feeds bottleneck conv2d/BiasAdd directly to decoder; BN5 is unused.
                scale, shift = bn_scale_shift(tensors, enc_bn_base + i, out_c)
                buf += struct.pack(f"<{out_c}f", *scale)
                buf += struct.pack(f"<{out_c}f", *shift)

        for j, (in_c, out_c) in enumerate(DEC_CHANNELS):
            dname = tf_name("conv2d_transpose", deconv_base + j)
            k_shape, k_vals = tensors[f"{dname}/kernel"]
            b_shape, b_vals = tensors[f"{dname}/bias"]
            assert k_shape == [5, 5, out_c, in_c], (dname, k_shape)
            assert b_shape == [out_c], (dname, b_shape)
            t_vals = transpose_deconv_kernel(k_vals, out_c, in_c)
            buf += pack_floats(t_vals, dtype, stats)
            buf += struct.pack(f"<{out_c}f", *b_vals)
            scale, shift = bn_scale_shift(tensors, dec_bn_base + j, out_c)
            buf += struct.pack(f"<{out_c}f", *scale)
            buf += struct.pack(f"<{out_c}f", *shift)

        oname = tf_name("conv2d", out_conv_idx)
        k_shape, k_vals = tensors[f"{oname}/kernel"]
        b_shape, b_vals = tensors[f"{oname}/bias"]
        assert k_shape == [4, 4, 1, 2], (oname, k_shape)
        assert b_shape == [2], (oname, b_shape)
        buf += struct.pack(f"<{len(k_vals)}f", *k_vals)
        buf += struct.pack("<2f", *b_vals)

    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_bytes(buf)
    out_sha = hashlib.sha256(buf).hexdigest()
    print(f"wrote {out_path} ({len(buf)} bytes, {len(buf)/1024/1024:.2f} MiB)")
    print(f"output sha256: {out_sha}")
    if dtype == DTYPE_F16 and stats["count"] > 0:
        rmse = math.sqrt(stats["sq_err"] / stats["count"])
        print(
            f"fp16 stats: max_abs={stats['max_abs']:.4f}, max_err={stats['max_err']:.6e}, "
            f"rmse={rmse:.6e}, overflows={int(stats['overflows'])}, underflows={int(stats['underflows'])}"
        )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=pathlib.Path, help="Path to Deezer 2stems.tar.gz")
    parser.add_argument("output", type=pathlib.Path, help="Destination .bin file")
    parser.add_argument("--dtype", choices=["f16", "f32"], default="f16")
    parser.add_argument("--allow-other-sha256", action="store_true")
    args = parser.parse_args()
    convert(args.archive, args.output, args.dtype, args.allow_other_sha256)


if __name__ == "__main__":
    main()
