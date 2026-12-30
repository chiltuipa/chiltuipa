#!/bin/sh
# Manual radio format survey across public Radio Browser stations or a local URL file.
# Never called by CI so automated test runs never connect to external stations.
set -eu
exec cargo run --locked -p chilpa-chiltuipa-radio --example survey -- "$@"
