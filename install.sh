#!/bin/sh
# Installs a prebuilt statusrail from GitHub Releases: download, check the SHA-256, replace the old binary.
#
#   install.sh [--version <x.y.z>] [--dir <path>]      default: the latest release, into ~/.local/bin
set -eu

releases=https://github.com/cognirail/statusrail/releases

fail() {
  echo "statusrail install: $1" >&2
  exit 1
}

# No --retry: with it, the curl that ships with macOS (8.14.1) exits 0 on a 404.
download() {
  curl --proto '=https' --tlsv1.2 -fsSL --connect-timeout 10 --max-time 120 -o "$2" "$1" ||
    fail "cannot download $1"
}

sha256() {
  if command -v sha256sum >/dev/null; then
    sha256sum "$1"
  else
    shasum -a 256 "$1"
  fi | cut -d ' ' -f 1
}

# Everything runs from a function, so a script cut short under `curl | sh` does nothing.
main() {
  version=
  dir=$HOME/.local/bin
  while [ $# -gt 0 ]; do
    [ $# -ge 2 ] || fail "$1 needs a value"
    case $1 in
      --version) version=$2 ;;
      --dir) dir=$2 ;;
      *) fail "unknown argument $1" ;;
    esac
    shift 2
  done

  if [ -n "$version" ] && [ "$("$dir/statusrail" --version 2>/dev/null)" = "statusrail $version" ]; then
    return
  fi

  case $(uname -sm) in
    'Darwin arm64') target=aarch64-apple-darwin ;;
    'Darwin x86_64') target=x86_64-apple-darwin ;;
    'Linux aarch64' | 'Linux arm64') target=aarch64-unknown-linux-musl ;;
    'Linux x86_64') target=x86_64-unknown-linux-musl ;;
    *) fail "no prebuilt binary for $(uname -sm); build from source instead" ;;
  esac
  asset=statusrail-$target
  if [ -n "$version" ]; then
    url=$releases/download/v$version
  else
    url=$releases/latest/download
  fi

  mkdir -p "$dir"
  # Next to the destination, so the final mv is atomic: a status line rendering right now never sees half a file.
  tmp=$(mktemp -d "$dir/.statusrail.XXXXXX")
  trap 'rm -rf "$tmp"' EXIT
  trap 'exit 1' HUP INT TERM

  download "$url/SHA256SUMS" "$tmp/SHA256SUMS"
  download "$url/$asset" "$tmp/statusrail"
  expected=$(awk -v asset="$asset" '$2 == asset { print $1 }' "$tmp/SHA256SUMS")
  [ -n "$expected" ] || fail "$url/SHA256SUMS does not list $asset"
  [ "$(sha256 "$tmp/statusrail")" = "$expected" ] || fail "checksum mismatch for $url/$asset"

  chmod 755 "$tmp/statusrail"
  installed=$("$tmp/statusrail" --version) || fail "$asset does not run on this machine"
  mv -f "$tmp/statusrail" "$dir/statusrail"
  echo "$installed installed at $dir/statusrail"
}

main "$@"
