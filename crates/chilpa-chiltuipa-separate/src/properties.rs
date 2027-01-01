//! Property tests covering arbitrary inputs, sample rates, non-finite values, cancellations and malformed models.
use crate::format::{DTYPE_F16, DTYPE_F32, DEC_CHANNELS, ENC_CHANNELS, MAGIC, VERSION, CHUNK_FRAMES, FREQ_BINS};
use crate::fft::{FFT_SIZE, HOP_SIZE};
use crate::sound::MODEL_RATE;
use crate::{Cancel, Error, Separator, Sound, Spleeter};
use proptest::prelude::*;

fn tiny_model_bytes(dtype: u32) -> Vec<u8> {
    let mut buf = Vec::new();
    buf.extend_from_slice(MAGIC);
    for v in [VERSION, dtype, 0, MODEL_RATE, FFT_SIZE as u32, HOP_SIZE as u32, FREQ_BINS as u32, CHUNK_FRAMES as u32] {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    let push_weights = |buf: &mut Vec<u8>, count: usize, val: f32| {
        if dtype == DTYPE_F32 {
            for _ in 0..count {
                buf.extend_from_slice(&val.to_le_bytes());
            }
        } else {
            // 0x0000 for 0.0, 0x3C00 for 1.0 in IEEE 754 fp16
            let h: u16 = if val == 0.0 { 0 } else { 0x3C00 };
            for _ in 0..count {
                buf.extend_from_slice(&h.to_le_bytes());
            }
        }
    };
    let push_f32s = |buf: &mut Vec<u8>, count: usize, val: f32| {
        for _ in 0..count {
            buf.extend_from_slice(&val.to_le_bytes());
        }
    };
    for _stem in 0..2 {
        for (i, &(in_c, out_c)) in ENC_CHANNELS.iter().enumerate() {
            push_weights(&mut buf, 25 * in_c * out_c, 0.0);
            push_f32s(&mut buf, out_c, 0.0);
            if i < 5 {
                push_f32s(&mut buf, out_c, 1.0);
                push_f32s(&mut buf, out_c, 0.0);
            }
        }
        for &(in_c, out_c) in &DEC_CHANNELS {
            push_weights(&mut buf, 25 * out_c * in_c, 0.0);
            push_f32s(&mut buf, out_c, 0.0);
            push_f32s(&mut buf, out_c, 1.0);
            push_f32s(&mut buf, out_c, 0.0);
        }
        push_f32s(&mut buf, 4 * 4 * 2, 0.0);
        push_f32s(&mut buf, 2, 0.0);
    }
    buf
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn corrupt_model_bytes_never_panic(data in proptest::collection::vec(any::<u8>(), 0..256)) {
        let _ = Spleeter::read(&data);
        let _ = Spleeter::unchecked(&data);
    }

    #[test]
    fn invalid_rates_always_return_error(rate in any::<u32>().prop_filter("out of range", |r| !(crate::RATE_LEAST..=crate::RATE_MOST).contains(r))) {
        let sep = Spleeter::unchecked(&tiny_model_bytes(DTYPE_F16)).unwrap();
        let res = sep.separate(Sound { samples: &[0.0, 0.0], channels: 2, rate }, &Cancel::new());
        prop_assert_eq!(res, Err(Error::Rate(rate)));
    }

    #[test]
    fn range_bounds_never_panic(start in 0usize..100, count in 0usize..100) {
        let sep = Spleeter::unchecked(&tiny_model_bytes(DTYPE_F32)).unwrap();
        let samples = vec![0.0f32; 20]; // 10 stereo frames
        let cancel = Cancel::new();
        cancel.cancel();
        let res = sep.separate_range(Sound { samples: &samples, channels: 2, rate: 44_100 }, start, count, &cancel);
        if start.saturating_add(count) > 10 {
            let is_range = matches!(res, Err(Error::Range { .. }));
            prop_assert!(is_range);
        } else {
            prop_assert_eq!(res, Err(Error::Cancelled));
        }
    }

    #[test]
    fn f16_unpack_is_finite_for_normal_and_subnormal_patterns(bits in any::<u16>()) {
        let exp = (bits >> 10) & 0x1F;
        let out = crate::format::f16_to_f32(bits);
        if exp == 31 {
            prop_assert!(out.is_infinite() || out.is_nan());
        } else {
            prop_assert!(out.is_finite());
        }
    }
}
