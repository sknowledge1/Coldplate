#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
name=coldplate-dev
image=registry.fedoraproject.org/fedora-toolbox:45

usage() {
    cat <<EOF
usage: tools/setup-dev-container.sh

Makes the $name container with everything needed to build
Coldplate, or adds what is missing to the one that is there. The host stays
untouched, which matters on image-based systems. Needs distrobox
(https://distrobox.it).
EOF
}

case "${1:-}" in
    "") ;;
    -h | --help) usage; exit 0 ;;
    *) usage >&2; exit 2 ;;
esac

if ! command -v distrobox >/dev/null; then
    echo "setup-dev-container: distrobox is missing. Install it first: https://distrobox.it" >&2
    exit 1
fi

if ! distrobox list | grep -qw "$name"; then
    distrobox create --name "$name" --image "$image" --no-entry --yes
fi

script="$(cat <<'EOF'
    set -euo pipefail
    sudo dnf install -y --setopt=install_weak_deps=False \
        gcc gcc-c++ clang lld cmake ninja-build make pkgconf-pkg-config git python3 perl-core \
        fontconfig-devel freetype-devel \
        libxkbcommon-devel libxkbcommon-x11-devel wayland-devel wayland-protocols-devel \
        libX11-devel libxcb-devel libXcursor-devel libXi-devel libXrandr-devel \
        mesa-libGL-devel mesa-libEGL-devel mesa-libgbm-devel libglvnd-devel \
        vulkan-loader-devel vulkan-headers systemd-devel \
        usbutils wireshark-cli rustup desktop-file-utils appstream squashfs-tools patchelf file \
        python3-aiohttp python3-tomlkit minisign ShellCheck pipx
    if [ ! -x "$HOME/.cargo/bin/cargo" ]; then
        rustup-init -y --no-modify-path --profile default
    fi
    source "$HOME/.cargo/env"
    cd "$1"
    rustup toolchain install
    rustup toolchain install nightly --profile minimal
    if ! command -v cargo-deny >/dev/null; then
        cargo install cargo-deny --version 0.22.1 --locked
    fi
    rustup toolchain install nightly --profile minimal
    if ! command -v cargo-fuzz >/dev/null; then
        cargo install cargo-fuzz --version 0.13.2 --locked
    fi
    rustc --version
    cargo --version
EOF
)"

distrobox enter "$name" -- bash -c "$script" _ "$root"
