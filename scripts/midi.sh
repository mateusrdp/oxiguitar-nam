#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors
#
# Puts midi.oxp, the MIDI plugin this one needs (oxiguitar.midi), at
# target/midi/midi.oxp for the system this runs on, and prints its path.
# The tests (tests/host.rs) look for it there, or at $OXIGUITAR_MIDI_OXP.
#
#   scripts/midi.sh            the latest release of mateusrdp/oxiguitar-midi:
#                              its zip for this system, checked against the
#                              release's SHA256SUMS (a test downloads our own
#                              release; the plugin itself never downloads)
#   scripts/midi.sh REF        built from that tag or branch of the repository,
#                              for CI before a release has the fix it needs
#
# Needs curl, python3 (and Rust for a REF).
set -euo pipefail
trap 'echo "::error::midi.sh line $LINENO: $BASH_COMMAND" >&2' ERR

ref="${1:-}"
here="$(cd "$(dirname "$0")/.." && pwd)"
dest="$here/target/midi"
mkdir -p "$dest"
rm -f "$dest/midi.oxp"

case "$(uname -s)" in
    Linux) system=linux ;;
    Darwin) system=macos ;;
    *) system=windows ;;
esac
arch="$(uname -m)"
case "$system-$arch" in
    macos-*) target=macos-universal ;;
    *-aarch64 | *-arm64) target="$system-arm64"; [[ "$system" == linux ]] && target=linux-aarch64 ;;
    *) target="$system-x86_64" ;;
esac

if [[ -n "$ref" ]]; then
    work="$(mktemp -d)"
    trap 'rm -rf "$work"' EXIT
    git clone --quiet --depth 1 --branch "$ref" https://github.com/mateusrdp/oxiguitar-midi "$work/midi"
    # scripts/test-all.py --ignore-rust-version sets OXIGUITAR_IGNORE_RUST_VERSION.
    flags=()
    [[ -n "${OXIGUITAR_IGNORE_RUST_VERSION:-}" ]] && flags+=(--ignore-rust-version)
    (cd "$work/midi" && cargo rustc --locked --release --features oxp --crate-type cdylib ${flags[@]+"${flags[@]}"} > /dev/null)
    case "$system" in
        linux) library="$work/midi/target/release/liboxiguitar_midi_plugin.so" ;;
        macos) library="$work/midi/target/release/liboxiguitar_midi_plugin.dylib" ;;
        *) library="$work/midi/target/release/oxiguitar_midi_plugin.dll" ;;
    esac
    # A plugin file is a tar archive (mateusrdp/oxiguitar#347): the
    # manifest first, the library second, as build-oxp.sh packs this one.
    mkdir "$work/stage"
    cp "$work/midi/manifest.json" "$work/stage/manifest.json"
    cp "$library" "$work/stage/plugin.${library##*.}"
    (cd "$work/stage" && COPYFILE_DISABLE=1 tar --format=ustar -cf - manifest.json "plugin.${library##*.}") > "$dest/midi.oxp"
else
    # Every release is a pre-release until v1.0, and releases/latest
    # answers 404 for those: take the newest published one.
    releases="$(curl -fsSL --retry 5 "https://api.github.com/repos/mateusrdp/oxiguitar-midi/releases?per_page=20")"
    tag="$(python3 -c '
import json, re, sys
tags = [r["tag_name"] for r in json.load(sys.stdin) if not r.get("draft")]
print(max(tags, key=lambda t: tuple(int(n) for n in re.findall(r"\d+", t)[:3])))' <<< "$releases")"
    version="${tag#v}"
    zip="oxiguitar-midi-$version-$target.zip"
    base="https://github.com/mateusrdp/oxiguitar-midi/releases/download/$tag"
    curl -fsSL --retry 5 -o "$dest/$zip" "$base/$zip"
    curl -fsSL --retry 5 -o "$dest/SHA256SUMS" "$base/SHA256SUMS"
    want="$(awk -v n="$zip" '$2 == n || $2 == "*" n { print $1 }' "$dest/SHA256SUMS")"
    have="$(python3 -c 'import hashlib,sys; print(hashlib.sha256(open(sys.argv[1],"rb").read()).hexdigest())' "$dest/$zip")"
    [[ -n "$want" && "$want" == "$have" ]] || { echo "$zip does not match SHA256SUMS" >&2; exit 1; }
    python3 - "$dest/$zip" "$dest/midi.oxp" <<'PY'
import sys, zipfile
with zipfile.ZipFile(sys.argv[1]) as z:
    # The zip holds one plugin file, named midi-VERSION-SYSTEM-ARCH.oxp.
    (name,) = [n for n in z.namelist() if n.endswith(".oxp")]
    open(sys.argv[2], "wb").write(z.read(name))
PY
    echo "oxiguitar-midi $version" >&2
    # A release from before OxiGuitar 0.23 holds the library alone, which
    # OxiGuitar no longer loads (mateusrdp/oxiguitar#347).
    if [[ "$(dd if="$dest/midi.oxp" bs=1 skip=257 count=5 2> /dev/null)" != ustar ]]; then
        echo "oxiguitar-midi $version's file is of the format before OxiGuitar 0.23: build a tag instead (scripts/midi.sh v0.2.6)" >&2
        exit 1
    fi
    # A release for another major version of the plugin interface can't be
    # loaded by the SDK's host the tests use (mateusrdp/oxiguitar#346).
    major="$(tar -xOf "$dest/midi.oxp" manifest.json | python3 -c 'import json,sys; print(json.load(sys.stdin)["interface"].split(".")[0])')"
    if [[ "$major" != 2 ]]; then
        echo "oxiguitar-midi $version is built for plugin interface $major, this plugin for 2: build a branch or tag instead (scripts/midi.sh interface-2)" >&2
        exit 1
    fi
fi
echo "$dest/midi.oxp"
