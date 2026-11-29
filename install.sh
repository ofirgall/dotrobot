#!/bin/sh
# dots installer: curl -fsSL https://raw.githubusercontent.com/ofirgall/dotrobot/main/install.sh | sh
#
# Environment:
#   DOTS_VERSION        release tag to install (for example v1.0.0); default is the latest release
#   DOTS_INSTALL_DIR    where to put the binary; default ~/.local/bin
#   DOTS_DOWNLOAD_BASE  directory URL holding the assets and SHA256SUMS (file:// works); for tests
#   DOTS_TARGET         override the detected target triple; for tests
set -eu

REPO="ofirgall/dotrobot"

err() {
    printf 'dots installer: error: %s\n' "$*" >&2
    exit 1
}

info() {
    printf 'dots installer: %s\n' "$*"
}

# Detect the release target for this machine.
detect_target() {
    os=$(uname -s)
    arch=$(uname -m)
    case "$arch" in
        x86_64 | amd64) arch=x86_64 ;;
        aarch64 | arm64) arch=aarch64 ;;
        *) err "unsupported architecture: $arch" ;;
    esac
    case "$os" in
        Darwin) echo "universal-apple-darwin" ;;
        Linux) echo "${arch}-unknown-linux-musl" ;;
        *) err "unsupported OS: $os (on Windows use install.ps1)" ;;
    esac
}

# fetch URL DEST
fetch() {
    if command -v curl >/dev/null 2>&1; then
        curl -fsSL -o "$2" "$1" || err "download failed: $1"
    elif command -v wget >/dev/null 2>&1; then
        wget -q -O "$2" "$1" || err "download failed: $1"
    else
        err "need curl or wget"
    fi
}

sha256_of() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | cut -d ' ' -f 1
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$1" | cut -d ' ' -f 1
    else
        err "need sha256sum or shasum to verify the download"
    fi
}

target=${DOTS_TARGET:-$(detect_target)}
asset="dots-${target}.tar.gz"

if [ -n "${DOTS_DOWNLOAD_BASE:-}" ]; then
    base=${DOTS_DOWNLOAD_BASE%/}
elif [ -n "${DOTS_VERSION:-}" ]; then
    base="https://github.com/${REPO}/releases/download/${DOTS_VERSION}"
else
    base="https://github.com/${REPO}/releases/latest/download"
fi

if [ -n "${DOTS_INSTALL_DIR:-}" ]; then
    install_dir=$DOTS_INSTALL_DIR
else
    [ -n "${HOME:-}" ] || err "HOME is not set; set DOTS_INSTALL_DIR"
    install_dir="$HOME/.local/bin"
fi

tmp=$(mktemp -d 2>/dev/null || mktemp -d -t dots-install) || err "cannot create a temp dir"
trap 'rm -rf "$tmp"' EXIT INT TERM

info "downloading $asset from $base"
fetch "$base/$asset" "$tmp/$asset"
fetch "$base/SHA256SUMS" "$tmp/SHA256SUMS"

# SHA256SUMS lines are "<hash>  <name>" (a "*" before the name marks binary mode).
expected=$(awk -v n="$asset" '{ f = $2; sub(/^\*/, "", f); if (f == n) { print $1; exit } }' "$tmp/SHA256SUMS")
[ -n "$expected" ] || err "$asset is not listed in SHA256SUMS; nothing was installed"
actual=$(sha256_of "$tmp/$asset")
if [ "$expected" != "$actual" ]; then
    err "checksum mismatch for $asset (expected $expected, got $actual); nothing was installed"
fi
info "checksum ok"

mkdir "$tmp/x"
tar -xzf "$tmp/$asset" -C "$tmp/x" || err "cannot unpack $asset"
[ -f "$tmp/x/dots" ] || err "$asset does not contain a dots binary; nothing was installed"

mkdir -p "$install_dir" || err "cannot create $install_dir"
cp "$tmp/x/dots" "$install_dir/dots.new" || err "cannot write to $install_dir"
chmod 755 "$install_dir/dots.new"
mv -f "$install_dir/dots.new" "$install_dir/dots"
info "installed $install_dir/dots"

case ":${PATH:-}:" in
    *":$install_dir:"*) ;;
    *)
        info "$install_dir is not on your PATH; add it with:"
        printf '    export PATH="%s:$PATH"\n' "$install_dir"
        ;;
esac
