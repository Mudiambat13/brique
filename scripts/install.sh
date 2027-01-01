#!/bin/sh
# Installs `brique` and `stone` in ~/.brique/bin, on Linux and macOS.
#
#   curl -fsSL https://github.com/Mudiambat13/brique/releases/latest/download/install.sh | sh
#
# BRIQUE_VERSION=0.18.0  installs that version instead of the latest one
# BRIQUE_HOME=/some/dir  installs in /some/dir/bin
# BRIQUE_DOWNLOAD=URL    takes the files from there
set -eu

fail() {
    echo "brique: $1" >&2
    exit 1
}

# In a function, so that a download cut short runs nothing.
main() {
    case "$(uname -s)" in
        Linux) system=linux ;;
        Darwin) system=macos ;;
        *) fail "no ready-made version for $(uname -s); build it from the sources" ;;
    esac
    case "$(uname -m)" in
        x86_64 | amd64) machine=x86_64 ;;
        aarch64 | arm64) machine=aarch64 ;;
        *) fail "no ready-made version for $(uname -m); build it from the sources" ;;
    esac
    if [ "$system" = linux ] && (ldd --version 2>&1 || true) | grep -qi musl; then
        fail "no ready-made version for musl (Alpine); build it from the sources"
    fi

    releases=https://github.com/Mudiambat13/brique/releases
    if [ -n "${BRIQUE_DOWNLOAD:-}" ]; then
        from=$BRIQUE_DOWNLOAD
    elif [ -n "${BRIQUE_VERSION:-}" ]; then
        from=$releases/download/v${BRIQUE_VERSION#v}
    else
        from=$releases/latest/download
    fi
    bin=${BRIQUE_HOME:-$HOME/.brique}/bin
    name=brique-$machine-$system
    archive=$name.tar.gz

    tmp=$(mktemp -d)
    trap 'rm -rf "$tmp"' EXIT
    echo "Downloading $from/$archive"
    get "$from/$archive" "$tmp/$archive"
    get "$from/SHA256SUMS" "$tmp/SHA256SUMS"

    expected=$(awk -v f="$archive" '$2 == f || $2 == "*" f { print $1 }' "$tmp/SHA256SUMS")
    if command -v sha256sum > /dev/null; then
        actual=$(sha256sum "$tmp/$archive" | cut -d ' ' -f 1)
    else
        actual=$(shasum -a 256 "$tmp/$archive" | cut -d ' ' -f 1)
    fi
    if [ -z "$expected" ] || [ "$expected" != "$actual" ]; then
        fail "the checksum of $archive is wrong; nothing was installed"
    fi

    tar xzf "$tmp/$archive" -C "$tmp"
    "$tmp/$name/brique" --version > /dev/null || fail "the program does not run on this system; build it from the sources"
    mkdir -p "$bin"
    for program in brique stone; do
        # replaced in one step, even if it is running
        cp "$tmp/$name/$program" "$bin/.$program.new"
        mv -f "$bin/.$program.new" "$bin/$program"
    done
    echo "Installed $("$bin/brique" --version) in $bin"

    found=$(command -v brique || true)
    if [ "$found" != "$bin/brique" ]; then
        if [ -n "$found" ]; then
            echo "Another brique comes first: $found"
        fi
        case "${SHELL:-}" in
            */zsh) profile="$HOME/.zshrc" ;;
            */bash) profile="$HOME/.bashrc" ;;
            *) profile="$HOME/.profile" ;;
        esac
        echo
        echo "To use it, run this, then open a new terminal:"
        echo
        echo "  echo 'export PATH=\"$bin:\$PATH\"' >> $profile"
    fi
}

get() {
    if command -v curl > /dev/null; then
        curl -fsSL "$1" -o "$2" || fail "cannot download $1"
    elif command -v wget > /dev/null; then
        wget -q "$1" -O "$2" || fail "cannot download $1"
    else
        fail "curl or wget is needed"
    fi
}

main
