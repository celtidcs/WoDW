#!/usr/bin/env bash
# Script de compilación reproducible byte a byte para WoDW en Linux / UNIX (GNU/LLD).
# Garantiza que compilar el mismo código fuente con el mismo toolchain genera
# binarios con exactamente el mismo hash criptográfico SHA-256.

set -euo pipefail

BINARIO="todos"
PERFIL="release"
DIR_TRABAJO=""
TRABAJOS="2"
VERIFICAR_DOBLE=0

# Procesar argumentos
while [[ $# -gt 0 ]]; do
    case "$1" in
        --bin|--binario)
            BINARIO="$2"
            shift 2
            ;;
        --perfil)
            PERFIL="$2"
            shift 2
            ;;
        --dir-trabajo)
            DIR_TRABAJO="$2"
            shift 2
            ;;
        -j|--trabajos)
            TRABAJOS="$2"
            shift 2
            ;;
        --verificar-doble-compilacion|-d)
            VERIFICAR_DOBLE=1
            shift 1
            ;;
        *)
            if [ -z "${DIR_TRABAJO}" ] && [ "$1" != "todos" ] && [ "$1" != "wodw" ] && [ "$1" != "wodw-worker" ]; then
                DIR_TRABAJO="$1"
            elif [ "$1" = "todos" ] || [ "$1" = "wodw" ] || [ "$1" = "wodw-worker" ]; then
                BINARIO="$1"
            elif [ "$1" = "release" ] || [ "$1" = "debug" ]; then
                PERFIL="$1"
            fi
            shift 1
            ;;
    esac
done

DIR_RAIZ="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"

if [ -z "${DIR_TRABAJO}" ]; then
    DIR_TRABAJO="${DIR_RAIZ}/target/reproducibilidad"
fi

CARGO_HOME_DIR="${CARGO_HOME:-${HOME}/.cargo}"
RUSTUP_HOME_DIR="${RUSTUP_HOME:-${HOME}/.rustup}"

export SOURCE_DATE_EPOCH="${SOURCE_DATE_EPOCH:-1700000000}"

echo "=== Compilación Reproducible WoDW (Linux) ==="
echo "Raíz del proyecto:  ${DIR_RAIZ}"
echo "Binario objetivo:   ${BINARIO}"
echo "Perfil:             ${PERFIL}"
echo "Hilos paralelos:    ${TRABAJOS}"
echo "Directorio trabajo: ${DIR_TRABAJO}"
echo "CARGO_HOME:         ${CARGO_HOME_DIR}"

invocar_compilacion() {
    local ruta_fuente="$1"
    local ruta_target="$2"
    local nombre_bin="$3"
    local perfil_comp="$4"

    echo ""
    echo "Compilando ${nombre_bin} (${perfil_comp})..."
    echo "  Fuente: ${ruta_fuente}"
    echo "  Target: ${ruta_target}"

    # Separador Unit Separator (0x1f) para CARGO_ENCODED_RUSTFLAGS
    local sep=$'\x1f'
    local flags=(
        "-C" "link-arg=-Wl,--build-id=none"
        "--remap-path-prefix" "${ruta_fuente}=/wodw"
        "--remap-path-prefix" "${CARGO_HOME_DIR}=/cargo"
        "--remap-path-prefix" "${RUSTUP_HOME_DIR}=/rustup"
        "--remap-path-prefix" "${ruta_target}=/target"
    )

    local encoded_flags=""
    for f in "${flags[@]}"; do
        if [ -z "${encoded_flags}" ]; then
            encoded_flags="${f}"
        else
            encoded_flags="${encoded_flags}${sep}${f}"
        fi
    done

    export CARGO_ENCODED_RUSTFLAGS="${encoded_flags}"

    local args=("build" "--bin" "${nombre_bin}" "-j" "${TRABAJOS}" "--target-dir" "${ruta_target}")
    if [ "${perfil_comp}" = "release" ]; then
        args+=("--release")
    fi

    (
        cd "${ruta_fuente}"
        cargo "${args[@]}"
    )

    local subcarpeta="debug"
    if [ "${perfil_comp}" = "release" ]; then
        subcarpeta="release"
    fi

    local bin_path="${ruta_target}/${subcarpeta}/${nombre_bin}"
    if [ ! -f "${bin_path}" ]; then
        echo "Error: no se generó el binario en ${bin_path}" >&2
        exit 1
    fi

    local hash=""
    if command -v sha256sum >/dev/null 2>&1; then
        hash="$(sha256sum "${bin_path}" | awk '{print $1}')"
    else
        hash="$(shasum -a 256 "${bin_path}" | awk '{print $1}')"
    fi

    echo "Binario: ${bin_path}"
    echo "SHA-256: ${hash}"
    echo "${hash}"
}

copiar_arbol_proyecto() {
    local origen="$1"
    local destino="$2"

    rm -rf "${destino}"
    mkdir -p "${destino}"

    # Exportar exclusivamente archivos rastreados por git
    git -C "${origen}" archive HEAD | tar -x -C "${destino}"
}

if [ "${BINARIO}" = "todos" ]; then
    BINARIOS=("wodw-worker" "wodw")
else
    BINARIOS=("${BINARIO}")
fi

mkdir -p "${DIR_TRABAJO}"

if [ "${VERIFICAR_DOBLE}" -eq 1 ]; then
    echo ""
    echo "--- Iniciando Doble Compilación Independiente (Linux) ---"
    DIR_A="${DIR_TRABAJO}/fuente_a"
    DIR_B="${DIR_TRABAJO}/fuente_b"
    TARGET_A="${DIR_TRABAJO}/target_a"
    TARGET_B="${DIR_TRABAJO}/target_b"

    copiar_arbol_proyecto "${DIR_RAIZ}" "${DIR_A}"
    copiar_arbol_proyecto "${DIR_RAIZ}" "${DIR_B}"

    for b in "${BINARIOS[@]}"; do
        echo ""
        echo "--- Compilación A: ${b} ---"
        HASH_A="$(invocar_compilacion "${DIR_A}" "${TARGET_A}" "${b}" "${PERFIL}" | tail -n 1)"

        echo ""
        echo "--- Compilación B: ${b} ---"
        HASH_B="$(invocar_compilacion "${DIR_B}" "${TARGET_B}" "${b}" "${PERFIL}" | tail -n 1)"

        if [ "${HASH_A}" != "${HASH_B}" ]; then
            echo "[DISCREPANCIA TERMINAL] Los hashes no coinciden para ${b}:" >&2
            echo "  A: ${HASH_A}" >&2
            echo "  B: ${HASH_B}" >&2
            exit 1
        fi

        echo ""
        echo "[REPRODUCIBILIDAD CONFIRMADA] ${b} idéntico byte a byte:"
        echo "  SHA-256: ${HASH_A}"
    done
else
    for b in "${BINARIOS[@]}"; do
        invocar_compilacion "${DIR_RAIZ}" "${DIR_TRABAJO}/target_repro" "${b}" "${PERFIL}" >/dev/null
    done
fi
