#!/bin/sh
# Installs a prebuilt roomcast binary from the GitHub releases.
#
#   ROOMCAST_VERSION      release tag to install (default: the newest one)
#   ROOMCAST_INSTALL_DIR  where to put the binary (default: ~/.local/bin)

set -eu

REPO="dutlabs/roomcast"

fail() {
    echo "error: $1" >&2
    exit 1
}

# The gnu build needs glibc 2.35 or newer; musl runs on any Linux.
linux_libc() {
    version=$(getconf GNU_LIBC_VERSION 2>/dev/null | awk '{print $2}')
    major=${version%%.*}
    minor=${version#*.}

    if [ "$major" = 2 ] && [ "$minor" -ge 35 ]; then
        echo gnu
    else
        echo musl
    fi
}

detect_target() {
    case "$(uname -s)-$(uname -m)" in
        Linux-x86_64)               echo "x86_64-unknown-linux-$(linux_libc)" ;;
        Linux-aarch64|Linux-arm64)  echo "aarch64-unknown-linux-$(linux_libc)" ;;
        Darwin-x86_64)              echo "x86_64-apple-darwin" ;;
        Darwin-arm64)               echo "aarch64-apple-darwin" ;;
        *) fail "unsupported platform: $(uname -s) $(uname -m)" ;;
    esac
}

# The releases are pre-releases, which GitHub's "latest" link skips, so ask the
# API for the first one in the list.
newest_version() {
    curl -fsSL "https://api.github.com/repos/$REPO/releases?per_page=1" |
        sed -n 's/.*"tag_name": *"\([^"]*\)".*/\1/p'
}

# Everything runs from main, so a partially downloaded script does nothing.
main() {
    target=$(detect_target)
    version=${ROOMCAST_VERSION:-$(newest_version)}
    install_dir=${ROOMCAST_INSTALL_DIR:-$HOME/.local/bin}

    [ -n "$version" ] || fail "cannot find the newest release"

    archive="roomcast-$version-$target.tar.gz"
    url="https://github.com/$REPO/releases/download/$version/$archive"

    tmp=$(mktemp -d)
    trap 'rm -rf "$tmp"' EXIT

    echo "downloading roomcast $version ($target)"
    curl -fsSL -o "$tmp/$archive" "$url" || fail "cannot download $url"
    tar -xzf "$tmp/$archive" -C "$tmp"

    mkdir -p "$install_dir"
    mv "$tmp/roomcast" "$install_dir/roomcast"
    echo "installed $install_dir/roomcast"

    case ":$PATH:" in
        *":$install_dir:"*) ;;
        *) echo "add $install_dir to your PATH to run roomcast" ;;
    esac
}

main
