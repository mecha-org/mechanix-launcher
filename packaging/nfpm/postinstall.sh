#!/bin/sh
# The mxpin tool's user and state directory, then the tool setuid to that
# user. Until this runs the tool refuses (NotSetUp) and the PIN is
# unavailable, which is safe. chown clears the setuid bit, so chmod comes
# after it; 04555 leaves the binary read-only to its owner too.
set -e
systemd-sysusers mxpin.conf
systemd-tmpfiles --create mxpin.conf
chown mxpin:root /usr/libexec/mechanix/mxpin
chmod 04555 /usr/libexec/mechanix/mxpin
