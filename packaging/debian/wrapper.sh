#!/bin/sh
export XDG_DATA_DIRS="${XDG_DATA_DIRS:-/usr/local/share:/usr/share}:/usr/share/cadence"
exec /usr/libexec/cadence/cadence "$@"
