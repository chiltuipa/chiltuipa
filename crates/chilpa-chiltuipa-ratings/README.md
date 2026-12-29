# chilpa-chiltuipa-ratings

The scale of a rating and what a number key does to it. A core crate in Chilpa's style: no terminal code, no dependency (`proptest` only for the tests), no text the user reads, and no storage. A rating is read and written through `chilpa-api` (`Chilpa::marks`, `Marks::stars`, `Chilpa::rate_as`); this crate never touches a music file or Chilpa's data.

- Scale: whole stars 1 to 5, 0 is unrated, as Chilpa stores them.
- Keys: `1` to `5` set, `0` clears, the same number again clears. Other characters are not rating keys.
- Forms: `compact()` ("3★") for lists and `row()` ("★★★☆☆") for places with room.

The terminal part is `crates/chiltuipa/src/app/rating.rs`.
