# chilpa-radio

Internet radio as data: `http` and `https` station addresses, `.m3u` / `.pls` lists, saved stations, reconnect backoff, and Radio Browser search. Whether a hop may be private is decided on the addresses it connects to, and only ever from private to public, so a playlist, a redirect or a changed DNS answer cannot send the client to a loopback or private host. Every station plays through a loopback relay that applies the same hop checks and connects only to the addresses it checked. No terminal code. Not published (`publish = false`).
