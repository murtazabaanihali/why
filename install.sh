#!/bin/sh
# Run with sh, not source. Keep the download and replacement on one filesystem.
(
    set -eu

    fail() {
        printf 'why: %s\n' "$*" >&2
        exit 1
    }

    if [ "$#" -ne 0 ]; then
        if [ "$#" -ne 1 ] || [ "$1" != --source ]; then
            fail 'usage: ./install.sh [--source]'
        fi
        [ -z "${WHY_VERSION:-}${WHY_INSTALL_DIR:-}" ] ||
            fail 'WHY_VERSION and WHY_INSTALL_DIR are for prebuilt releases only'
        command -v cargo >/dev/null 2>&1 || fail 'install stable Rust and Cargo to build from source'
        CDPATH='' cd "$(dirname "$0")"
        exec cargo install --locked --path . --bin why
    fi

    umask 077
    releases=https://github.com/murtazabaanihali/why/releases
    if [ -n "${WHY_VERSION:-}" ]; then
        version=${WHY_VERSION#v}
        case $version in
            *[!0-9A-Za-z.+-]*) fail 'invalid WHY_VERSION' ;;
        esac
        printf '%s\n' "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?(\+[0-9A-Za-z.-]+)?$' ||
            fail 'expected WHY_VERSION like v0.1.0 or 0.1.0'
        base=$releases/download/v$version
    else
        base=$releases/latest/download
    fi

    machine=$(uname -m)
    case $(uname -s) in
        Linux)
            getconf GNU_LIBC_VERSION >/dev/null 2>&1 || fail 'Linux binaries require glibc'
            platform=unknown-linux-gnu ;;
        Darwin)
            # Prefer native Apple Silicon even when running under Rosetta.
            if [ "$(sysctl -n hw.optional.arm64 2>/dev/null || :)" = 1 ]; then
                machine=arm64
            fi
            platform=apple-darwin ;;
        *) fail 'supported systems are Linux (glibc) and macOS' ;;
    esac
    case $machine in
        x86_64|amd64) arch=x86_64 ;;
        arm64|aarch64) arch=aarch64 ;;
        *) fail "unsupported CPU: $machine" ;;
    esac
    archive=why-$arch-$platform.tar.gz

    dir=${WHY_INSTALL_DIR:-${HOME:?set HOME or WHY_INSTALL_DIR}/.local/bin}
    case $dir in
        /*) ;;
        *) fail 'WHY_INSTALL_DIR must be an absolute path' ;;
    esac
    dest=$dir/why
    if [ -L "$dest" ] || { [ -e "$dest" ] && [ ! -f "$dest" ]; }; then
        fail "refusing to replace a symlink or non-file: $dest"
    fi
    mkdir -p "$dir"
    tmp=$(mktemp -d "$dir/.why.XXXXXXXX")
    trap 'rm -rf "$tmp"' EXIT
    trap 'exit 1' HUP INT TERM

    for file in "$archive" SHA256SUMS.txt; do
        curl -q --fail --silent --show-error --location --retry 3 \
            --proto '=https' --proto-redir '=https' --output "$tmp/$file" "$base/$file"
    done
    if command -v sha256sum >/dev/null 2>&1; then
        digest=$(sha256sum < "$tmp/$archive")
    elif command -v shasum >/dev/null 2>&1; then
        digest=$(shasum -a 256 < "$tmp/$archive")
    else
        fail 'need sha256sum or shasum'
    fi
    checksum=$(awk -v name="$archive" '($2 == name || $2 == "*" name) && NF == 2 { print $1; exit }' "$tmp/SHA256SUMS.txt")
    [ -n "$checksum" ] || fail "missing checksum for $archive in SHA256SUMS.txt"
    [ "$checksum" = "${digest%% *}" ] || fail 'SHA-256 checksum mismatch'

    # Never allow archive paths or symlinks to determine where we write.
    tar -xOzf "$tmp/$archive" why > "$tmp/why"
    [ -s "$tmp/why" ] || fail 'archive has no binary'
    chmod 755 "$tmp/why"
    mv -f "$tmp/why" "$dest"
    printf 'Installed %s\nPATH was not modified.\n' "$dest"
)
