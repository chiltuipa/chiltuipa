type: Fixed
The background player now waits briefly (up to 4 seconds) for streaming service plugins to finish starting before it marks itself ready, so the first song played after starting again is no longer skipped as unavailable while a hung plugin cannot block startup or library music.
