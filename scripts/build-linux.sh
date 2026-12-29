#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
DIST="${ROOT}/dist"
MAX_GLIBC="2.35"
SKIP_BUILD=0
REQUIRE_APPIMAGE=1

while [[ "$#" -gt 0 ]]; do
    case "$1" in
        --skip-build) SKIP_BUILD=1 ;;
        --max-glibc) MAX_GLIBC="$2"; shift ;;
        --allow-newer-glibc) MAX_GLIBC="99.99" ;;
        --optional-appimage) REQUIRE_APPIMAGE=0 ;;
        *)
            echo "Неизвестный аргумент: $1" >&2
            exit 2
            ;;
    esac
    shift
done

echo "==> Проверка моделей"
for model in "${ROOT}/assets/models/en-ru-uk.tzf.gz" "${ROOT}/assets/models/silero_vad.onnx.gz"; do
    if [[ ! -f "${model}" ]]; then
        echo "Ошибка: отсутствует модель ${model}" >&2
        exit 1
    fi
done

echo "==> Проверка инструментов и системных заголовков"
for tool in cargo pkg-config dpkg-deb readelf ldd file sha256sum tar gzip dpkg-query glib-compile-schemas; do
    if ! command -v "${tool}" >/dev/null 2>&1; then
        echo "Ошибка: отсутствует необходимый инструмент '${tool}'" >&2
        exit 1
    fi
done
for pc in gtk4 alsa; do
    if ! pkg-config --exists "${pc}"; then
        echo "Ошибка: не найдены заголовки pkg-config для '${pc}'" >&2
        exit 1
    fi
done

