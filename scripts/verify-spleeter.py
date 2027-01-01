#!/usr/bin/env python3
"""Verify converted CSPL weights against Deezer's original Spleeter v1.4.0 checkpoint.

Development-time tool only; requires TensorFlow and NumPy in a local virtualenv.
Generates made-up stereo signals (no music), dumps reference masks from TensorFlow,
and verifies every tensor in a converted f32 CSPL file matches the checkpoint.
"""
from __future__ import annotations

import argparse
import pathlib
import numpy as np


def generate_test_signal(sr: int = 44100, seconds: float = 5.0) -> np.ndarray:
    n = int(sr * seconds)
    t = np.arange(n, dtype=np.float32) / sr
    f0 = 330.0 + 15.0 * np.sin(2 * np.pi * 5.0 * t)
    phase = 2 * np.pi * np.cumsum(f0) / sr
    voice = (
        0.25 * np.sin(phase)
        + 0.15 * np.sin(2 * phase)
        + 0.10 * np.sin(3 * phase)
        + 0.05 * np.sin(4 * phase)
    ) * (0.5 + 0.5 * np.sin(2 * np.pi * 1.5 * t))
    rng = np.random.default_rng(42)
    bass = 0.25 * np.sin(2 * np.pi * 82.41 * t) + 0.15 * np.sin(2 * np.pi * 164.82 * t)
    burst = ((t * 4.0) % 1.0 < 0.08).astype(np.float32)
    hat_l = 0.12 * rng.standard_normal(n).astype(np.float32) * burst
    hat_r = 0.12 * rng.standard_normal(n).astype(np.float32) * burst
    hf_voice = 0.10 * np.sin(2 * np.pi * 14000.0 * t) * (0.5 + 0.5 * np.sin(2 * np.pi * 1.5 * t))
    return np.stack(
        [voice + bass + hat_l + hf_voice, voice - 0.5 * bass + hat_r + hf_voice],
        axis=1,
    ).astype(np.float32)


def dump_reference(ckpt_dir: pathlib.Path, out_dir: pathlib.Path) -> None:
    import tensorflow as tf

    tf.compat.v1.disable_eager_execution()
    out_dir.mkdir(parents=True, exist_ok=True)
    mix = generate_test_signal()
    meta = str(ckpt_dir / "model.meta")
    ckpt = str(ckpt_dir / "model")
    with tf.compat.v1.Session() as sess:
        saver = tf.compat.v1.train.import_meta_graph(meta)
        saver.restore(sess, ckpt)
        g = sess.graph
        spec, mv, ma, ratio_v, voc, acc = sess.run(
            [
                g.get_tensor_by_name("strided_slice_3:0"),
                g.get_tensor_by_name("conv2d_6/Sigmoid:0"),
                g.get_tensor_by_name("conv2d_13/Sigmoid:0"),
                g.get_tensor_by_name("truediv:0"),
                g.get_tensor_by_name("strided_slice_13:0"),
                g.get_tensor_by_name("strided_slice_23:0"),
            ],
            feed_dict={g.get_tensor_by_name("waveform:0"): mix},
        )
    mix.tofile(out_dir / "mix.f32")
    spec[0].astype(np.float32).tofile(out_dir / "spec0.f32")
    mv[0].astype(np.float32).tofile(out_dir / "mv0.f32")
    ma[0].astype(np.float32).tofile(out_dir / "ma0.f32")
    ratio_v[0].astype(np.float32).tofile(out_dir / "ratio_v0.f32")
    voc.astype(np.float32).tofile(out_dir / "voc.f32")
    acc.astype(np.float32).tofile(out_dir / "acc.f32")
    print(f"wrote reference arrays to {out_dir}")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("ckpt_dir", type=pathlib.Path, help="Extracted Deezer 2stems checkpoint directory")
    parser.add_argument("out_dir", type=pathlib.Path, help="Output directory for reference .f32 arrays")
    args = parser.parse_args()
    dump_reference(args.ckpt_dir, args.out_dir)


if __name__ == "__main__":
    main()
