# chilpa-radio

Internet radio as data: `http` and `https` station addresses, `.m3u` / `.pls` lists, saved stations, reconnect backoff, and Radio Browser search. Every hop of a public address is checked so a playlist cannot send the client to a loopback or private host. Playback of a public stream goes through a loopback relay that applies the same hop checks. No terminal code. Not published (`publish = false`).
