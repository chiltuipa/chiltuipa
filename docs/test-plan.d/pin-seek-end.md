order: 900
risk: The player stops answering after a seek near the end of a 24 bit / 192 kHz file (#231)
test: `tests/seek_end.rs`, ignored unless `CHILTUIPA_SEEK_MUSIC` names a folder with the files: 100 seeks, then a new play request must start a song; with the file output only, PipeWire not tested
where: by hand
state: partial