VERSION="$(sed -n 's/^version = "\([^"]*\)"/\1/p' "${ROOT}/Cargo.toml" | head -n 1 | tr -d '\r')"
if [[ -z "${VERSION}" ]]; then
    echo "Ошибка: не удалось прочитать версию из Cargo.toml" >&2
    exit 1
fi
echo "==> Сборка Dictor Linux x86_64 v${VERSION}"

if [[ "${SKIP_BUILD}" -eq 0 ]]; then
    (cd "${ROOT}" && cargo build --release --locked)
fi

BIN="${CARGO_TARGET_DIR:-${ROOT}/target}/release/dictor"
if [[ ! -f "${BIN}" ]]; then
    echo "Ошибка: бинарник ${BIN} не найден" >&2
    exit 1
fi

echo "==> Проверка ELF и glibc"
check_elf() {
    local elf="$1" required deps
    file -L "$elf" | grep -q 'ELF 64-bit.*x86-64' || { echo "Не x86-64 ELF: $elf" >&2; exit 1; }
    deps="$(ldd "$elf")"
    if [[ "$deps" == *'not found'* ]]; then
        echo "$elf: $deps" >&2
        exit 1
    fi
    required="$(readelf -V "$elf" | sed -nE 's/.*Name: GLIBC_([0-9.]+) .*/\1/p' | sort -V | tail -n 1)"
    if [[ -n "$required" && "$(printf '%s\n%s\n' "$MAX_GLIBC" "$required" | sort -V | tail -n 1)" != "$MAX_GLIBC" ]]; then
        echo "Ошибка: $elf требует GLIBC_${required}, предел GLIBC_${MAX_GLIBC}" >&2
        exit 1
    fi
}
check_elf "$BIN"

mkdir -p "${DIST}"
STAGE_ROOT="$(mktemp -d "${TMPDIR:-/tmp}/dictor-pkg-XXXXXX")"
trap 'rm -rf "${STAGE_ROOT}"' EXIT

# 1. Портативный архив Dictor-linux-x86_64.tar.gz
echo "==> Упаковка Dictor-linux-x86_64.tar.gz"
TAR_STAGE="${STAGE_ROOT}/tar/Dictor-linux-x86_64"
mkdir -p "${TAR_STAGE}"
install -m 0755 "${BIN}" "${TAR_STAGE}/dictor"
install -m 0755 "${ROOT}/packaging/linux/setup-input.sh" "${TAR_STAGE}/setup-input.sh"
install -m 0644 "${ROOT}/packaging/linux/70-dictor.rules" "${TAR_STAGE}/70-dictor.rules"
install -m 0644 "${ROOT}/packaging/linux/dictor.desktop" "${TAR_STAGE}/dictor.desktop"
install -m 0644 "${ROOT}/packaging/linux/dictor.svg" "${TAR_STAGE}/dictor.svg"
install -m 0644 "${ROOT}/README.md" "${ROOT}/LICENSE" "${ROOT}/NOTICE" "${ROOT}/THIRD_PARTY_LICENSES.md" "${TAR_STAGE}/"
tar -C "${STAGE_ROOT}/tar" -czf "${DIST}/Dictor-linux-x86_64.tar.gz" Dictor-linux-x86_64

# 2. Системный пакет dictor_${VERSION}_amd64.deb
echo "==> Упаковка dictor_${VERSION}_amd64.deb"
DEB_STAGE="${STAGE_ROOT}/deb"
mkdir -p "${DEB_STAGE}/DEBIAN" \
    "${DEB_STAGE}/usr/bin" \
    "${DEB_STAGE}/usr/share/applications" \
    "${DEB_STAGE}/usr/share/icons/hicolor/scalable/apps" \
    "${DEB_STAGE}/usr/share/dictor" \
    "${DEB_STAGE}/usr/share/doc/dictor"
chmod 0755 "${DEB_STAGE}" "${DEB_STAGE}/DEBIAN"

install -m 0755 "${BIN}" "${DEB_STAGE}/usr/bin/dictor"
install -m 0644 "${ROOT}/packaging/linux/dictor.desktop" "${DEB_STAGE}/usr/share/applications/dictor.desktop"
install -m 0644 "${ROOT}/packaging/linux/dictor.svg" "${DEB_STAGE}/usr/share/icons/hicolor/scalable/apps/dictor.svg"
install -m 0644 "${ROOT}/packaging/linux/70-dictor.rules" "${DEB_STAGE}/usr/share/dictor/70-dictor.rules"
install -m 0755 "${ROOT}/packaging/linux/setup-input.sh" "${DEB_STAGE}/usr/share/dictor/setup-input.sh"
install -m 0644 "${ROOT}/README.md" "${ROOT}/LICENSE" "${ROOT}/NOTICE" "${ROOT}/THIRD_PARTY_LICENSES.md" "${DEB_STAGE}/usr/share/doc/dictor/"

DEB_DEPENDS="libgtk-4-1, libasound2t64 | libasound2, libc6 (>= 2.35), libgcc-s1"
if command -v dpkg-shlibdeps >/dev/null 2>&1; then
    mkdir -p "${STAGE_ROOT}/debian"
    touch "${STAGE_ROOT}/debian/control"
    SHLIB_OUT="$(cd "${STAGE_ROOT}" && dpkg-shlibdeps -O "$BIN")"
    [[ "$SHLIB_OUT" == shlibs:Depends=?* ]] || { echo 'Нет зависимостей ELF' >&2; exit 1; }
    DEB_DEPENDS="${SHLIB_OUT#shlibs:Depends=}"
    [[ "$DEB_DEPENDS" == *libgtk-4-1* && "$DEB_DEPENDS" == *libasound2* ]] || { echo 'Нет зависимостей GTK4/ALSA' >&2; exit 1; }
    # Jammy's libasound2 was renamed in Ubuntu 24.04; retain the ELF minimum.
    if [[ "$DEB_DEPENDS" == *libasound2* && "$DEB_DEPENDS" != *libasound2t64* ]]; then
        DEB_DEPENDS="${DEB_DEPENDS/libasound2/libasound2t64 | libasound2}"
    fi
elif [[ "$REQUIRE_APPIMAGE" -eq 1 ]]; then
    echo 'Для релиза требуется dpkg-shlibdeps' >&2
    exit 1
fi

sed -e "s/@VERSION@/${VERSION}/g" -e "s/@DEPENDS@/${DEB_DEPENDS}/g" \
    "${ROOT}/packaging/linux/control" > "${DEB_STAGE}/DEBIAN/control"
install -m 0755 "${ROOT}/packaging/linux/postinst" "${DEB_STAGE}/DEBIAN/postinst"
install -m 0755 "${ROOT}/packaging/linux/postrm" "${DEB_STAGE}/DEBIAN/postrm"

DEB_OUT="${DIST}/dictor_${VERSION}_amd64.deb"
dpkg-deb --root-owner-group --build "${DEB_STAGE}" "${DEB_OUT}"

# 3. Самодостаточный AppImage (с бандлингом GTK4 и доступного libgtk4-layer-shell)
APPIMAGE_OUT="${DIST}/Dictor-linux-x86_64.AppImage"
APPDIR="${STAGE_ROOT}/AppDir"
mkdir -p "${APPDIR}/usr/bin" \
    "${APPDIR}/usr/lib" \
    "${APPDIR}/usr/share/applications" \
    "${APPDIR}/usr/share/icons/hicolor/scalable/apps" \
    "${APPDIR}/usr/share/dictor"
install -m 0755 "${BIN}" "${APPDIR}/usr/bin/dictor"
install -m 0755 "${ROOT}/packaging/linux/AppRun" "${APPDIR}/AppRun"
install -m 0644 "${ROOT}/packaging/linux/dictor.desktop" "${APPDIR}/dictor.desktop"
install -m 0644 "${ROOT}/packaging/linux/dictor.desktop" "${APPDIR}/usr/share/applications/dictor.desktop"
install -m 0644 "${ROOT}/packaging/linux/dictor.svg" "${APPDIR}/dictor.svg"
install -m 0644 "${ROOT}/packaging/linux/dictor.svg" "${APPDIR}/usr/share/icons/hicolor/scalable/apps/dictor.svg"
install -m 0644 "${ROOT}/packaging/linux/70-dictor.rules" "${APPDIR}/usr/share/dictor/70-dictor.rules"
install -m 0755 "${ROOT}/packaging/linux/setup-input.sh" "${APPDIR}/usr/share/dictor/setup-input.sh"

DOCS="${APPDIR}/usr/share/doc/dictor"
SCHEMAS="${APPDIR}/usr/share/glib-2.0/schemas"
mkdir -p "$DOCS" "$SCHEMAS"
install -m 0644 "${ROOT}/LICENSE" "${ROOT}/NOTICE" "${ROOT}/THIRD_PARTY_LICENSES.md" "${ROOT}/README.md" "$DOCS/"
install -m 0644 /usr/share/glib-2.0/schemas/org.gnome.desktop.*.xml "$SCHEMAS/"
glib-compile-schemas --strict "$SCHEMAS"
install -m 0644 /usr/share/doc/gsettings-desktop-schemas/copyright "$DOCS/gsettings-desktop-schemas.copyright"

# Копируем GTK4 и прочие несистемные графические библиотеки, не трогая glibc, Mesa/EGL и драйверы.
bundle_lib_if_allowed() {
    local libpath="$1"
    local base
    base="$(basename "${libpath}")"
    case "${base}" in
        libc.so*|libm.so*|libdl.so*|libpthread.so*|librt.so*|ld-linux*|libstdc++.so*|libgcc_s.so*|\
        libasound.so*|libX11.so*|libX11-xcb.so*|libxcb*.so*|libXext.so*|libXfixes.so*|libXi.so*|libXtst.so*|\
        libwayland-*.so*|libGL*.so*|libEGL*.so*|libgbm.so*|libdrm.so*|libvulkan.so*|libxkbcommon.so*)
            return 0
            ;;
    esac
    if [[ -f "${libpath}" && ! -e "${APPDIR}/usr/lib/${base}" ]]; then
        cp -L "${libpath}" "${APPDIR}/usr/lib/"
        local pkg
        # On usr-merged systems Jammy's dpkg may still list the unmerged /lib path.
        pkg="$(dpkg-query -S "$(readlink -f "$libpath")" 2>/dev/null ||
            dpkg-query -S "$libpath" 2>/dev/null || dpkg-query -S "${libpath#/usr}")"
        pkg="${pkg%%:*}"
        install -m 0644 "/usr/share/doc/${pkg}/copyright" "$DOCS/${pkg}.copyright"
    fi
}

