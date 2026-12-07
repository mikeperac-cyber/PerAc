#!/bin/sh
set -eu

REPO="${PERAC_REPO:-mikeperac-cyber/PerAc}"
VERSION="${PERAC_VERSION:-latest}"
INSTALL_DIR="${PERAC_INSTALL_DIR:-${HOME}/.local/bin}"

fail() {
  printf 'error: %s\n' "$1" >&2
  exit 1
}

need_cmd() {
  command -v "$1" >/dev/null 2>&1
}

detect_target() {
  os_name="$(uname -s)"
  arch_name="$(uname -m)"

  case "$os_name" in
    Linux)
      case "$arch_name" in
        x86_64|amd64)
          printf 'x86_64-unknown-linux-gnu'
          ;;
        *)
          fail "unsupported Linux architecture: $arch_name (expected x86_64)"
          ;;
      esac
      ;;
    Darwin)
      case "$arch_name" in
        arm64|aarch64)
          printf 'aarch64-apple-darwin'
          ;;
        x86_64|amd64)
          printf 'x86_64-apple-darwin'
          ;;
        *)
          fail "unsupported macOS architecture: $arch_name"
          ;;
      esac
      ;;
    *)
      fail "unsupported operating system: $os_name (use scripts/install.ps1 on Windows)"
      ;;
  esac
}

download_file() {
  url="$1"
  dest="$2"
  if need_cmd curl; then
    curl -fsSL "$url" -o "$dest"
  elif need_cmd wget; then
    wget -qO "$dest" "$url"
  else
    fail "curl or wget is required to download PerAc releases"
  fi
}

compute_sha256() {
  file="$1"
  if need_cmd sha256sum; then
    sha256sum "$file" | awk '{print tolower($1)}'
  elif need_cmd shasum; then
    shasum -a 256 "$file" | awk '{print tolower($1)}'
  elif need_cmd openssl; then
    openssl dgst -sha256 "$file" | awk '{print tolower($NF)}'
  else
    fail "sha256sum, shasum, or openssl is required to verify checksums"
  fi
}

TARGET="$(detect_target)"
ARCHIVE="perac-${TARGET}.tar.gz"

if [ "$VERSION" = "latest" ]; then
  BASE_URL="https://github.com/${REPO}/releases/latest/download"
else
  case "$VERSION" in
    v*) TAG="$VERSION" ;;
    *) TAG="v${VERSION}" ;;
  esac
  BASE_URL="https://github.com/${REPO}/releases/download/${TAG}"
fi

TMP_DIR="$(mktemp -d 2>/dev/null || mktemp -d -t perac-install)"
cleanup() {
  rm -rf "$TMP_DIR"
}
trap cleanup EXIT INT TERM

ARCHIVE_PATH="${TMP_DIR}/${ARCHIVE}"
CHECKSUMS_PATH="${TMP_DIR}/checksums.txt"

printf 'Downloading %s from %s...\n' "$ARCHIVE" "$BASE_URL"
download_file "${BASE_URL}/${ARCHIVE}" "$ARCHIVE_PATH"
download_file "${BASE_URL}/checksums.txt" "$CHECKSUMS_PATH"

EXPECTED_SHA="$(awk -v file="$ARCHIVE" '
  {
    name = $2
    sub(/^\*/, "", name)
    sub(/^\.\//, "", name)
    if (name == file) {
      print tolower($1)
      exit
    }
  }
' "$CHECKSUMS_PATH")"

if [ -z "$EXPECTED_SHA" ]; then
  fail "checksum entry for ${ARCHIVE} not found in checksums.txt"
fi

ACTUAL_SHA="$(compute_sha256 "$ARCHIVE_PATH")"
if [ "$ACTUAL_SHA" != "$EXPECTED_SHA" ]; then
  fail "SHA-256 checksum mismatch for ${ARCHIVE} (expected ${EXPECTED_SHA}, got ${ACTUAL_SHA})"
fi

tar -xzf "$ARCHIVE_PATH" -C "$TMP_DIR"
[ -f "${TMP_DIR}/perac" ] || fail "archive ${ARCHIVE} did not contain perac binary"

mkdir -p "$INSTALL_DIR"
cp "${TMP_DIR}/perac" "${INSTALL_DIR}/perac"
chmod 755 "${INSTALL_DIR}/perac"

printf 'Installed perac to %s/perac (SHA-256 verified).\n' "$INSTALL_DIR"

case ":${PATH:-}:" in
  *":${INSTALL_DIR}:"*)
    ;;
  *)
    printf 'Note: add %s to your PATH, e.g.:\n  export PATH="%s:$PATH"\n' "$INSTALL_DIR" "$INSTALL_DIR"
    ;;
esac

"${INSTALL_DIR}/perac" --version
