type: Fixed
On macOS the program is no longer killed when a plugin runs: the signature now carries the permission the plugin engine needs, and the release check refuses a program without it (#373).
