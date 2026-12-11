#!/usr/bin/env sh
set -eu

REPO="picogeeks/pivolt"
BINARY_NAME="pivolt"
INSTALL_DIR="${INSTALL_DIR:-/usr/local/bin}"
VERSION="${PIVOLT_VERSION:-}"

log() {
  printf '%s\n' "$*"
}

err() {
  printf 'Error: %s\n' "$*" >&2
  exit 1
}

need_cmd() {
  command -v "$1" >/dev/null 2>&1
}

download_file() {
  url="$1"
  dest="$2"
  if need_cmd curl; then
    curl -fsSL "$url" -o "$dest"
  elif need_cmd wget; then
    wget -qO "$dest" "$url"
  else
    err "curl or wget is required to download ${BINARY_NAME}"
  fi
}

fetch_stdout() {
  url="$1"
  if need_cmd curl; then
    curl -fsSL "$url"
  elif need_cmd wget; then
    wget -qO- "$url"
  else
    err "curl or wget is required to query GitHub releases"
  fi
}

detect_os() {
  os=$(uname -s | tr '[:upper:]' '[:lower:]')
  case "$os" in
    linux) printf 'linux' ;;
    darwin) printf 'darwin' ;;
    *) err "Unsupported operating system: $os" ;;
  esac
}

detect_arch() {
  arch=$(uname -m)
  case "$arch" in
    aarch64 | arm64) printf 'arm64' ;;
    x86_64 | amd64) printf 'amd64' ;;
    *) err "Unsupported architecture: $arch" ;;
  esac
}

resolve_version() {
  if [ -n "$VERSION" ]; then
    case "$VERSION" in
      v*) printf '%s' "$VERSION" ;;
      *) printf 'v%s' "$VERSION" ;;
    esac
    return
  fi

  api_url="https://api.github.com/repos/${REPO}/releases/latest"
  tag=$(fetch_stdout "$api_url" | sed -n 's/.*"tag_name":[[:space:]]*"\([^"]*\)".*/\1/p' | head -n 1)
  if [ -z "$tag" ]; then
    err "Could not determine latest release version from ${api_url}. Set PIVOLT_VERSION=v0.3.0 or install from source."
  fi
  printf '%s' "$tag"
}

verify_checksum() {
  archive_path="$1"
  checksums_path="$2"
  archive_name=$(basename "$archive_path")

  expected=$(awk -v f="$archive_name" '$2 == f || $2 == ("*" f) { print $1; exit }' "$checksums_path")
  if [ -z "$expected" ]; then
    log "Warning: checksum entry for ${archive_name} not found; skipping verification"
    return 0
  fi

  if need_cmd sha256sum; then
    actual=$(sha256sum "$archive_path" | awk '{print $1}')
  elif need_cmd shasum; then
    actual=$(shasum -a 256 "$archive_path" | awk '{print $1}')
  else
    log "Warning: sha256sum/shasum not found; skipping checksum verification"
    return 0
  fi

  if [ "$expected" != "$actual" ]; then
    err "Checksum mismatch for ${archive_name} (expected ${expected}, got ${actual})"
  fi
}

main() {
  need_cmd tar || err "tar is required"

  os=$(detect_os)
  arch=$(detect_arch)
  tag=$(resolve_version)

  archive="${BINARY_NAME}_${os}_${arch}.tar.gz"
  base_url="https://github.com/${REPO}/releases/download/${tag}"

  tmp_dir=$(mktemp -d)
  trap 'rm -rf "$tmp_dir"' EXIT INT TERM

  log "Installing ${BINARY_NAME} ${tag} (${os}/${arch})..."
  download_file "${base_url}/${archive}" "${tmp_dir}/${archive}"

  if download_file "${base_url}/checksums.txt" "${tmp_dir}/checksums.txt" 2>/dev/null; then
    verify_checksum "${tmp_dir}/${archive}" "${tmp_dir}/checksums.txt"
  fi

  tar -xzf "${tmp_dir}/${archive}" -C "$tmp_dir"
  [ -f "${tmp_dir}/${BINARY_NAME}" ] || err "Binary '${BINARY_NAME}' not found inside ${archive}"
  chmod +x "${tmp_dir}/${BINARY_NAME}"

  if [ -w "$INSTALL_DIR" ] || { [ ! -e "$INSTALL_DIR" ] && [ -w "$(dirname "$INSTALL_DIR")" ]; }; then
    mkdir -p "$INSTALL_DIR"
    cp "${tmp_dir}/${BINARY_NAME}" "${INSTALL_DIR}/${BINARY_NAME}"
  elif need_cmd sudo; then
    log "Elevated permissions required to install to ${INSTALL_DIR}"
    sudo mkdir -p "$INSTALL_DIR"
    sudo cp "${tmp_dir}/${BINARY_NAME}" "${INSTALL_DIR}/${BINARY_NAME}"
  else
    err "Cannot write to ${INSTALL_DIR} and sudo is unavailable. Re-run with INSTALL_DIR=\"\$HOME/.local/bin\"."
  fi

  log "Installed ${BINARY_NAME} to ${INSTALL_DIR}/${BINARY_NAME}"
  log ""
  log "Run on Raspberry Pi 5 (sudo required for manual PWM & CPU governor writes):"
  log "  sudo ${BINARY_NAME}"
  log "Or run in demo mode:"
  log "  ${BINARY_NAME} --demo"
}

main "$@"
