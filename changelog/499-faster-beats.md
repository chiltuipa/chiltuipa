type: Changed
The beat finder (`chilpa-chiltuipa-beats`) now runs faster and uses less peak memory by processing audio in 30 s pieces across one or more CPU cores, keeping the exact same answer for every thread count (part of #499).
