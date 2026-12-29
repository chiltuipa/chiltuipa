# chilpa-chiltuipa-serverlist

The music servers page as data: the servers Chilpa lists (`servers()`), the steps of adding one as `ServerSetup` reports them, and a typed password held in a `Secret` that never prints, is never copied and is wiped when dropped. Nothing is judged or stored here: every action is returned as a `Request` for the program to carry out through the facade, which alone keeps passwords (in Chilpa's own store). Not published (`publish = false`).
