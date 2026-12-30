type: Changed
The background player uses less memory on large libraries: it returns freed memory to the system after startup and after each server sync on Linux (glibc), avoids keeping every album in memory during and after the compilation hunt, avoids cloning full queue row text for every track in the queue, and looks up the playing track id without reading the whole queue.
