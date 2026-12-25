#!/bin/sh
# Runs the plugin's own statusrail, first installing the version this plugin was published with.
#
#   plugin-statusrail.sh <plugin data directory> <statusrail arguments…>
set -eu

root=$(dirname "$0")/..
bin=$1/bin
shift
version=$(sed -n 's/^ *"version": "\([^"]*\)".*/\1/p' "$root/.claude-plugin/plugin.json")
sh "$root/install.sh" --version "$version" --dir "$bin"
exec "$bin/statusrail" "$@"
