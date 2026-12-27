# chilpa-radio

Internet radio as data: `http` and `https` station addresses, `.m3u` / `.pls` lists, saved stations, reconnect backoff, and Radio Browser search. Every hop of a public address is checked so a playlist cannot send the client to a loopback or private host. Every station plays through a loopback relay that applies the same hop checks and connects only to the addresses it checked. No terminal code. Not published (`publish = false`).
