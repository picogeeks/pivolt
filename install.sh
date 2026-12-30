#!/usr/bin/env sh
# pivolt installer for macOS and Linux.
#
#   curl -fsSL https://raw.githubusercontent.com/picogeeks/pivolt/main/install.sh | sh
#
# Environment:
#   PIVOLT_VERSION   latest (default) or a release tag such as v0.7.0
#   INSTALL_DIR      installation directory (default: /usr/local/bin)
#   NO_COLOR         disable ANSI colours when set

set -eu

REPO="picogeeks/pivolt"
BINARY_NAME="pivolt"
INSTALL_DIR="${INSTALL_DIR:-/usr/local/bin}"
VERSION="${PIVOLT_VERSION:-}"

# ---------------------------------------------------------------------------
# Presentation helpers
# ---------------------------------------------------------------------------

C_RESET=''
C_BOLD=''
C_PINK=''
C_GREEN=''
C_ACCENT=''
C_MUTED=''
C_WARN=''
C_WHITE=''

if [ -t 1 ] && [ -z "${NO_COLOR:-}" ] && [ "${TERM:-}" != "dumb" ]; then
  C_RESET=$(printf '\033[0m')
  C_BOLD=$(printf '\033[1m')
  C_PINK=$(printf '\033[38;5;197m')
  C_GREEN=$(printf '\033[38;5;77m')
  C_ACCENT=$(printf '\033[38;5;39m')
  C_MUTED=$(printf '\033[38;5;244m')
  C_WARN=$(printf '\033[38;5;214m')
  C_WHITE=$(printf '\033[38;5;255m')
fi

UNICODE=0
case "${LC_ALL:-${LC_CTYPE:-${LANG:-}}}" in
  *UTF-8* | *utf8* | *UTF8*) UNICODE=1 ;;
esac

if [ "$UNICODE" -eq 1 ]; then
  SYM_HEART='♡'
  SYM_OK='✓'
  SYM_ARROW='→'
  SYM_DOT='•'
  SYM_WARN='!'
else
  SYM_HEART='<3'
  SYM_OK='+'
  SYM_ARROW='->'
  SYM_DOT='-'
  SYM_WARN='!'
fi

paint() {
  code="$1"
  shift
  if [ -n "$code" ]; then
    printf '%s%s%s' "$code" "$*" "$C_RESET"
  else
    printf '%s' "$*"
  fi
}

pink() { paint "$C_PINK" "$@"; }
green() { paint "$C_GREEN" "$@"; }
accent() { paint "$C_ACCENT" "$@"; }
dim() { paint "$C_MUTED" "$@"; }
warn() { paint "$C_WARN" "$@"; }
white() { paint "$C_WHITE" "$@"; }
strong() { paint "${C_BOLD}${C_WHITE}" "$@"; }
heading() { paint "${C_BOLD}${C_ACCENT}" "$@"; }

print_logo() {
  printf '  %s%s\n' "$(paint "${C_BOLD}${C_PINK}" ' ______ __ ')" "$(paint "${C_BOLD}${C_GREEN}" '___ ___ _______ _____  _______ ')"
  printf '  %s%s\n' "$(paint "${C_BOLD}${C_PINK}" '|   __ \__|')" "$(paint "${C_BOLD}${C_GREEN}" '   |   |       |     ||_     _|')"
  printf '  %s%s\n' "$(paint "${C_BOLD}${C_PINK}" '|    __/  |')" "$(paint "${C_BOLD}${C_GREEN}" '   |   |   -   |       ||   |  ')"
  printf '  %s%s\n' "$(paint "${C_BOLD}${C_PINK}" '|___|  |__|')" "$(paint "${C_BOLD}${C_GREEN}" '\_____/|_______|_______||___|  ')"
  printf '  %s %s %s%s\n' \
    "$(dim 'made with')" \
    "$(paint "${C_BOLD}${C_PINK}" "$SYM_HEART")" \
    "$(dim 'by ')" \
    "$(paint "${C_BOLD}${C_GREEN}" 'picogeeks.com')"
}

