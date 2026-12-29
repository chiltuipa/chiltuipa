# chilpa-chiltuipa-ban

Whether a song names somebody on Chilpa's blacklist: as its main artist, or as a guest it states ("feat.", a second name after a semicolon, a guest in the title). Strings in, a yes or no out: no list of its own, no I/O, no terminal code, no Chilpa crate. Named like Chilpa's core crates so that Chilpa could take it as it is; it is not Chilpa's and is not published (`publish = false`).

Names are compared as a whole, without case, accents, the kind of quotes and dashes, extra spaces and a leading "The" ("Fen, The"). "A & B" is one name unless the caller can say it is two.
