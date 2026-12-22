#!/bin/sh
# Tests the Linux audio code against a private copy of PipeWire, so your own sound is not touched.
# On Ubuntu or Debian, install pipewire-bin, pipewire-pulse, wireplumber, pulseaudio-utils and dbus first.
set -eu
cd "$(dirname "$0")/.."
folder=$(mktemp -d)
trap 'rm -rf "$folder"' EXIT
export XDG_RUNTIME_DIR="$folder" XDG_STATE_HOME="$folder/state" XDG_CONFIG_HOME="$folder/config"
export PATCHCABLE_TRIAL="$folder"
unset PIPEWIRE_REMOTE PULSE_SERVER
dbus-run-session -- cargo test -p patchcable-audio --test pipewire "$@" -- --ignored --test-threads=1