print_header() {
  printf '\n'
  print_logo
  printf '\n'
  printf '  %s %s\n' "$(strong 'pivolt installer')" "$(dim "${SYM_DOT} Universal power telemetry & Pi 5 PWM fan control")"
  printf '\n'
}

row() {
  printf '  %s  %s  %s\n' \
    "$(accent "$SYM_ARROW")" \
    "$(dim "$(printf '%-12s' "$1")")" \
    "$2"
}

ok_row() {
  printf '  %s  %s  %s\n' \
    "$(green "$SYM_OK")" \
    "$(dim "$(printf '%-12s' "$1")")" \
    "$2"
}

note_row() {
  printf '  %s  %s  %s\n' \
    "$(warn "$SYM_WARN")" \
    "$(dim "$(printf '%-12s' "$1")")" \
    "$2"
}

print_quick_start() {
  printf '  %s\n\n' "$(heading 'Quick start')"
  printf '    %s  %s\n' "$(white 'pivolt         ')" "$(dim 'launch adaptive TUI (use sudo on Pi 5 for fan/gov writes)')"
  printf '    %s  %s\n' "$(white 'pivolt status  ')" "$(dim 'one-shot CLI power, thermal & health summary')"
  printf '    %s  %s\n' "$(white 'pivolt --demo  ')" "$(dim 'preview simulated Raspberry Pi 5 telemetry anywhere')"
  printf '    %s  %s\n' "$(white 'pivolt --help  ')" "$(dim 'list every command and flag')"
}

err() {
  printf '  %s  %s\n' "$(pink 'error:')" "$*" >&2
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

  # Prefer redirect resolution to avoid unauthenticated GitHub API rate limits.
  if need_cmd curl; then
    final_url=$(curl -fsSLI -o /dev/null -w '%{url_effective}' "https://github.com/${REPO}/releases/latest" 2>/dev/null || true)
    tag=$(printf '%s' "$final_url" | sed -n 's#.*/tag/\([^/?#]*\).*#\1#p')
    if [ -n "$tag" ]; then
      printf '%s' "$tag"
      return
    fi
  fi

  api_url="https://api.github.com/repos/${REPO}/releases/latest"
  tag=$(fetch_stdout "$api_url" | sed -n 's/.*"tag_name":[[:space:]]*"\([^"]*\)".*/\1/p' | head -n 1)
  if [ -z "$tag" ]; then
    err "Could not determine latest release version from ${api_url}. Set PIVOLT_VERSION=v0.7.0 or install from source."
  fi
  printf '%s' "$tag"
}

verify_checksum() {
  archive_path="$1"
  checksums_path="$2"
  archive_name=$(basename "$archive_path")

  expected=$(awk -v f="$archive_name" '$2 == f || $2 == ("*" f) { print $1; exit }' "$checksums_path")
  if [ -z "$expected" ]; then
    note_row 'Checksum' "entry for ${archive_name} not found; skipped"
    return 0
  fi

  if need_cmd sha256sum; then
    actual=$(sha256sum "$archive_path" | awk '{print $1}')
  elif need_cmd shasum; then
    actual=$(shasum -a 256 "$archive_path" | awk '{print $1}')
  else
    note_row 'Checksum' "sha256sum/shasum not found; skipped"
    return 0
  fi

  if [ "$expected" != "$actual" ]; then
    err "Checksum mismatch for ${archive_name} (expected ${expected}, got ${actual})"
  fi

  bytes=$(wc -c < "$archive_path" | tr -d '[:space:]')
  size=$(awk -v b="$bytes" 'BEGIN { printf "%.1f MB", b / 1048576 }')
  ok_row 'Checksum' "verified (${size})"
}

