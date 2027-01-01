type: Changed
The beat finder (`chilpa-chiltuipa-beats`) now runs on several CPU cores with runtime-dispatched matrix multiplication and SIMD softmax/GELU, keeps peak memory flat by processing audio in 30 s pieces, and skips fade-out tails when choosing `--beats-window` (part of [#520](https://github.com/chiltuipa/chiltuipa/issues/520)).