ldd "${BIN}" | awk '/=> \// {print $3}' | while read -r lib; do
    bundle_lib_if_allowed "${lib}"
done

for cand in "${LAYER_SHELL_LIB:-}" /usr/lib/x86_64-linux-gnu/libgtk4-layer-shell.so.0 /usr/local/lib/libgtk4-layer-shell.so.0; do
    if [[ -f "$cand" ]]; then
        cp -L "$cand" "${APPDIR}/usr/lib/libgtk4-layer-shell.so.0"
        install -m 0644 "${LAYER_SHELL_LICENSE:-/usr/share/doc/libgtk4-layer-shell0/copyright}" "$DOCS/gtk4-layer-shell.copyright"
        break
    fi
done
if [[ "$REQUIRE_APPIMAGE" -eq 1 && ! -s "${APPDIR}/usr/lib/libgtk4-layer-shell.so.0" ]]; then
    echo 'Для AppImage необходимы libgtk4-layer-shell.so.0 и лицензия' >&2
    exit 1
fi
[[ -s "${APPDIR}/usr/lib/libgtk-4.so.1" && -s "$SCHEMAS/gschemas.compiled" ]]
(
    export LD_LIBRARY_PATH="${APPDIR}/usr/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
    for elf in "${APPDIR}/usr/bin/dictor" "${APPDIR}"/usr/lib/*.so*; do check_elf "$elf"; done
)
mkdir -m 0700 "$STAGE_ROOT/profile"
env HOME="$STAGE_ROOT/profile" XDG_DATA_HOME="$STAGE_ROOT/profile" XDG_RUNTIME_DIR="$STAGE_ROOT/profile" "$APPDIR/AppRun" --stop

APPIMAGETOOL="${APPIMAGETOOL:-$(command -v appimagetool || true)}"
SUM_FILES=("Dictor-linux-x86_64.tar.gz" "dictor_${VERSION}_amd64.deb")
if [[ -n "${APPIMAGETOOL}" ]]; then
    echo "==> Сборка Dictor-linux-x86_64.AppImage через ${APPIMAGETOOL}"
    ARCH=x86_64 "${APPIMAGETOOL}" --no-appstream "${APPDIR}" "${APPIMAGE_OUT}"
    chmod 0755 "${APPIMAGE_OUT}"
    test -s "${APPIMAGE_OUT}"
    SUM_FILES+=("Dictor-linux-x86_64.AppImage")
elif [[ "${REQUIRE_APPIMAGE}" -eq 1 ]]; then
    echo "Ошибка: не найден appimagetool. Установите appimagetool или передайте APPIMAGETOOL=/path/to/appimagetool (либо --optional-appimage для локального дымового прогона)." >&2
    exit 1
else
    echo "Предупреждение: appimagetool не найден, выполнена только проверка временного AppDir. AppImage не собран."
fi

(cd "${DIST}" && sha256sum "${SUM_FILES[@]}" > SHA256SUMS.txt && sha256sum -c SHA256SUMS.txt)
echo "==> Готово."