atomic_install() {
  src="$1"
  dest_dir="$2"
  dest_name="$3"
  use_sudo="$4"
  staged="${dest_dir}/.${dest_name}.tmp.$$"

  if [ "$use_sudo" -eq 1 ]; then
    sudo mkdir -p "$dest_dir"
    sudo cp "$src" "$staged"
    sudo chmod +x "$staged"
    sudo mv -f "$staged" "${dest_dir}/${dest_name}"
  else
    mkdir -p "$dest_dir"
    cp "$src" "$staged"
    chmod +x "$staged"
    mv -f "$staged" "${dest_dir}/${dest_name}"
  fi
}

main() {
  need_cmd tar || err "tar is required"

  print_header

  os=$(detect_os)
  arch=$(detect_arch)
  tag=$(resolve_version)

  archive="${BINARY_NAME}_${os}_${arch}.tar.gz"
  base_url="https://github.com/${REPO}/releases/download/${tag}"

  row 'Platform' "${os} ${arch}"
  row 'Release' "${tag}"
  row 'Archive' "${archive}"
  printf '\n'

  tmp_dir=$(mktemp -d)
  trap 'rm -rf "$tmp_dir"' EXIT INT TERM

  row 'Download' "${archive}"
  download_file "${base_url}/${archive}" "${tmp_dir}/${archive}"

  if download_file "${base_url}/checksums.txt" "${tmp_dir}/checksums.txt" 2>/dev/null; then
    verify_checksum "${tmp_dir}/${archive}" "${tmp_dir}/checksums.txt"
  else
    note_row 'Checksum' "checksums.txt unavailable; skipped"
  fi

  tar -xzf "${tmp_dir}/${archive}" -C "$tmp_dir"
  [ -f "${tmp_dir}/${BINARY_NAME}" ] || err "Binary '${BINARY_NAME}' not found inside ${archive}"
  chmod +x "${tmp_dir}/${BINARY_NAME}"

  if [ -w "$INSTALL_DIR" ] || { [ ! -e "$INSTALL_DIR" ] && [ -w "$(dirname "$INSTALL_DIR")" ]; }; then
    atomic_install "${tmp_dir}/${BINARY_NAME}" "$INSTALL_DIR" "$BINARY_NAME" 0
  elif need_cmd sudo; then
    note_row 'Permissions' "using sudo to install to ${INSTALL_DIR}"
    atomic_install "${tmp_dir}/${BINARY_NAME}" "$INSTALL_DIR" "$BINARY_NAME" 1
  else
    err "Cannot write to ${INSTALL_DIR} and sudo is unavailable. Re-run with INSTALL_DIR=\"\$HOME/.local/bin\"."
  fi

  ok_row 'Installed' "${INSTALL_DIR}/${BINARY_NAME}"

  case "$INSTALL_DIR" in
    "$HOME"/*) man_dir="${HOME}/.local/share/man/man1" ;;
    *) man_dir="/usr/local/share/man/man1" ;;
  esac
  if "${INSTALL_DIR}/${BINARY_NAME}" man --raw > "${tmp_dir}/pivolt.1" 2>/dev/null; then
    if [ -w "$man_dir" ] || { [ ! -e "$man_dir" ] && [ -w "$(dirname "$man_dir")" ]; }; then
      mkdir -p "$man_dir"
      cp "${tmp_dir}/pivolt.1" "${man_dir}/pivolt.1"
      ok_row 'Man page' "${man_dir}/pivolt.1"
    elif need_cmd sudo; then
      if sudo mkdir -p "$man_dir" && sudo cp "${tmp_dir}/pivolt.1" "${man_dir}/pivolt.1"; then
        ok_row 'Man page' "${man_dir}/pivolt.1"
      fi
    fi
  fi
  printf '\n'

  case ":${PATH:-}:" in
    *":${INSTALL_DIR}:"*) ;;
    *)
      note_row 'PATH' "${INSTALL_DIR} is not on your PATH"
      printf '    %s\n' "$(dim 'Add it with:')"
      printf '      %s\n\n' "$(accent "export PATH=\"${INSTALL_DIR}:\$PATH\"")"
      ;;
  esac

  print_quick_start
  printf '\n'
  printf '  %s\n\n' "$(green "$SYM_OK") $(strong "${BINARY_NAME} is ready.")"
}

main "$@"
