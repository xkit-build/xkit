#!/bin/sh
# Installs xkit on Linux and macOS: downloads the release for this machine, checks it against the SHA256SUMS of the
# release, then `xkit self install` puts it into ~/.local/bin and that on the PATH.
#
#   curl -fsSL https://xkit.build/install.sh | sh
#   curl -fsSL https://xkit.build/install.sh | sh -s -- --dir /usr/local/bin --no-modify-path
#
# XKIT_VERSION installs that release instead of the newest, XKIT_RELEASES takes them from a mirror laid out like
# https://github.com/xkit-build/xkit/releases, XKIT_INSTALL_DIR is the directory without --dir.
# Everything is in main, so a download cut off halfway runs nothing.
set -eu

main() {
    releases="${XKIT_RELEASES:-https://github.com/xkit-build/xkit/releases}"
    releases="${releases%/}"

    case "$(uname -s)" in
        Darwin) system=apple-darwin ;;
        Linux) system=unknown-linux-musl ;;
        *) fail "there is no release for $(uname -s), build xkit from its sources: https://github.com/xkit-build/xkit" ;;
    esac

    case "$(uname -m)" in
        x86_64 | amd64) architecture=x86_64 ;;
        arm64 | aarch64) architecture=aarch64 ;;
        *) fail "there is no release for $(uname -m), build xkit from its sources: https://github.com/xkit-build/xkit" ;;
    esac

    # a shell under Rosetta on Apple silicon gets the native build
    if [ "$system" = apple-darwin ] && [ "$architecture" = x86_64 ] \
        && [ "$(sysctl -n sysctl.proc_translated 2>/dev/null || true)" = 1 ]; then
        architecture=aarch64
    fi

    target="$architecture-$system"
    archive="xkit-$target.tar.gz"

    if [ -n "${XKIT_VERSION:-}" ]; then
        base="$releases/download/v${XKIT_VERSION#v}"
    else
        base="$releases/latest/download"
    fi

    temporary="$(mktemp -d 2>/dev/null || mktemp -d -t xkit)"
    trap 'rm -rf "$temporary"' EXIT
    trap 'exit 1' INT TERM

    download "$base/$archive" "$temporary/$archive"
    download "$base/SHA256SUMS" "$temporary/SHA256SUMS"

    expected="$(awk -v archive="$archive" '$2 == archive || $2 == "*" archive { print $1 }' "$temporary/SHA256SUMS")"
    [ -n "$expected" ] || fail "the SHA256SUMS of the release lists no $archive"
    actual="$(sha256 "$temporary/$archive")"
    [ "$expected" = "$actual" ] || fail "$archive does not match the SHA256SUMS of the release: $actual instead of $expected"

    tar -xzf "$temporary/$archive" -C "$temporary"
    "$temporary/xkit-$target/xkit" self install "$@"
}

download() {
    # only https unless the mirror itself is plain http, a redirect does not go back to it
    case "$1" in
        https://*) curl_protocol="--proto =https" wget_protocol="--https-only" ;;
        *) curl_protocol="" wget_protocol="" ;;
    esac

    if command -v curl >/dev/null 2>&1; then
        # shellcheck disable=SC2086
        curl -fsSL $curl_protocol --retry 2 -o "$2" "$1" || fail "could not download $1"
    elif command -v wget >/dev/null 2>&1; then
        # shellcheck disable=SC2086
        wget -q $wget_protocol -O "$2" "$1" || fail "could not download $1"
    else
        fail "curl or wget is needed to download xkit"
    fi
}

sha256() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | awk '{ print $1 }'
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$1" | awk '{ print $1 }'
    elif command -v openssl >/dev/null 2>&1; then
        openssl dgst -sha256 -r "$1" | awk '{ print $1 }'
    else
        fail "sha256sum, shasum or openssl is needed to check the download"
    fi
}

fail() {
    echo "xkit install: $*" >&2
    exit 1
}

main "$@"
