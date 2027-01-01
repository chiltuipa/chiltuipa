# `chilpa-chiltuipa-mix`

A playlist from one song: reads the library once (`Library`), scores it against a seed from tags and play history and returns songs with a reason each; deterministic, no server asked. No terminal code, no dependency (only `proptest` for its tests); [rules](../more-like-this.md). It carries English reason text and the same reasons as data; the terminal part words them through `chilpa_i18n` and brings the `.po` msgids.
